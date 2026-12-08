//! `kk new`, `kk ls`, `kk status`, and `kk log`: making a thread and
//! seeing how threads stand.
//!
//! The rules are in `docs/reference/book/09-commands.md`. The glyphs are
//! in `docs/reference/book/10-interface/spec.md#glyphs`. Every state is
//! shown in words too, so nothing depends on color
//! (`docs/reference/book/02-invariants.md#state-is-readable-without-color`).

use rusqlite::Connection;
use serde_json::{Value, json};

use super::{Output, Started, begin, tilde};
use crate::catchup::{self, Repo};
use crate::chain::Bookmark;
use crate::config::{Config, Settings};
use crate::failure::Failure;
use crate::operations::Context;
use crate::outside::clock::utc_text;
use crate::store::Store;
use crate::thread::create::{self, Request, folder_name};
use crate::thread::view::{self, View};
use crate::thread::which::{self, Meant};

/// `kk new`: creates a thread and starts its agent.
pub(crate) fn new(outside: &crate::outside::Outside, request: &Request) -> Result<Output, Failure> {
    let Started { cx, mut store, cwd } = begin(outside)?;
    let created = create::create(&cx, &mut store, &cwd, request)?;
    super::warn(&created.warnings);
    let settings = Config::load()?.settings(Some(&created.repo.root_path));
    let views = views(&cx, store.reader(), &settings, &created.repo, true)?;
    let thread = views
        .into_iter()
        .find(|view| view.row.thread_id == created.thread_id)
        .ok_or_else(|| Failure::failed("no_thread", "the new thread vanished"))?;
    let mut text: String = created
        .notes
        .iter()
        .map(|note| format!("note: {note}\n"))
        .collect();
    text.push_str(&format!(
        "{}  on {} {}  {}  {}\n  {}\nShow it: kk switch {}",
        thread.name(),
        created.parent.as_deref().unwrap_or("trunk"),
        short(&thread.row.synced_base),
        thread.row.harness,
        thread.row.mode,
        tilde(&thread.row.workspace),
        thread.name()
    ));
    Ok(Output {
        json: thread.shape(),
        text,
    })
}

/// `kk set <thread>`: changes a thread's settings.
pub(crate) fn set(
    outside: &crate::outside::Outside,
    request: &crate::thread::set::Request,
) -> Result<Output, Failure> {
    crate::caller::require_owner("kk set")?;
    let Started { cx, mut store, cwd } = begin(outside)?;
    let changed = crate::thread::set::set(&cx, &mut store, &cwd, request)?;
    let (_, view) = one_view(&cx, store.reader(), &changed.thread_id)?;
    let mut lines = Vec::new();
    let was = |name: &str| {
        changed.changes.get(name).map(|change| {
            format!(
                "{} (was {})",
                change["to"].as_str().unwrap_or_default(),
                change["from"].as_str().unwrap_or_default()
            )
        })
    };
    if let Some(mode) = was("mode") {
        lines.push(format!(
            "  mode         {mode}; counts from the next command"
        ));
    }
    if let Some(permissions) = was("permissions") {
        lines.push(format!(
            "  permissions  {permissions}; counts from the next start of its agent, such as kk restart {}",
            view.name()
        ));
    }
    if let Some(pinned) = changed.changes.get("pinned") {
        lines.push(if pinned["to"] == true {
            "  pinned       yes; it gets no more updates from trunk".to_string()
        } else {
            "  pinned       no; it follows trunk again from the next trunk update".to_string()
        });
    }
    let head = if lines.is_empty() {
        format!("{}  nothing changed", view.name())
    } else {
        view.name().to_string()
    };
    lines.insert(0, head);
    if !changed.narrowed.is_empty() {
        lines.push(format!(
            "narrowed below it: {}",
            changed.narrowed.join(", ")
        ));
    }
    let mut json = view.shape();
    json["changed"] = Value::Object(changed.changes.clone());
    json["narrowed"] = json!(changed.narrowed);
    Ok(Output {
        json,
        text: lines.join("\n"),
    })
}

/// Every thread of a repo, worked out.
pub(crate) fn views(
    cx: &Context<'_>,
    conn: &Connection,
    settings: &Settings,
    repo: &Repo,
    with_closed: bool,
) -> Result<Vec<View>, Failure> {
    let mut chains = view::chains(cx, conn, &repo.root_path, &repo.repo_id);
    view::rows(conn, &repo.repo_id, with_closed)?
        .into_iter()
        .map(|row| {
            let chain = chains.remove(&row.thread_id);
            view::view(cx, conn, settings, chain, row)
        })
        .collect()
}

