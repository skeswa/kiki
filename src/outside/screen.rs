//! The terminal that the TUI draws on and reads keys from.
//!
//! The TUI never touches the terminal itself. It gives an [`App`] to a
//! [`Screen`], which draws it and passes it each key. The shipped `kk`
//! uses [`TerminalScreen`], the real terminal. The test program uses a
//! scripted screen that draws into memory with
//! [ratatui's test backend](https://docs.rs/ratatui/latest/ratatui/backend/struct.TestBackend.html)
//! and types the keys a test wrote down (`outside::fake::screen`). Both
//! run the same app, so a test sees what a person would see.

use std::io::IsTerminal;
use std::time::Duration;

use ratatui::Frame;

use crate::failure::Failure;

/// How long the screen waits for a key before it asks the app to read
/// the database again. The spec says "about once a second"
/// (`docs/reference/book/10-interface/spec.md#what-the-tui-is-for`).
pub const REFRESH_EVERY: Duration = Duration::from_secs(1);

/// A key the person pressed. Only the keys the TUI uses have names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Esc,
    Tab,
    BackTab,
    Up,
    Down,
    Backspace,
    /// Control-C, which quits like `q`.
    Interrupt,
}

impl Key {
    /// A key from its name in a test script, such as `enter`, `down`, or
    /// `x`. A single character is that character.
    pub fn named(name: &str) -> Option<Key> {
        let mut chars = name.chars();
        if let (Some(only), None) = (chars.next(), chars.next()) {
            return Some(Key::Char(only));
        }
        Some(match name {
            "enter" => Key::Enter,
            "esc" => Key::Esc,
            "tab" => Key::Tab,
            "backtab" => Key::BackTab,
            "up" => Key::Up,
            "down" => Key::Down,
            "backspace" => Key::Backspace,
            "space" => Key::Char(' '),
            "ctrl-c" => Key::Interrupt,
            _ => return None,
        })
    }
}

/// What the app wants after a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    Stay,
    Quit,
}

/// Something a [`Screen`] can show: the TUI.
pub trait App {
    /// Draws the whole screen. It must not read the database or run a
    /// program, because the screen may draw often.
    fn draw(&mut self, frame: &mut Frame<'_>);
    /// Handles one key. An action runs here, before the next draw.
    fn key(&mut self, key: Key) -> Flow;
    /// Reads the database again. The screen calls it when no key came for
    /// [`REFRESH_EVERY`].
    fn refresh(&mut self);
}

/// A place to show an [`App`].
pub trait Screen: Send + Sync {
    /// Whether a person is at a terminal: both standard input and
    /// standard output must be one. `kk | less` prints `kk ls` instead.
    fn usable(&self) -> bool;
    /// Shows `app` until it quits.
    fn run(&self, app: &mut dyn App) -> Result<(), Failure>;
}

/// The real terminal, through
/// [crossterm](https://docs.rs/crossterm/latest/crossterm/).
///
/// It puts the terminal in "raw mode", where each key arrives at once
/// instead of after Return, and draws on the "alternate screen", a second
/// page that is thrown away at the end. So quitting leaves the shell's
/// text as it was.
/// raw mode: https://docs.rs/crossterm/latest/crossterm/terminal/index.html#raw-mode
pub struct TerminalScreen;

impl Screen for TerminalScreen {
    fn usable(&self) -> bool {
        std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
    }

    fn run(&self, app: &mut dyn App) -> Result<(), Failure> {
        use ratatui::crossterm::event::{self, Event, KeyEventKind};

        let mut terminal = Opened::open()?;
        loop {
            terminal.0.draw(|frame| app.draw(frame)).map_err(broken)?;
            if !event::poll(REFRESH_EVERY).map_err(broken)? {
                app.refresh();
                continue;
            }
            // A resize needs no work here: the next draw finds the new size.
            if let Event::Key(pressed) = event::read().map_err(broken)?
                && pressed.kind != KeyEventKind::Release
                && let Some(key) = from_crossterm(pressed)
                && app.key(key) == Flow::Quit
            {
                return Ok(());
            }
        }
    }
}

type Real = ratatui::Terminal<ratatui::backend::CrosstermBackend<std::io::Stdout>>;

/// The terminal while the TUI owns it. Dropping it puts the terminal back,
/// even when a bug panics, so the shell is never left in raw mode.
struct Opened(Real);

impl Opened {
    fn open() -> Result<Opened, Failure> {
        use ratatui::crossterm::{execute, terminal};
        terminal::enable_raw_mode().map_err(broken)?;
        let mut stdout = std::io::stdout();
        if let Err(error) = execute!(stdout, terminal::EnterAlternateScreen) {
            let _ = terminal::disable_raw_mode();
            return Err(broken(error));
        }
        let terminal = ratatui::Terminal::new(ratatui::backend::CrosstermBackend::new(stdout))
            .map_err(broken)?;
        let mut opened = Opened(terminal);
        opened.0.hide_cursor().map_err(broken)?;
        Ok(opened)
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        use ratatui::crossterm::{execute, terminal};
        let _ = self.0.show_cursor();
        let _ = execute!(std::io::stdout(), terminal::LeaveAlternateScreen);
        let _ = terminal::disable_raw_mode();
    }
}

fn from_crossterm(pressed: ratatui::crossterm::event::KeyEvent) -> Option<Key> {
    use ratatui::crossterm::event::{KeyCode, KeyModifiers};
    if pressed.modifiers.contains(KeyModifiers::CONTROL) {
        return (pressed.code == KeyCode::Char('c')).then_some(Key::Interrupt);
    }
    Some(match pressed.code {
        KeyCode::Char(typed) => Key::Char(typed),
        KeyCode::Enter => Key::Enter,
        KeyCode::Esc => Key::Esc,
        KeyCode::Tab => Key::Tab,
        KeyCode::BackTab => Key::BackTab,
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Backspace => Key::Backspace,
        _ => return None,
    })
}

fn broken(error: std::io::Error) -> Failure {
    Failure::failed("terminal", format!("the terminal failed: {error}"))
}
