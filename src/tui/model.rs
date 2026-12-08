//! What the TUI shows, read from kiki's database and worked out ahead of
//! drawing, so that a draw never reads anything.
//!
//! The rows come from the same code as `kk ls` and `kk status`:
//! [`crate::thread::view`] for each thread, [`crate::cli::attention`]
//! for the attention list, and [`crate::watch::status`] for the watcher.

use std::path::Path;

use crate::catchup::{self, Repo};
use crate::cli::attention::Item;
use crate::cli::threads::{self as commands, plural, short, span};
use crate::cli::tilde;
use crate::config::{Config, Theme};
use crate::failure::Failure;
use crate::operations::Context;
use crate::store::Store;
use crate::thread::create::folder_name;
use crate::thread::view::{self, View};
use crate::thread::which::{self, Meant};

/// Everything on the screen except what the person is doing with it.
pub(super) struct Model {
    pub repos: Vec<RepoModel>,
    pub watcher_running: bool,
    pub theme: Theme,
}

pub(super) struct RepoModel {
    /// The repo's folder name, such as `kestrel`.
    pub name: String,
    /// Trunk's commit, cut short, or `unknown`.
    pub trunk: String,
    pub live: i64,
    pub limit: u32,
    pub rows: Vec<RowModel>,
    pub attention: Vec<AttentionModel>,
}

/// A feeling for a glyph or a word, which the theme turns into a color.
/// Every state already has its own glyph or word, so the color only helps
/// the eye (`docs/reference/book/10-interface/spec.md#glyphs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tone {
    Plain,
    Busy,
    Done,
    Waiting,
    Problem,
    Quiet,
}

/// One thread's row in the tree.
pub(super) struct RowModel {
    pub thread_id: String,
    pub name: String,
    /// The tree lines left of the name, such as `│  ├─ `.
    pub lead: String,
    pub base: &'static str,
    pub base_tone: Tone,
    pub agent: &'static str,
    pub agent_tone: Tone,
    /// The most important state in words.
    pub words: String,
    /// Whether `words` names a problem. Narrow screens show only those.
    pub problem: bool,
    /// `helper` and `pinned`, when they apply.
    pub marks: Vec<&'static str>,
    pub harness: String,
    /// Whether this is the thread `kk` was started from.
    pub current: bool,
    pub closed: bool,
    /// The lines under the tree for the selected row.
    pub details: Vec<String>,
}

/// One line of the attention list.
pub(super) struct AttentionModel {
    pub thread_id: String,
    pub thread: String,
    pub glyph: &'static str,
    pub words: String,
    /// One or two words for a narrow screen, such as `prompt` for
    /// `waiting on a permission prompt`.
    pub short: &'static str,
    /// How long ago the cause began, such as `6m`, or empty if unknown.
    pub age: String,
    /// The key that helps, and what it does.
    pub help: &'static str,
}

impl Model {
    /// The repos to show: the one around `cwd`, or every registered one.
    pub fn repos(store: &Store, cwd: &Path) -> Result<Vec<Repo>, Failure> {
        let here = catchup::repos_for(store, cwd)?;
        if here.is_empty() {
            catchup::repos(store)
        } else {
            Ok(here)
        }
    }

    /// Reads everything again. It does not catch up: the TUI catches up
    /// when it opens and before each action, and in between it only reads.
    pub fn read(
        cx: &Context<'_>,
        store: &Store,
        cwd: &Path,
        show_closed: bool,
    ) -> Result<Model, Failure> {
        let conn = store.reader();
        let config = Config::load()?;
        let current = match which::resolve(store, None, cwd)? {
            Meant::Thread(id) => Some(id),
            _ => None,
        };
        let repos = Model::repos(store, cwd)?;
        let theme = config
            .settings(repos.first().map(|repo| repo.root_path.as_path()))
            .ui
            .theme;
        let mut shown = Vec::new();
        for repo in &repos {
            let settings = config.settings(Some(&repo.root_path));
            let views = commands::views(cx, conn, &settings, repo, show_closed)?;
            let open: Vec<View> = views
                .iter()
                .filter(|view| view.row.lifecycle != "closed")
                .cloned()
                .collect();
            let attention = crate::cli::attention::attention(cx, store, repo, &open)?
                .iter()
                .map(|item| attention_line(item, cx.now()))
                .collect();
            let tree = view::tree(&views);
            let leads = view::tree_leads(&tree, true, ["├─ ", "└─ ", "│  ", "   "]);
            let rows = tree
                .iter()
                .zip(leads)
                .map(|(row, lead)| row_model(cx, row.view, lead, current.as_deref()))
                .collect();
            shown.push(RepoModel {
                name: folder_name(&repo.root_path),
                trunk: catchup::seen_with(conn, &repo.repo_id)?
                    .trunk
                    .as_deref()
                    .map_or("unknown".to_string(), |trunk| short(trunk).to_string()),
                live: view::live_agents(conn, &repo.repo_id)?,
                limit: settings.limits.live_agents,
                rows,
                attention,
            });
        }
        Ok(Model {
            repos: shown,
            watcher_running: crate::watch::status(cx, conn)?.running,
            theme,
        })
    }
}

