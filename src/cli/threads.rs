//! `kk new`, `kk ls`, `kk status`, and `kk log`: making a thread and
//! seeing how threads stand.
//!
//! The rules are in `docs/reference/book/09-commands.md`. The glyphs are
//! in `docs/reference/book/10-interface/spec.md#glyphs`. Every state is
//! shown in words too, so nothing depends on color
//! (`docs/reference/book/02-invariants.md#state-is-readable-without-color`).

use std::collections::HashMap;

use rusqlite::Connection;
use serde_json::{Value, json};

use super::{Output, Started, begin, tilde};
use crate::catchup::{self, Repo};
use crate::config::{Config, Settings};
use crate::failure::Failure;
use crate::operations::Context;
use crate::outside::clock::utc_text;
use crate::thread::create::{self, Request, folder_name};
use crate::thread::view::{self, View};
use crate::thread::which::{self, Meant};

/// `kk new`: creates a thread and starts its agent.
pub(super) fn new(outside: &crate::outside::Outside, request: &Request) -> Result<Output, Failure> {
    let Started { cx, mut store, cwd } = begin(outside)?;
    let created = create::create(&cx, &mut store, &cwd, request)?;
    super::warn(&created.warnings);
    let settings = Config::load()?.settings(Some(&created.repo.root_path));
    let views = views(&cx, store.reader(), &settings, &created.repo, true)?;
    let thread = views
        .into_iter()
        .find(|view| view.row.thread_id == created.thread_id)
        .ok_or_else(|| Failure::failed("no_thread", "the new thread vanished"))?;
    let text = format!(
        "{}  on trunk {}  {}  {}\n  {}\nShow it: kk switch {}",
        thread.name(),
        short(&thread.row.synced_base),
        thread.row.harness,
        thread.row.mode,
        tilde(&thread.row.workspace),
        thread.name()
    );
    Ok(Output {
        json: thread.shape(),
        text,
    })
}

/// Every thread of a repo, worked out.
fn views(
    cx: &Context<'_>,
    conn: &Connection,
    settings: &Settings,
    repo: &Repo,
    with_closed: bool,
) -> Result<Vec<View>, Failure> {
    let op = catchup::seen_with(conn, &repo.repo_id)?
        .op_heads
        .first()
        .cloned();
    view::rows(conn, &repo.repo_id, with_closed)?
        .into_iter()
        .map(|row| view::view(cx, conn, settings, &repo.root_path, op.as_deref(), row))
        .collect()
}

/// `kk ls`: threads as a tree, each child under its parent.
pub(super) fn ls(
    outside: &crate::outside::Outside,
    all: bool,
    all_repos: bool,
) -> Result<Output, Failure> {
    let Started { cx, store, cwd } = begin(outside)?;
    let repos = if all_repos {
        catchup::repos(&store)?
    } else {
        catchup::repos_for(&store, &cwd)?
    };
    if repos.is_empty() {
        return Ok(Output {
            json: json!({ "repos": [] }),
            text: "No repos yet. Run `kk init` in a jj repository.".to_string(),
        });
    }
    let current = match which::resolve(&store, None, &cwd)? {
        Meant::Thread(id) => Some(id),
        _ => None,
    };
    let mut listed = Vec::new();
    let mut text = Vec::new();
    for repo in &repos {
        let settings = Config::load()?.settings(Some(&repo.root_path));
        let views = views(&cx, store.reader(), &settings, repo, all)?;
        let (json, lines) = repo_listing(
            &cx,
            store.reader(),
            &settings,
            repo,
            &views,
            current.as_deref(),
        )?;
        listed.push(json);
        text.extend(lines);
    }
    Ok(Output {
        json: json!({ "repos": listed }),
        text: text.join("\n"),
    })
}

