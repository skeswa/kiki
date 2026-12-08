//! Draws the screen: the header, the thread tree, the attention list, the
//! selected row's details, and one line of keys, then any card on top.
//!
//! On a narrow terminal it drops the least useful parts first, by the
//! table in `docs/reference/book/10-interface/spec.md#narrow-terminals`.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};

use super::model::{RowModel, Tone};
use super::theme::Palette;
use super::{Approval, Focus, FormKind, Overlay, Tui};
use crate::cli::threads::short;

/// How much fits, by the terminal's width.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Room {
    /// Under 40 columns: only the attention list.
    Tiny,
    /// 40 to 59: words only for a problem.
    Small,
    /// 60 to 79: no harness and no details.
    Medium,
    /// 80 or more: everything.
    Full,
}

impl Room {
    fn of(width: u16) -> Room {
        match width {
            0..=39 => Room::Tiny,
            40..=59 => Room::Small,
            60..=79 => Room::Medium,
            _ => Room::Full,
        }
    }

    /// The longest name a row shows before it is cut in the middle.
    fn name_room(self) -> usize {
        match self {
            Room::Tiny | Room::Small => 13,
            Room::Medium => 20,
            Room::Full => 32,
        }
    }
}

pub(super) fn draw(tui: &mut Tui<'_>, frame: &mut Frame<'_>) {
    let area = frame.area();
    let palette = Palette::new(tui.model.theme, tui.no_color);
    let room = Room::of(area.width);
    let width = area.width as usize;
    let height = area.height as usize;

    let attention = attention_lines(tui, &palette, room);
    let mut lines: Vec<Line<'static>> = Vec::new();
    if room == Room::Tiny {
        lines.push(rule(
            &format!("needs you ({})", count(tui)),
            width,
            &palette,
        ));
        lines.extend(attention);
    } else {
        let details = match room {
            Room::Full => details_lines(tui, width, &palette),
            _ => Vec::new(),
        };
        let bottom = bottom_lines(tui, width, room, &palette);
        // The attention list keeps its space and the tree scrolls.
        let fixed = 2 + 1 + attention.len() + details.len() + bottom.len();
        let tree_room = height.saturating_sub(fixed).max(1);

        lines.push(header(tui, width, room, &palette));
        lines.push(rule("threads", width, &palette));
        lines.extend(tree_lines(tui, width, room, tree_room, &palette));
        lines.push(rule(
            &format!("needs you ({})", count(tui)),
            width,
            &palette,
        ));
        lines.extend(attention);
        lines.extend(details);
        lines.extend(bottom);
    }
    frame.render_widget(Paragraph::new(lines), area);
    overlay(tui, frame, area, &palette);
}

fn count(tui: &Tui<'_>) -> usize {
    tui.attention().len()
}

/// A section line, such as `─ threads ─────`.
fn rule(title: &str, width: usize, palette: &Palette) -> Line<'static> {
    let start = format!("─ {title} ");
    let rest = width.saturating_sub(start.chars().count());
    Line::styled(format!("{start}{}", "─".repeat(rest)), palette.rule)
}