fn row_model(cx: &Context<'_>, view: &View, lead: String, current: Option<&str>) -> RowModel {
    let row = &view.row;
    let (agent, agent_word) = view::state_glyph(view);
    let base = view::base_glyph(view);
    let base_tone = match base {
        "!" | "✗" => Tone::Problem,
        "↻" => Tone::Busy,
        _ => Tone::Quiet,
    };
    let agent_tone = match agent_word {
        "working" | "creating" | "closing" | "proposed" => Tone::Busy,
        "finished" | "landed" | "folded" => Tone::Done,
        "blocked" | "idle" => Tone::Waiting,
        "failed" => Tone::Problem,
        _ => Tone::Quiet,
    };
    let (words, problem) = words(view, agent_word);
    let mut marks = Vec::new();
    if row.created_by.is_some() {
        marks.push("helper");
    }
    if row.pinned {
        marks.push("pinned");
    }
    RowModel {
        thread_id: row.thread_id.clone(),
        name: row.slug.clone(),
        lead,
        base,
        base_tone,
        agent,
        agent_tone,
        words,
        problem,
        marks,
        harness: row.harness.clone(),
        current: current == Some(row.thread_id.as_str()),
        closed: row.lifecycle == "closed",
        details: details(cx, view, agent_word),
    }
}

/// The one state a row has room for in words: the first of the spec's
/// list that is true, and whether it is a problem
/// (`docs/reference/book/10-interface/spec.md#thread-tree`).
fn words(view: &View, agent_word: &str) -> (String, bool) {
    let base = view.parent_name.as_deref().unwrap_or("trunk");
    if view.row.lifecycle == "failed" {
        return ("failed: kk repair".to_string(), true);
    }
    for problem in ["diverged", "recovery"] {
        if view.has(problem) {
            return (problem.to_string(), true);
        }
    }
    if view.has("conflicted") {
        return ("conflicted".to_string(), true);
    }
    if view.has("blocked") {
        return if view.agent.live {
            ("blocked".to_string(), true)
        } else {
            ("blocked: agent crashed".to_string(), true)
        };
    }
    if view.has("behind") {
        return (format!("behind {base}"), false);
    }
    if view.has("updating") {
        return ("updating".to_string(), false);
    }
    if view.unfinished_files > 0 && !view.asking {
        return (
            format!(
                "unfinished, {}",
                plural(view.unfinished_files, "file", "files")
            ),
            false,
        );
    }
    if view.has("stale") {
        return ("stale".to_string(), false);
    }
    (agent_word.to_string(), false)
}

/// What `kk status` would say, in three short lines: the base and the
/// work, the mode and the folder, then every state and the time since the
/// last hook. A hung agent still says `working`, so that time is the clue.
fn details(cx: &Context<'_>, view: &View, agent_word: &str) -> Vec<String> {
    let row = &view.row;
    let base = view.parent_name.as_deref().unwrap_or("trunk");
    let unfinished = if view.unfinished_files > 0 {
        format!(
            "unfinished, {}",
            plural(view.unfinished_files, "file", "files")
        )
    } else {
        "nothing unfinished".to_string()
    };
    let mut states = vec![row.lifecycle.clone()];
    states.extend(view.conditions.iter().map(|word| word.to_string()));
    if row.lifecycle == "active" {
        states.push(format!("agent {agent_word}"));
    }
    if row.created_by.is_some() {
        states.push("helper".to_string());
    }
    if row.pinned {
        states.push("pinned".to_string());
    }
    let hook = match view.agent.last_hook_at {
        Some(at) => format!("last hook {} ago", span(cx.now() - at)),
        None => "no hook yet".to_string(),
    };
    vec![
        format!(
            "base {base} ({})   {} finished   {unfinished}",
            short(&row.synced_base),
            view.finished_revisions
        ),
        format!(
            "{}, {}   {}   {}",
            row.mode,
            row.permissions,
            row.harness,
            tilde(&row.workspace)
        ),
        format!("{}   {hook}", states.join(", ")),
    ]
}