/// One repo of `kk ls`: its JSON object and its lines of text.
fn repo_listing(
    cx: &Context<'_>,
    conn: &Connection,
    settings: &Settings,
    repo: &Repo,
    views: &[View],
    current: Option<&str>,
) -> Result<(Value, Vec<String>), Failure> {
    let trunk = catchup::seen_with(conn, &repo.repo_id)?.trunk;
    let live = view::live_agents(conn, &repo.repo_id)?;
    let limit = settings.limits.live_agents;
    let mut lines = vec![format!(
        "{}  trunk {}  {live} of {limit} agents live",
        folder_name(&repo.root_path),
        trunk.as_deref().map_or("unknown", short),
    )];
    lines.extend(tree_lines(cx, views, current));
    let json = json!({
        "repo_id": repo.repo_id,
        "path": repo.root_path,
        "trunk": trunk,
        "live_agents": live,
        "live_agents_limit": limit,
        "threads": views.iter().map(View::shape).collect::<Vec<_>>(),
    });
    Ok((json, lines))
}

/// The rows of the tree, each child under its parent, in the order the
/// threads were made.
fn tree_lines(cx: &Context<'_>, views: &[View], current: Option<&str>) -> Vec<String> {
    let ids: Vec<&str> = views
        .iter()
        .map(|view| view.row.thread_id.as_str())
        .collect();
    let mut children: HashMap<Option<&str>, Vec<&View>> = HashMap::new();
    for view in views {
        // A thread whose parent is not listed shows as a root.
        let parent = view
            .row
            .parent_id
            .as_deref()
            .filter(|parent| ids.contains(parent));
        children.entry(parent).or_default().push(view);
    }
    let mut rows: Vec<(String, &View)> = Vec::new();
    fn walk<'a>(
        children: &HashMap<Option<&str>, Vec<&'a View>>,
        parent: Option<&str>,
        prefix: &str,
        rows: &mut Vec<(String, &'a View)>,
    ) {
        let Some(list) = children.get(&parent) else {
            return;
        };
        for (at, view) in list.iter().enumerate() {
            let last = at + 1 == list.len();
            let lead = match parent {
                None => String::new(),
                Some(_) => format!("{prefix}{}", if last { "└ " } else { "├ " }),
            };
            rows.push((format!("{lead}{}", view.name()), view));
            let deeper = match parent {
                None => String::new(),
                Some(_) => format!("{prefix}{}", if last { "  " } else { "│ " }),
            };
            walk(children, Some(&view.row.thread_id), &deeper, rows);
        }
    }
    walk(&children, None, "", &mut rows);
    let width = rows
        .iter()
        .map(|(label, _)| label.chars().count())
        .max()
        .unwrap_or(0);
    rows.into_iter()
        .map(|(label, view)| {
            let margin = if current == Some(view.row.thread_id.as_str()) {
                "▸"
            } else {
                " "
            };
            let pad = width - label.chars().count();
            let state = state_words(view);
            let details = details(cx, view).join(", ");
            format!(
                "{margin} {label}{}  {}  {state:<12}{details}",
                " ".repeat(pad),
                base_glyph(view)
            )
            .trim_end()
            .to_string()
        })
        .collect()
}

/// The base column: `!` wins over `✗`, and `✗` over `↻`.
fn base_glyph(view: &View) -> &'static str {
    if view.has("diverged") || view.has("recovery") {
        "! "
    } else if view.has("conflicted") {
        "✗ "
    } else if view.has("behind") || view.has("updating") {
        "↻ "
    } else {
        "──"
    }
}

/// The agent or lifecycle column: a glyph and its word.
fn state_words(view: &View) -> String {
    let (glyph, word) = match view.row.lifecycle.as_str() {
        "creating" => ("…", "creating"),
        "closing" => ("…", "closing"),
        "failed" => ("!", "failed"),
        "closed" => ("□", "closed"),
        "proposed" => ("⇡", "proposed"),
        "arrived" => (
            "⤓",
            if view.row.arrived_how.as_deref() == Some("landed") {
                "landed"
            } else {
                "folded"
            },
        ),
        _ => (agent_glyph(view.agent.display), view.agent.display),
    };
    format!("{glyph} {word}")
}