/// `kestrel   4 threads   4 of 5 agents live          watcher running`.
fn header(tui: &Tui<'_>, width: usize, room: Room, palette: &Palette) -> Line<'static> {
    let repos = &tui.model.repos;
    let threads: usize = repos.iter().map(|repo| repo.rows.len()).sum();
    let left = match (repos.as_slice(), room) {
        ([one], Room::Small) => format!(" {}  {}/{} live", one.name, one.live, one.limit),
        ([one], _) => format!(
            " {}   {}   {} of {} agents live",
            one.name,
            plural(threads, "thread"),
            one.live,
            one.limit
        ),
        (_, Room::Small) => format!(" {} repos", repos.len()),
        _ => format!(" {} repos   {}", repos.len(), plural(threads, "thread")),
    };
    if room == Room::Small {
        return Line::from(left);
    }
    let right = if tui.model.watcher_running {
        "watcher running"
    } else {
        "watcher not running"
    };
    let gap = width.saturating_sub(left.chars().count() + right.len() + 1);
    Line::from(vec![
        Span::raw(left),
        Span::raw(" ".repeat(gap.max(1))),
        Span::styled(right.to_string(), palette.rule),
    ])
}

fn plural(count: usize, one: &str) -> String {
    if count == 1 {
        format!("1 {one}")
    } else {
        format!("{count} {one}s")
    }
}

/// Trunk, then each thread under what it is based on. With several repos,
/// each has a heading of its own.
fn tree_lines(
    tui: &mut Tui<'_>,
    width: usize,
    room: Room,
    tree_room: usize,
    palette: &Palette,
) -> Vec<Line<'static>> {
    let selected = match tui.focus {
        Focus::Tree => tui.selected.clone(),
        Focus::Attention => None,
    };
    let label_room = tui
        .model
        .repos
        .iter()
        .flat_map(|repo| repo.rows.iter())
        .map(|row| label(row, room).chars().count())
        .max()
        .unwrap_or(0);
    let several = tui.model.repos.len() > 1;
    let mut lines = Vec::new();
    let mut selected_line = None;
    for repo in &tui.model.repos {
        if several {
            lines.push(Line::styled(
                format!(
                    " {}   {} of {} agents live",
                    repo.name, repo.live, repo.limit
                ),
                palette.rule,
            ));
        }
        lines.push(Line::from(format!("    trunk  {}", repo.trunk)));
        for row in &repo.rows {
            let is_selected = selected.as_deref() == Some(row.thread_id.as_str());
            if is_selected {
                selected_line = Some(lines.len());
            }
            lines.push(row_line(row, is_selected, label_room, width, room, palette));
        }
    }
    // Scroll so the selected row stays on screen.
    if let Some(at) = selected_line {
        if at < tui.tree_top {
            tui.tree_top = at;
        } else if at >= tui.tree_top + tree_room {
            tui.tree_top = at + 1 - tree_room;
        }
    }
    tui.tree_top = tui.tree_top.min(lines.len().saturating_sub(tree_room));
    lines
        .into_iter()
        .skip(tui.tree_top)
        .take(tree_room)
        .collect()
}

/// The tree lines and the name, cut in the middle if it is long.
fn label(row: &RowModel, room: Room) -> String {
    format!("{}{}", row.lead, cut_middle(&row.name, room.name_room()))
}

/// Cuts `name` to `room` characters by dropping its middle, so both ends
/// stay: `sync-retry-network` becomes `sync-…network`.
fn cut_middle(name: &str, room: usize) -> String {
    let chars: Vec<char> = name.chars().collect();
    if chars.len() <= room || room < 3 {
        return name.to_string();
    }
    let head = ((room - 1) / 2).saturating_sub(1).max(1);
    let tail = room - 1 - head;
    let mut cut: String = chars[..head].iter().collect();
    cut.push('…');
    cut.extend(&chars[chars.len() - tail..]);
    cut
}

