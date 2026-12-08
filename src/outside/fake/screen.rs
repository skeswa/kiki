//! The scripted screen: a terminal that a test writes down ahead of time.
//!
//! A test writes `$HOME/fakes/screen/script`, one step per line, and runs
//! `kk` with no command. `kk-test` then opens the TUI on this screen
//! instead of the real terminal. It draws into memory with
//! [ratatui's test backend](https://docs.rs/ratatui/latest/ratatui/backend/struct.TestBackend.html),
//! takes the keys from the script, and prints what a step asks to see.
//! Without a script file, `kk-test` acts as if no terminal is there.
//!
//! | Step           | What it does                                              |
//! | -------------- | --------------------------------------------------------- |
//! | `size 80 24`   | Sets the screen to 80 columns and 24 rows. Must be first. |
//! | `key down`     | Presses one key; see [`Key::named`] for the names.        |
//! | `type fix-ui`  | Types each character of the text.                         |
//! | `refresh`      | Acts as if a second passed with no key.                   |
//! | `clock 1796…`  | Sets the fake clock, as if time passed between two keys.  |
//! | `run jj …`     | Runs a shell command and waits, as if someone else acted. |
//! | `snap`         | Prints the screen's text.                                 |
//! | `colors`       | Prints every color on the screen, one per line.           |
//!
//! `snap` prints `--- screen ---`, the rows with trailing spaces cut, then
//! `--- end ---`. `colors` does the same between `--- colors ---` and
//! `--- end ---`. The screen ends when the app quits or the script runs out.
//! Nothing here waits on time, so every run of a script shows the same.

use std::io::Write;
use std::path::PathBuf;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::style::Color;

use super::Layout;
use crate::failure::Failure;
use crate::outside::screen::{App, Flow, Key, Screen};

pub struct ScriptedScreen {
    pub layout: Layout,
}

impl ScriptedScreen {
    fn script(&self) -> PathBuf {
        self.layout.screen().join("script")
    }
}

impl Screen for ScriptedScreen {
    fn usable(&self) -> bool {
        self.script().is_file()
    }

    fn run(&self, app: &mut dyn App) -> Result<(), Failure> {
        let text = std::fs::read_to_string(self.script())
            .map_err(|error| Failure::failed("terminal", format!("no screen script: {error}")))?;
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).map_err(bad_step)?;
        let mut stdout = std::io::stdout().lock();
        for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
            let (step, rest) = line.split_once(' ').unwrap_or((line, ""));
            match step {
                "size" => {
                    let mut numbers = rest.split_whitespace().map(str::parse::<u16>);
                    let (Some(Ok(width)), Some(Ok(height))) = (numbers.next(), numbers.next())
                    else {
                        return Err(bad_step(format!("{line:?}")));
                    };
                    terminal.backend_mut().resize(width, height);
                    terminal
                        .resize(ratatui::layout::Rect::new(0, 0, width, height))
                        .map_err(bad_step)?;
                }
                "key" => {
                    let key = Key::named(rest).ok_or_else(|| bad_step(format!("{line:?}")))?;
                    if app.key(key) == Flow::Quit {
                        return Ok(());
                    }
                }
                "type" => {
                    for typed in rest.chars() {
                        if app.key(Key::Char(typed)) == Flow::Quit {
                            return Ok(());
                        }
                    }
                }
                "refresh" => app.refresh(),
                "clock" => {
                    let ms: i64 = rest.parse().map_err(|_| bad_step(format!("{line:?}")))?;
                    std::fs::write(self.layout.clock(), ms.to_string()).map_err(bad_step)?;
                }
                "run" => {
                    // Something that happens while the person reads the
                    // screen, such as an agent finishing a new revision.
                    let done = std::process::Command::new("/bin/sh")
                        .args(["-c", rest])
                        .stdout(std::process::Stdio::null())
                        .status()
                        .map_err(bad_step)?;
                    if !done.success() {
                        return Err(bad_step(format!("{line:?} ended with {done}")));
                    }
                }
                "snap" | "colors" => {
                    terminal.draw(|frame| app.draw(frame)).map_err(bad_step)?;
                    let shown = if step == "snap" {
                        text_of(terminal.backend())
                    } else {
                        colors_of(terminal.backend())
                    };
                    let title = if step == "snap" { "screen" } else { "colors" };
                    let _ = write!(stdout, "--- {title} ---\n{shown}--- end ---\n");
                }
                _ => return Err(bad_step(format!("{line:?}"))),
            }
        }
        Ok(())
    }
}

/// Each row's text, with trailing spaces cut.
fn text_of(backend: &TestBackend) -> String {
    let buffer = backend.buffer();
    let mut text = String::new();
    for y in 0..buffer.area.height {
        let mut row = String::new();
        for x in 0..buffer.area.width {
            row.push_str(buffer[(x, y)].symbol());
        }
        text.push_str(row.trim_end());
        text.push('\n');
    }
    text
}

/// Every color used on the screen, for text or background, sorted.
fn colors_of(backend: &TestBackend) -> String {
    let buffer = backend.buffer();
    let mut found: Vec<String> = buffer
        .content()
        .iter()
        .flat_map(|cell| [cell.fg, cell.bg])
        .filter(|color| *color != Color::Reset)
        .map(|color| format!("{color:?}"))
        .collect();
    found.sort();
    found.dedup();
    found.into_iter().map(|color| color + "\n").collect()
}

fn bad_step(error: impl std::fmt::Display) -> Failure {
    Failure::new(
        2,
        "screen_script",
        format!("bad screen script step: {error}"),
    )
}