fn agent_glyph(display: &str) -> &'static str {
    match display {
        "idle" => "○",
        "working" => "●",
        "finished" => "✓",
        "blocked" => "◐",
        _ => "·",
    }
}

/// The rest of a row, in words.
fn details(cx: &Context<'_>, view: &View) -> Vec<String> {
    let mut words = Vec::new();
    if view.row.created_by.is_some() {
        words.push("helper".to_string());
    }
    if view.finished_revisions > 0 {
        words.push(format!("{} finished", view.finished_revisions));
    }
    if view.unfinished_files > 0 {
        words.push(format!(
            "{} unfinished",
            plural(view.unfinished_files, "file", "files")
        ));
    }
    for condition in ["behind", "updating", "conflicted", "diverged", "recovery"] {
        if view.has(condition) {
            words.push(condition.to_string());
        }
    }
    if view.row.pinned {
        words.push("pinned".to_string());
    }
    if view.has("stale") {
        words.push(format!(
            "stale, untouched for {}",
            span(cx.now() - view.row.touched_at)
        ));
    }
    if view.agent.display == "working"
        && let Some(at) = view.agent.last_hook_at
    {
        words.push(format!("last hook {} ago", span(cx.now() - at)));
    }
    words
}

/// `kk status`: one thread, or the repo when no thread is meant.
pub(super) fn status(
    outside: &crate::outside::Outside,
    thread: Option<&str>,
) -> Result<Output, Failure> {
    let Started { cx, store, cwd } = begin(outside)?;
    let conn = store.reader();
    let thread_id = match which::resolve(&store, thread, &cwd)? {
        Meant::Thread(id) => id,
        Meant::Repo(repo) => return repo_status(&cx, conn, &repo),
        Meant::Nothing => {
            return Err(Failure::new(
                2,
                "no_thread",
                "kk status needs a thread or a repo: name a thread, or run it in a repo's folder",
            )
            .with_next("kk ls"));
        }
    };
    let (repo, view) = one_view(&cx, conn, &thread_id)?;
    let row = &view.row;

    let notes_waiting: i64 = count(
        conn,
        "SELECT COUNT(*) FROM notes WHERE thread_id = ?1 AND kind <> 'prompt'
           AND seen_at IS NULL AND gave_up_at IS NULL",
        &row.thread_id,
    )?;
    let messages_waiting: i64 = count(
        conn,
        "SELECT COUNT(*) FROM notes WHERE thread_id = ?1 AND kind = 'prompt'
           AND given_at IS NULL AND gave_up_at IS NULL",
        &row.thread_id,
    )?;
    let last_message = row.result["last_message"].as_str().map(str::to_string);
    let events = notable_events(conn, &row.thread_id)?;
    let base_name = view
        .parent_name
        .clone()
        .unwrap_or_else(|| "trunk".to_string());

    let mut shape = view.shape();
    shape["base"] = json!({ "thread": view.parent_name, "commit": row.synced_base });
    shape["update"] = match &view.update {
        Some((state, to)) => json!({ "to": to, "shape": null, "state": state, "reason": null }),
        None => Value::Null,
    };
    shape["notes_waiting"] = json!(notes_waiting);
    shape["messages_waiting"] = json!(messages_waiting);
    shape["last_message"] = json!(last_message);
    shape["arrival"] = Value::Null;
    shape["problems"] = json!(problems(&view));
    shape["events"] = json!(events);

    let mut states = vec![row.lifecycle.clone()];
    states.extend(view.conditions.iter().map(|word| word.to_string()));
    let since = view
        .agent
        .last_hook_at
        .map(|at| format!(" {} ago", span(cx.now() - at)))
        .unwrap_or_default();
    let mut lines = vec![format!(
        "{}  {}     {} {}{since}",
        row.slug,
        states.join(", "),
        agent_glyph(view.agent.display),
        view.agent.display
    )];
    let update = match &view.update {
        Some((state, to)) => format!(" → {} {state}", short(to)),
        None => String::new(),
    };
    lines.push(format!(
        "  base      {base_name} {}{update}",
        short(&row.synced_base)
    ));
    let mut work = format!(
        "  work      {}, tip {}, bookmark {}",
        plural(
            view.finished_revisions,
            "finished revision",
            "finished revisions"
        ),
        short(&view.finished_tip),
        row.bookmark.as_deref().unwrap_or("none")
    );
    if view.unfinished_files > 0 {
        work.push_str(&format!(
            ", {} unfinished",
            plural(view.unfinished_files, "file", "files")
        ));
    }
    lines.push(work);
    if !row.unsaved.is_empty() {
        lines.push(format!("  unsaved   {}", row.unsaved.join(", ")));
    }
    lines.push(format!(
        "  agent     {}, {}, {}",
        row.harness, row.mode, row.permissions
    ));
    lines.push(format!("  folder    {}", tilde(&row.workspace)));
    if let Some(message) = &last_message {
        lines.push(format!("  last said {message:?}"));
    }
    if messages_waiting + notes_waiting > 0 {
        lines.push(format!(
            "  waiting   {} and {}",
            plural(messages_waiting as usize, "message", "messages"),
            plural(notes_waiting as usize, "note", "notes")
        ));
    }
    lines.push("  gates     none".to_string());
    for event in &events {
        lines.push(format!(
            "  event     {} at {}",
            event["kind"].as_str().unwrap_or_default(),
            event["time"].as_str().unwrap_or_default()
        ));
    }
    let _ = repo;
    Ok(Output {
        json: shape,
        text: lines.join("\n"),
    })
}