/// One thread: margin marks, name, base glyph, agent glyph, words, marks,
/// and harness, left to right.
fn row_line(
    row: &RowModel,
    selected: bool,
    label_room: usize,
    width: usize,
    room: Room,
    palette: &Palette,
) -> Line<'static> {
    let margin = format!(
        " {}{} ",
        if selected { '>' } else { ' ' },
        if row.current { '▸' } else { ' ' }
    );
    let label = label(row, room);
    let pad = label_room.saturating_sub(label.chars().count());
    let mut words = String::new();
    if room > Room::Small {
        words = row.words.clone();
    } else if row.problem {
        // Only the first word fits, such as `blocked`; the rest is in
        // `kk status`.
        words = row.words.split(':').next().unwrap_or_default().to_string();
    }
    if room > Room::Small && !row.marks.is_empty() {
        let marks = row.marks.join(", ");
        words = if words.is_empty() {
            marks
        } else {
            format!("{words}   {marks}")
        };
    }
    let words_tone = if row.problem {
        Tone::Problem
    } else {
        Tone::Plain
    };
    let mut spans = vec![
        Span::raw(margin),
        Span::styled(
            format!("{label}{}", " ".repeat(pad)),
            if row.closed {
                palette.tone(Tone::Quiet)
            } else {
                Style::new()
            },
        ),
        Span::raw("  "),
        Span::styled(format!("{:<2}", row.base), palette.tone(row.base_tone)),
        Span::raw(" "),
        Span::styled(row.agent.to_string(), palette.tone(row.agent_tone)),
        Span::raw("  "),
        Span::styled(words, palette.tone(words_tone)),
    ];
    if room == Room::Full {
        let used: usize = spans.iter().map(Span::width).sum();
        let gap = width.saturating_sub(used + row.harness.len() + 1);
        spans.push(Span::raw(" ".repeat(gap.max(1))));
        spans.push(Span::styled(row.harness.clone(), palette.rule));
    }
    let line = Line::from(spans);
    if selected {
        line.style(palette.selected)
    } else {
        line
    }
}