/// `kk ls`: threads as a tree, each child under its parent.
pub(crate) fn ls(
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
    let rows = view::tree(views);
    let leads = view::tree_leads(&rows, false, ["├ ", "└ ", "│ ", "  "]);
    let labels: Vec<String> = rows
        .iter()
        .zip(&leads)
        .map(|(row, lead)| format!("{lead}{}", row.view.name()))
        .collect();
    let width = labels
        .iter()
        .map(|label| label.chars().count())
        .max()
        .unwrap_or(0);
    rows.iter()
        .zip(labels)
        .map(|(row, label)| {
            let view = row.view;
            let margin = if current == Some(view.row.thread_id.as_str()) {
                "▸"
            } else {
                " "
            };
            let pad = width - label.chars().count();
            let state = state_words(view);
            let details = details(cx, view).join(", ");
            format!(
                "{margin} {label}{}  {:<2}  {state:<12}{details}",
                " ".repeat(pad),
                view::base_glyph(view)
            )
            .trim_end()
            .to_string()
        })
        .collect()
}

/// The agent or lifecycle column: a glyph and its word.
fn state_words(view: &View) -> String {
    let (glyph, word) = view::state_glyph(view);
    format!("{glyph} {word}")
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
    if view.asking {
        words.push(format!(
            "asked to finish {}",
            plural(view.unfinished_files, "file", "files")
        ));
    } else if view.unfinished_files > 0 {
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
    match view.chain.as_ref().map(|chain| &chain.bookmark) {
        Some(Bookmark::Moved { .. }) => words.push("bookmark moved".to_string()),
        Some(Bookmark::Gone) => words.push("bookmark gone".to_string()),
        _ => {}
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
/// The `gates` line of `kk status`: where the newest arrival stands.
fn gates_line(arrival: &Value) -> String {
    let Some(state) = arrival["state"].as_str() else {
        return "  gates     none".to_string();
    };
    let target = arrival["target"].as_str().unwrap_or("trunk");
    let tip = short(arrival["tip"].as_str().unwrap_or_default());
    let checks: Vec<String> = arrival["checks"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|check| {
            format!(
                "{} {}",
                check["command"].as_str().unwrap_or_default(),
                check["state"].as_str().unwrap_or_default()
            )
        })
        .collect();
    let mut line = format!("  gates     {state} at {tip}, into {target}");
    if !checks.is_empty() {
        line.push_str(&format!("; {}", checks.join(", ")));
    }
    if let Some(reason) = arrival["reason"].as_str() {
        line.push_str(&format!("; {reason}"));
    }
    line
}

pub(crate) fn status(
    outside: &crate::outside::Outside,
    thread: Option<&str>,
) -> Result<Output, Failure> {
    let Started { cx, mut store, cwd } = begin(outside)?;
    let thread_id = match which::resolve(&store, thread, &cwd)? {
        Meant::Thread(id) => id,
        Meant::Repo(repo) => return repo_status(&cx, &store, &repo),
        Meant::Nothing => {
            return Err(Failure::new(
                2,
                "no_thread",
                "kk status needs a thread or a repo: name a thread, or run it in a repo's folder",
            )
            .with_next("kk ls"));
        }
    };
    // A command starts the checks of the thread it was asked about
    // (`docs/reference/book/07-publishing.md#checks`). Status only looks,
    // so it folds nothing.
    let warnings = crate::arrive::start_checks(&cx, &mut store, &thread_id);
    super::warn(&warnings);
    let conn = store.reader();
    let (repo, view) = one_view(&cx, conn, &thread_id)?;
    let row = &view.row;

    // A note that kiki gave up on still waits for the agent to read it, so
    // it still counts (`05-cascade.md#notes`).
    let notes_waiting: i64 = count(
        conn,
        "SELECT COUNT(*) FROM notes WHERE thread_id = ?1 AND kind <> 'prompt'
           AND seen_at IS NULL",
        &row.thread_id,
    )?;
    let notes_given_up: i64 = count(
        conn,
        "SELECT COUNT(*) FROM notes WHERE thread_id = ?1 AND kind <> 'prompt'
           AND seen_at IS NULL AND gave_up_at IS NOT NULL",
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

    // Why a waiting update has not run: a parent that holds it back, as
    // catch-up found, or else the last reason the update gave.
    let waits_why = match &view.update {
        Some((state, _)) if state == "waiting" => {
            match crate::store::meta(conn, &crate::catchup::behind::held_key(&row.thread_id))? {
                Some(why) => Some(why),
                None => crate::store::meta(conn, &crate::update::due::waits_key(&row.thread_id))?,
            }
        }
        _ => None,
    };
    let mut shape = view.shape();
    shape["base"] = json!({ "thread": view.parent_name, "commit": row.synced_base });
    shape["update"] = match &view.update {
        Some((state, to)) => {
            let update_shape: Option<String> = conn
                .query_row(
                    "SELECT shape FROM base_updates WHERE thread_id = ?1 AND state = ?2
                     ORDER BY created_at DESC LIMIT 1",
                    [&row.thread_id, state],
                    |found| found.get(0),
                )
                .ok();
            json!({ "to": to, "shape": update_shape, "state": state, "reason": waits_why })
        }
        None => Value::Null,
    };
    shape["notes_waiting"] = json!(notes_waiting);
    shape["messages_waiting"] = json!(messages_waiting);
    shape["last_message"] = json!(last_message);
    let arrival = crate::thread::close::proposal(&cx, &store, &row.thread_id)?;
    shape["arrival"] = arrival.clone();
    let bookmark = view.chain.as_ref().map(|chain| &chain.bookmark);
    shape["bookmark_state"] = match bookmark {
        Some(Bookmark::Ours { at }) => json!({ "state": "kiki", "at": [at] }),
        Some(Bookmark::Moved { at }) => json!({ "state": "moved", "at": at }),
        Some(Bookmark::Gone) => json!({ "state": "gone", "at": [] }),
        Some(Bookmark::None) | None => Value::Null,
    };
    let tip_above = view.chain.as_ref().is_some_and(|chain| chain.tip_above);
    shape["tip_above"] = json!(tip_above);
    shape["problems"] = json!(problems(&cx, &store, &repo, &row.thread_id)?);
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
        view::agent_glyph(view.agent.display),
        view.agent.display
    )];
    let update = match &view.update {
        Some((state, to)) => match &waits_why {
            Some(why) => format!(" → {} {state}: {why}", short(to)),
            None => format!(" → {} {state}", short(to)),
        },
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
        bookmark_words(row.bookmark.as_deref(), bookmark)
    );
    if view.unfinished_files > 0 {
        work.push_str(&format!(
            ", {} unfinished",
            plural(view.unfinished_files, "file", "files")
        ));
    }
    lines.push(work);
    if tip_above {
        lines.push(format!(
            "  note      the finished tip {} is above @, as after jj edit of an older revision; \
             kiki keeps it until it is abandoned",
            short(&view.finished_tip)
        ));
    }
    if let Some(chain) = &view.chain
        && let Some(why) = &chain.diverged
    {
        lines.push(format!("  diverged  {why}; see kk repair {}", row.slug));
    }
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
        let given_up = match notes_given_up {
            0 => String::new(),
            n => format!(" ({n} not delivered after every try; see kk switch or kk restart)"),
        };
        lines.push(format!(
            "  waiting   {} and {}{given_up}",
            plural(messages_waiting as usize, "message", "messages"),
            plural(notes_waiting as usize, "note", "notes")
        ));
    }
    lines.push(gates_line(&arrival));
    for event in &events {
        lines.push(format!(
            "  event     {} at {}",
            event["kind"].as_str().unwrap_or_default(),
            event["time"].as_str().unwrap_or_default()
        ));
    }
    Ok(Output {
        json: shape,
        text: lines.join("\n"),
    })
}

/// The bookmark, in words: its name, and what someone else did to it.
/// Kiki leaves such a bookmark alone, so it only says so
/// (`docs/reference/book/03-threads.md#the-bookmark`).
fn bookmark_words(name: Option<&str>, bookmark: Option<&Bookmark>) -> String {
    let Some(name) = name else {
        return "none".to_string();
    };
    match bookmark {
        Some(Bookmark::Moved { at }) => format!(
            "{name} (moved by someone else, to {}; kiki leaves it there)",
            at.iter()
                .map(|c| short(c))
                .collect::<Vec<_>>()
                .join(" and ")
        ),
        Some(Bookmark::Gone) => {
            format!("{name} (deleted or renamed by someone else; kiki leaves it)")
        }
        _ => name.to_string(),
    }
}

/// What `kk repair` would list for this thread
/// (`docs/reference/book/09-commands.md#kk-status`), in the shape that
/// `kk repair --json` prints.
fn problems(
    cx: &Context<'_>,
    store: &Store,
    repo: &Repo,
    thread_id: &str,
) -> Result<Vec<Value>, Failure> {
    Ok(
        crate::thread::repair::problems(cx, store, std::slice::from_ref(repo), Some(thread_id))?
            .iter()
            .map(crate::thread::repair::Problem::shape)
            .collect(),
    )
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
fn repo_status(cx: &Context<'_>, store: &Store, repo: &Repo) -> Result<Output, Failure> {
    let conn = store.reader();
    let settings = Config::load()?.settings(Some(&repo.root_path));
    let views = views(cx, conn, &settings, repo, false)?;
    let (repo_json, lines) = repo_listing(cx, conn, &settings, repo, &views, None)?;
    let attention = attention(cx, store, repo, &views)?;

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
            item["thread"].as_str().unwrap_or("kiki"),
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

/// What waits for a person in one repo, as `kk status` lists it and the
/// TUI's attention list shows it: each cause of an attention event that is
/// still there (`docs/reference/book/12-observability.md#attention-events`).
///
/// Most come from `kk repair`'s list, so the two never disagree. A blocked
/// agent and a usage limit are not repair problems, so they are added here.
/// An item that belongs to no thread, such as a bad Rex server, has a null
/// `thread`.
pub(crate) fn attention(
    cx: &Context<'_>,
    store: &Store,
    repo: &Repo,
    views: &[View],
) -> Result<Vec<Value>, Failure> {
    let mut attention = Vec::new();
    for view in views {
        let why = if view.row.lifecycle == "failed" {
            Some("failed")
        } else if view.agent.display == "blocked" && view.agent.limited {
            Some("usage_limit")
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
    for problem in crate::thread::repair::problems(cx, store, std::slice::from_ref(repo), None)? {
        // A failed create and a diverged chain are listed above already.
        if matches!(problem.kind, "creation_failed" | "diverged") {
            continue;
        }
        attention.push(json!({
            "thread": problem.thread_name,
            "thread_id": problem.thread_id,
            "kind": problem.kind,
            "detail": problem.what,
        }));
    }
    if let Some(low) = crate::cleanup::trash::disk_low_now(store.reader())? {
        attention.push(json!({
            "thread": null,
            "thread_id": null,
            "kind": "trash_disk_low",
            "detail": low,
        }));
    }
    Ok(attention)
}

/// One thread's view and its repo.
pub(crate) fn one_view(
    cx: &Context<'_>,
    conn: &Connection,
    thread_id: &str,
) -> Result<(Repo, View), Failure> {
    let row = view::row(conn, thread_id)?
        .ok_or_else(|| Failure::new(2, "no_thread", format!("there is no thread {thread_id}")))?;
    let repo = catchup::repos_with(conn)?
        .into_iter()
        .find(|repo| repo.repo_id == row.repo_id)
        .ok_or_else(|| Failure::new(2, "no_repo", "the thread's repo is not registered"))?;
    let settings = Config::load()?.settings(Some(&repo.root_path));
    let chain = view::chains(cx, conn, &repo.root_path, &repo.repo_id).remove(&row.thread_id);
    let view = view::view(cx, conn, &settings, chain, row)?;
    Ok((repo, view))
}

/// `kk log`: a thread's revisions, then trunk. With no current thread,
/// one line for trunk and one for each thread's finished tip.
pub(crate) fn log(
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
pub(crate) fn short(commit: &str) -> &str {
    &commit[..commit.len().min(8)]
}

pub(crate) fn plural(count: usize, one: &str, many: &str) -> String {
    if count == 1 {
        format!("1 {one}")
    } else {
        format!("{count} {many}")
    }
}

/// A span of time in rough words: `40 s`, `2 min`, `3 h`, `5 days`, or
/// `5 weeks`.
pub(crate) fn span(ms: i64) -> String {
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