/// What `kk repair` would list for this thread, as far as this build
/// knows: a failed create, and a chain that cannot be read.
fn problems(view: &View) -> Vec<Value> {
    let mut found = Vec::new();
    if view.row.lifecycle == "failed" {
        found.push(json!({ "kind": "failed", "detail": "creating the thread did not finish", "choices": [] }));
    }
    if let Some(reason) = view
        .row
        .diverged
        .clone()
        .or_else(|| view.chain.as_ref().and_then(|chain| chain.diverged.clone()))
    {
        found.push(json!({ "kind": "diverged", "detail": reason, "choices": [] }));
    }
    found
}

/// The thread's events that a person may need to see: each loud one, and
/// the few silent ones that explain a problem.
fn notable_events(conn: &Connection, thread_id: &str) -> Result<Vec<Value>, Failure> {
    let mut statement = conn
        .prepare(
            "SELECT seq, at, kind, detail FROM events
             WHERE thread_id = ?1 AND (level = 'loud' OR kind IN
               ('wrong_account_folder','launch_failed','thread_failed'))
             ORDER BY seq DESC LIMIT 5",
        )
        .map_err(db("read the thread's events"))?;
    let rows = statement
        .query_map([thread_id], |row| {
            Ok(json!({
                "seq": row.get::<_, i64>(0)?,
                "time": utc_text(row.get(1)?),
                "kind": row.get::<_, String>(2)?,
                "detail": serde_json::from_str::<Value>(&row.get::<_, String>(3)?).unwrap_or(Value::Null),
            }))
        })
        .map_err(db("read the thread's events"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(db("read the thread's events"))?;
    Ok(rows.into_iter().rev().collect())
}

/// `kk status` with no current thread: the repo's line from `kk ls`, the
/// watcher, and the attention list.
fn repo_status(cx: &Context<'_>, conn: &Connection, repo: &Repo) -> Result<Output, Failure> {
    let settings = Config::load()?.settings(Some(&repo.root_path));
    let views = views(cx, conn, &settings, repo, false)?;
    let (repo_json, lines) = repo_listing(cx, conn, &settings, repo, &views, None)?;
    let mut attention = Vec::new();
    for view in &views {
        let why = if view.row.lifecycle == "failed" {
            Some("failed")
        } else if view.agent.display == "blocked" {
            Some("agent_blocked")
        } else if view.has("diverged") {
            Some("diverged")
        } else {
            None
        };
        if let Some(kind) = why {
            attention.push(
                json!({ "thread": view.name(), "thread_id": view.row.thread_id, "kind": kind }),
            );
        }
    }
    let mut statement = conn
        .prepare(
            "SELECT o.thread_id, t.slug, o.error FROM operations o
             JOIN threads t ON t.thread_id = o.thread_id
             WHERE o.repo_id = ?1 AND o.state = 'stuck'",
        )
        .map_err(db("read stuck operations"))?;
    let stuck = statement
        .query_map([&repo.repo_id], |row| {
            Ok(json!({
                "thread_id": row.get::<_, String>(0)?,
                "thread": row.get::<_, String>(1)?,
                "kind": "operation_stuck",
                "detail": row.get::<_, Option<String>>(2)?,
            }))
        })
        .map_err(db("read stuck operations"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(db("read stuck operations"))?;
    attention.extend(stuck);

    let watcher = crate::watch::status(cx, conn)?;
    let mut text = vec![
        lines[0].clone(),
        format!(
            "  watcher   {}",
            crate::watch::status_text(&watcher, cx.now())
        ),
    ];
    if attention.is_empty() {
        text.push("  attention none".to_string());
    }
    for item in &attention {
        text.push(format!(
            "  attention {}  {}",
            item["thread"].as_str().unwrap_or_default(),
            item["kind"].as_str().unwrap_or_default()
        ));
    }
    Ok(Output {
        json: json!({
            "repo": repo_json,
            "watcher": super::watch::status_json(&watcher),
            "attention": attention,
        }),
        text: text.join("\n"),
    })
}

/// One thread's view and its repo.
fn one_view(cx: &Context<'_>, conn: &Connection, thread_id: &str) -> Result<(Repo, View), Failure> {
    let row = view::row(conn, thread_id)?
        .ok_or_else(|| Failure::new(2, "no_thread", format!("there is no thread {thread_id}")))?;
    let repo = catchup::repos_with(conn)?
        .into_iter()
        .find(|repo| repo.repo_id == row.repo_id)
        .ok_or_else(|| Failure::new(2, "no_repo", "the thread's repo is not registered"))?;
    let settings = Config::load()?.settings(Some(&repo.root_path));
    let op = catchup::seen_with(conn, &repo.repo_id)?
        .op_heads
        .first()
        .cloned();
    let view = view::view(cx, conn, &settings, &repo.root_path, op.as_deref(), row)?;
    Ok((repo, view))
}

/// `kk log`: a thread's revisions, then trunk. With no current thread,
/// one line for trunk and one for each thread's finished tip.
pub(super) fn log(
    outside: &crate::outside::Outside,
    thread: Option<&str>,
) -> Result<Output, Failure> {
    let Started { cx, store, cwd } = begin(outside)?;
    let conn = store.reader();
    let thread_id = match which::resolve(&store, thread, &cwd)? {
        Meant::Thread(id) => id,
        Meant::Repo(repo) => return repo_log(&cx, conn, &repo),
        Meant::Nothing => {
            return Err(Failure::new(
                2,
                "no_thread",
                "kk log needs a thread or a repo: name a thread, or run it in a repo's folder",
            )
            .with_next("kk ls"));
        }
    };
    let (repo, view) = one_view(&cx, conn, &thread_id)?;
    let mut lines = vec![format!("{}   {}", view.name(), state_words(&view))];
    let mut revisions = Vec::new();
    if let Some(chain) = &view.chain {
        for revision in &chain.revisions {
            let mark = if revision.working {
                "@"
            } else if revision.finished {
                "●"
            } else {
                "○"
            };
            let title = if revision.empty && revision.working {
                "(empty)".to_string()
            } else if revision.title.is_empty() {
                "(no description)".to_string()
            } else {
                revision.title.clone()
            };
            let mut notes = Vec::new();
            if chain.tip.as_deref() == Some(revision.commit.as_str()) {
                notes.push("finished tip".to_string());
            }
            if revision.conflict {
                notes.push("conflicted".to_string());
            }
            if revision.working && !revision.empty {
                notes.push(format!(
                    "unfinished, {}",
                    plural(view.unfinished_files, "file", "files")
                ));
            }
            lines.push(
                format!(
                    "  {mark}  {}  {title:<40} {}",
                    short(&revision.commit),
                    notes.join(", ")
                )
                .trim_end()
                .to_string(),
            );
            revisions.push(json!({
                "commit": revision.commit,
                "change": revision.change,
                "description": revision.title,
                "working": revision.working,
                "finished": revision.finished,
                "empty": revision.empty,
                "conflict": revision.conflict,
                "finished_tip": chain.tip.as_deref() == Some(revision.commit.as_str()),
            }));
        }
    }
    let trunk = trunk_line(&cx, &repo, conn)?;
    lines.push(trunk.0);
    Ok(Output {
        json: json!({
            "threads": [{ "thread": view.shape(), "revisions": revisions }],
            "trunk": trunk.1,
        }),
        text: lines.join("\n"),
    })
}

/// `kk log` in a repo with no current thread.
fn repo_log(cx: &Context<'_>, conn: &Connection, repo: &Repo) -> Result<Output, Failure> {
    let settings = Config::load()?.settings(Some(&repo.root_path));
    let views = views(cx, conn, &settings, repo, false)?;
    let trunk = trunk_line(cx, repo, conn)?;
    let mut lines = vec![trunk.0];
    for view in &views {
        lines.push(format!(
            "{}  {}  finished tip, {}",
            view.name(),
            short(&view.finished_tip),
            plural(
                view.finished_revisions,
                "finished revision",
                "finished revisions"
            )
        ));
    }
    Ok(Output {
        json: json!({
            "trunk": trunk.1,
            "threads": views.iter().map(View::shape).collect::<Vec<_>>(),
        }),
        text: lines.join("\n"),
    })
}

/// `trunk 4f1c2a90  Upgrade the test runner`, and its JSON.
fn trunk_line(
    cx: &Context<'_>,
    repo: &Repo,
    conn: &Connection,
) -> Result<(String, Value), Failure> {
    let seen = catchup::seen_with(conn, &repo.repo_id)?;
    let Some(trunk) = seen.trunk else {
        return Ok(("trunk unknown".to_string(), Value::Null));
    };
    let title = match seen.op_heads.first() {
        Some(op) => cx
            .outside
            .jj
            .read_at(
                &repo.root_path,
                op,
                &[
                    "log",
                    "--no-graph",
                    "-r",
                    &trunk,
                    "-T",
                    "description.first_line()",
                ],
            )
            .map(|output| output.stdout_text().trim().to_string())
            .unwrap_or_default(),
        None => String::new(),
    };
    Ok((
        format!("trunk {}  {title}", short(&trunk))
            .trim_end()
            .to_string(),
        json!({ "commit": trunk, "description": title }),
    ))
}

fn count(conn: &Connection, sql: &str, thread_id: &str) -> Result<i64, Failure> {
    conn.query_row(sql, [thread_id], |row| row.get(0))
        .map_err(db("count notes"))
}

/// A commit id cut to 8 characters, for text.
pub(super) fn short(commit: &str) -> &str {
    &commit[..commit.len().min(8)]
}

fn plural(count: usize, one: &str, many: &str) -> String {
    if count == 1 {
        format!("1 {one}")
    } else {
        format!("{count} {many}")
    }
}

/// A span of time in rough words: `40 s`, `2 min`, `3 h`, `5 days`, or
/// `5 weeks`.
fn span(ms: i64) -> String {
    let seconds = (ms / 1000).max(0);
    match seconds {
        0..=59 => format!("{seconds} s"),
        60..=3599 => format!("{} min", seconds / 60),
        3600..=86_399 => format!("{} h", seconds / 3600),
        86_400..=1_209_599 => format!("{} days", seconds / 86_400),
        _ => format!("{} weeks", seconds / 604_800),
    }
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