/// An attention item in the TUI's words, with the key that helps. The
/// words and keys follow the table in
/// `docs/reference/book/10-interface/spec.md#attention-list`.
fn attention_line(item: &Item, now: i64) -> AttentionModel {
    let about = item.about.as_deref();
    let (glyph, words, short, help) = match (item.kind, item.why) {
        ("agent_crashed", _) => ("◐", "agent crashed".to_string(), "crashed", "s: restart"),
        ("rex_restarted", _) => (
            "·",
            format!("Rex restarted, {}", about.unwrap_or("agents stopped")),
            "Rex restarted",
            "kk restart --all",
        ),
        ("rex_server_bad", _) => ("!", "Rex server".to_string(), "Rex server", "kk repair"),
        ("operation_stuck", _) => ("!", "stuck operation".to_string(), "stuck", "f: repair"),
        ("trash_late_edit", _) => (
            "!",
            "late edit in trash".to_string(),
            "late edit",
            "kk trash restore",
        ),
        ("agent_blocked", Some("hooks_not_trusted")) => (
            "◐",
            "hooks not trusted".to_string(),
            "untrusted",
            "kk account trust",
        ),
        ("agent_blocked", Some("gave_up")) | ("delivery_failed", _) => (
            "◐",
            "could not continue".to_string(),
            "gave up",
            "p: prompt",
        ),
        ("agent_blocked", _) => (
            "◐",
            "waiting on a permission prompt".to_string(),
            "prompt",
            "enter: show",
        ),
        ("conflicted", _) => (
            "✗",
            about.map_or("conflict".to_string(), |file| format!("conflict in {file}")),
            "conflict",
            "enter: show",
        ),
        ("base_change_undone", _) => (
            "·",
            about.map_or("base change undone".to_string(), |file| {
                format!("base change undone in {file}")
            }),
            "undone",
            "enter: show",
        ),
        ("recovery", _) => ("!", "recovery".to_string(), "recovery", "f: repair"),
        ("diverged", _) => ("!", "diverged".to_string(), "diverged", "f: repair"),
        ("gate_failed", _) => ("◐", "checks failed".to_string(), "checks", "p: prompt"),
        ("approval_wanted", _) => ("⇡", "approval wanted".to_string(), "approval", "a: approve"),
        ("trash_disk_low", _) => (
            "!",
            about.map_or("trash disk low".to_string(), |free| {
                format!("trash disk low, {free}")
            }),
            "disk low",
            "kk trash empty",
        ),
        ("failed", _) => ("!", "creating it failed".to_string(), "failed", "f: repair"),
        ("usage_limit", _) => ("◐", "usage limit".to_string(), "limit", "enter: show"),
        ("two_harnesses", _) => ("!", "two harnesses".to_string(), "two agents", "f: repair"),
        ("agent_outlived_server", _) => (
            "!",
            "agent outlived Rex".to_string(),
            "outlived Rex",
            "f: repair",
        ),
        ("folder_missing", _) => ("!", "folder missing".to_string(), "no folder", "f: repair"),
        ("bookmark_moved", _) => ("!", "bookmark moved".to_string(), "bookmark", "f: repair"),
        // Saved by the watcher, so the words say how old the check is.
        ("terminal_missing", _) => (
            "!",
            format!("terminal missing{}", checked(item, now)),
            "no terminal",
            "f: repair",
        ),
        ("two_terminals", _) => (
            "!",
            format!("two terminals{}", checked(item, now)),
            "two terminals",
            "f: repair",
        ),
        ("workspace_unknown", _) => (
            "!",
            format!("jj lost its workspace{}", checked(item, now)),
            "no workspace",
            "f: repair",
        ),
        ("reopen_left_edits", _) => (
            "!",
            "reopen left edits".to_string(),
            "left edits",
            "f: repair",
        ),
        _ => ("!", "needs you".to_string(), "needs you", "f: repair"),
    };
    AttentionModel {
        // An item that belongs to no thread, such as a bad Rex server or a
        // low disk, has an empty id, and no key acts on it.
        thread_id: item.thread_id.clone().unwrap_or_default(),
        thread: item.thread.clone().unwrap_or_else(|| "kiki".to_string()),
        glyph,
        words,
        short,
        age: item.since.map(|at| age(now - at)).unwrap_or_default(),
        help,
    }
}

/// `, checked 6m ago` for a problem the watcher's checks saved.
fn checked(item: &Item, now: i64) -> String {
    item.checked_at
        .map(|at| format!(", checked {} ago", age(now - at)))
        .unwrap_or_default()
}

/// A short age for a narrow column: `40s`, `6m`, `3h`, or `2d`.
fn age(ms: i64) -> String {
    let seconds = (ms / 1000).max(0);
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3_600 => format!("{}m", seconds / 60),
        3_600..86_400 => format!("{}h", seconds / 3_600),
        _ => format!("{}d", seconds / 86_400),
    }
}
