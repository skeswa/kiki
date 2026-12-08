//! The TUI's colors: `[ui] theme` picks a palette, and
//! [`NO_COLOR`](https://no-color.org/) turns color off.
//!
//! Color is only a shortcut for the eye. Every state has its own glyph or
//! words, so a screen with no color says the same thing
//! (`docs/reference/book/02-invariants.md#state-is-readable-without-color`).

use ratatui::style::{Color, Modifier, Style};

use super::model::Tone;
use crate::config::Theme;

/// The styles for one theme.
pub(super) struct Palette {
    busy: Style,
    done: Style,
    waiting: Style,
    problem: Style,
    quiet: Style,
    /// Section rules and dim words, such as the harness.
    pub rule: Style,
    /// The row the keys act on. It also has its `>` mark.
    pub selected: Style,
}

impl Palette {
    /// The palette for `theme`, or none at all when `no_color`.
    pub fn new(theme: Theme, no_color: bool) -> Palette {
        if no_color {
            return Palette {
                busy: Style::new(),
                done: Style::new(),
                waiting: Style::new(),
                problem: Style::new(),
                quiet: Style::new(),
                rule: Style::new(),
                selected: Style::new(),
            };
        }
        let fg = |red, green, blue| Style::new().fg(Color::Rgb(red, green, blue));
        match theme {
            Theme::SoftDark => Palette {
                busy: fg(97, 175, 239),
                done: fg(152, 195, 121),
                waiting: fg(229, 192, 123),
                problem: fg(224, 108, 117),
                quiet: fg(127, 132, 142),
                rule: fg(92, 99, 112),
                selected: Style::new().bg(Color::Rgb(44, 49, 58)),
            },
            Theme::SoftLight => Palette {
                busy: fg(30, 102, 245),
                done: fg(64, 140, 43),
                waiting: fg(190, 110, 20),
                problem: fg(202, 18, 67),
                quiet: fg(110, 113, 130),
                rule: fg(140, 143, 161),
                selected: Style::new().bg(Color::Rgb(220, 224, 232)),
            },
            Theme::HighContrast => {
                let bold = |color| Style::new().fg(color).add_modifier(Modifier::BOLD);
                Palette {
                    busy: bold(Color::LightCyan),
                    done: bold(Color::LightGreen),
                    waiting: bold(Color::LightYellow),
                    problem: bold(Color::LightRed),
                    quiet: Style::new().fg(Color::White),
                    rule: Style::new().fg(Color::White),
                    selected: Style::new().add_modifier(Modifier::REVERSED),
                }
            }
        }
    }

    pub fn tone(&self, tone: Tone) -> Style {
        match tone {
            Tone::Plain => Style::new(),
            Tone::Busy => self.busy,
            Tone::Done => self.done,
            Tone::Waiting => self.waiting,
            Tone::Problem => self.problem,
            Tone::Quiet => self.quiet,
        }
    }
}

/// Whether `NO_COLOR` asks for no color. The rule at no-color.org counts
/// it only when it is set and not empty.
pub(super) fn no_color() -> bool {
    std::env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty())
}