/// The attention list, newest problems first as kiki found them.
fn attention_lines(tui: &Tui<'_>, palette: &Palette, room: Room) -> Vec<Line<'static>> {
    let items = tui.attention();
    if items.is_empty() {
        return vec![Line::styled("   nothing needs you", palette.rule)];
    }
    items
        .iter()
        .enumerate()
        .map(|(at, item)| {
            let selected = tui.focus == Focus::Attention && at == tui.attention_at;
            let mark = if selected { '>' } else { ' ' };
            let text = if room >= Room::Medium {
                format!(
                    " {mark} {}  {:<14} {:<32} {:>4}   {}",
                    item.glyph,
                    cut_middle(&item.thread, 14),
                    item.words,
                    item.age,
                    item.help
                )
            } else {
                format!(
                    " {mark} {} {}   {}",
                    item.glyph,
                    cut_middle(&item.thread, room.name_room()),
                    item.short
                )
            };
            let line = Line::from(text);
            if selected {
                line.style(palette.selected)
            } else {
                line
            }
        })
        .collect()
}

/// The selected thread's details, under a rule that names it.
fn details_lines(tui: &Tui<'_>, width: usize, palette: &Palette) -> Vec<Line<'static>> {
    let Some((id, _)) = tui.target() else {
        return Vec::new();
    };
    let Some(row) = tui
        .model
        .repos
        .iter()
        .flat_map(|repo| repo.rows.iter())
        .find(|row| row.thread_id == id)
    else {
        return Vec::new();
    };
    let mut lines = vec![rule(&row.name, width, palette)];
    lines.extend(
        row.details
            .iter()
            .map(|detail| Line::from(format!("   {detail}"))),
    );
    lines
}

/// What the last action said, or a plain rule, then the keys.
fn bottom_lines(tui: &Tui<'_>, width: usize, room: Room, palette: &Palette) -> Vec<Line<'static>> {
    let mut lines = match &tui.message {
        Some(message) => message
            .lines()
            .filter(|line| !line.trim().is_empty())
            .take(3)
            .map(|line| Line::from(format!(" {}", line.trim_end())))
            .collect(),
        None => vec![Line::styled("─".repeat(width), palette.rule)],
    };
    let keys = match room {
        Room::Full | Room::Medium => {
            " enter show  n new  N child  p prompt  x close  a approve  ? help  q quit"
        }
        _ => " ? keys   q quit",
    };
    lines.push(Line::from(keys));
    lines
}

/// The help, a form, or a card, drawn over the screen.
fn overlay(tui: &Tui<'_>, frame: &mut Frame<'_>, area: Rect, palette: &Palette) {
    let (title, lines, at_bottom) = match &tui.overlay {
        Overlay::None => return,
        Overlay::Help => ("keys".to_string(), help_lines(), false),
        Overlay::Form(form) => {
            let cursor = |field: usize| if form.field == field { "▏" } else { "" };
            let mark = |field: usize| if form.field == field { '>' } else { ' ' };
            let (title, mut lines, keys) = match &form.kind {
                FormKind::New(base) => (
                    match base {
                        Some((_, name)) => format!("new thread on {name}"),
                        None => "new thread on trunk".to_string(),
                    },
                    vec![
                        format!("{} name    {}{}", mark(0), form.name, cursor(0)),
                        format!("{} prompt  {}{}", mark(1), form.prompt, cursor(1)),
                    ],
                    "tab next field   enter create   esc cancel",
                ),
                FormKind::Prompt(_, name) => (
                    format!("prompt {name}"),
                    vec![format!("> message  {}{}", form.prompt, cursor(1))],
                    "enter send   esc cancel",
                ),
            };
            if let Some(error) = &form.error {
                lines.push(String::new());
                lines.extend(error.lines().map(str::to_string));
            }
            lines.push(String::new());
            lines.push(keys.to_string());
            (title, lines, true)
        }
        Overlay::Approve(approval) => (
            format!("approve {}", approval.card.name),
            approval_lines(approval),
            false,
        ),
        Overlay::Confirm {
            title,
            plan,
            question,
            changed,
            keep_plan,
            ..
        } => {
            let mut lines = Vec::new();
            if *changed {
                lines.push("The plan changed while you read it, so nothing was done.".to_string());
                lines.push("This is the new plan:".to_string());
                lines.push(String::new());
            }
            lines.extend(plan.lines().map(str::to_string));
            lines.push(String::new());
            match keep_plan {
                Some(keep) => {
                    lines.push("If you keep it instead:".to_string());
                    lines.extend(keep.lines().map(str::to_string));
                    lines.push(String::new());
                    lines.push("f fold it      k keep it      esc keep working".to_string());
                }
                None => {
                    lines.push(question.clone());
                    lines.push(String::new());
                    lines.push("y close it      esc keep working".to_string());
                }
            }
            (format!("close {title}"), lines, false)
        }
        Overlay::Repair {
            title,
            plan,
            choices,
            ..
        } => {
            let mut lines: Vec<String> = plan.lines().map(str::to_string).collect();
            lines.push(String::new());
            for (at, choice) in choices.iter().enumerate().take(9) {
                lines.push(format!("{} {choice}", at + 1));
            }
            lines.push(String::new());
            lines.push("a number takes that choice      esc leave it".to_string());
            (format!("repair {title}"), lines, false)
        }
        Overlay::Events { title, lines } => {
            let room = (area.height as usize).saturating_sub(5).max(1);
            let mut shown: Vec<String> = if lines.is_empty() {
                vec!["no events".to_string()]
            } else {
                lines[lines.len().saturating_sub(room)..].to_vec()
            };
            shown.push(String::new());
            shown.push("any key goes back".to_string());
            (title.clone(), shown, false)
        }
    };
    let width = area.width.saturating_sub(2).min(76);
    // Long lines, such as a folder's path, go on to the next line, so the
    // keys at the bottom of a card are always shown. The events card cuts
    // lines instead, because each event is one line in `kk events`.
    let inner = (width as usize).saturating_sub(3).max(1);
    let cut_lines = matches!(tui.overlay, Overlay::Events { .. });
    let lines: Vec<String> = lines
        .iter()
        .flat_map(|line| {
            let chars: Vec<char> = line.chars().collect();
            if chars.len() <= inner {
                return vec![line.clone()];
            }
            if cut_lines {
                return vec![chars[..inner - 1].iter().chain(['…'].iter()).collect()];
            }
            chars
                .chunks(inner)
                .map(|piece| piece.iter().collect())
                .collect()
        })
        .collect();
    let height = (lines.len() as u16 + 2).min(area.height);
    let x = area.x + (area.width - width) / 2;
    let y = if at_bottom {
        area.y + area.height - height
    } else {
        area.y + (area.height - height) / 2
    };
    let card = Rect::new(x, y, width, height);
    frame.render_widget(Clear, card);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(palette.rule)
        .title(format!(" {title} "));
    let text: Vec<Line<'static>> = lines
        .into_iter()
        .map(|line| Line::from(format!(" {line}")))
        .collect();
    frame.render_widget(Paragraph::new(text).block(block), card);
}

/// The approval card: where the work goes, its exact tip, its revisions
/// and changes, its checks, and how to see it, as the spec draws it
/// (`docs/reference/book/10-interface/spec.md#approvals`).
fn approval_lines(approval: &Approval) -> Vec<String> {
    let card = &approval.card;
    let mut lines = Vec::new();
    if let Some(refused) = &approval.refused {
        lines.push(refused.clone());
        lines.push(String::new());
    }
    lines.push(format!("into       {}", card.into));
    // "recorded": the tip is the one kiki stored for this approval, so a
    // yes covers exactly it.
    lines.push(format!("tip        {} (recorded)", short(&card.tip)));
    for (at, title) in card.revisions.iter().enumerate() {
        if at == 0 {
            lines.push(format!("revisions  {:<3} {title}", card.revisions.len()));
        } else {
            lines.push(format!("               {title}"));
        }
    }
    if card.revisions.is_empty() {
        lines.push("revisions  0".to_string());
    }
    lines.push(format!(
        "changes    {}  +{} -{}",
        plural(card.files, "file"),
        card.added,
        card.removed
    ));
    if card.checks.is_empty() {
        lines.push("checks     none".to_string());
    }
    for (at, (command, state)) in card.checks.iter().enumerate() {
        let lead = if at == 0 { "checks" } else { "" };
        lines.push(format!("{lead:<10} {command}  {state}"));
    }
    lines.push(String::new());
    lines.push(format!(
        "see it:  jj diff --from {} --to {}",
        short(&card.base),
        short(&card.tip)
    ));
    if card.approval == "pr" {
        lines.push(match &card.pr_url {
            Some(url) => format!("decide on GitHub:  {url}"),
            None => "decide on GitHub, once its pull request is open".to_string(),
        });
    }
    lines.push(String::new());
    match &approval.reason {
        Some(reason) => {
            lines.push(format!("> reason  {reason}▏"));
            lines.push(String::new());
            lines.push("enter reject      esc back".to_string());
        }
        None if card.approval == "pr" => {
            lines.push("r reject with a reason      esc leave it waiting".to_string());
        }
        None => lines
            .push("a approve      r reject with a reason      esc leave it waiting".to_string()),
    }
    lines
}

/// Every key and the command it runs
/// (`docs/reference/book/10-interface/spec.md#keys`).
fn help_lines() -> Vec<String> {
    [
        ("↑ ↓  k j", "move", ""),
        ("tab", "between the tree and the attention list", ""),
        ("enter", "show the thread in Rex.app", "kk switch"),
        ("n", "new thread on trunk", "kk new --base trunk"),
        (
            "N",
            "new child of the selected thread",
            "kk new --base <thread>",
        ),
        ("p", "send the agent a prompt", "kk prompt"),
        ("a", "open the approval card", "kk approve"),
        ("x", "close the thread", "kk close"),
        ("o", "reopen a closed thread", "kk reopen"),
        ("s", "restart a stopped agent", "kk restart"),
        ("f", "show repair choices", "kk repair"),
        ("e", "show this thread's events", "kk events --thread"),
        ("z", "show or hide closed threads", "kk ls --all"),
        ("?", "show this help", ""),
        ("q", "quit; agents go on", ""),
    ]
    .iter()
    .map(|(key, what, command)| {
        format!("{key:<8} {what:<40} {command}")
            .trim_end()
            .to_string()
    })
    .chain(["".to_string(), "any key goes back".to_string()])
    .collect()
}
