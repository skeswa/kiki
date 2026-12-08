//! The attention list: everything that waits for a person, newest first.
//! `kk status` prints it, and the TUI draws it under the thread tree
//! (`docs/reference/book/10-interface/spec.md#attention-list`).
//!
//! Each item is the cause of an attention event that is still there
//! (`docs/reference/book/12-observability.md#attention-events`). The list
//! is worked out again on every read, from the same rows that show the
//! cause, so it always equals what is true now. There is no "mark as
//! read". The event only gives the item its age.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::catchup::Repo;
use crate::failure::Failure;
use crate::operations::Context;
use crate::outside::clock::utc_text;
use crate::store::Store;
use crate::thread::view::View;

/// One thing that waits for a person.
#[derive(Debug, Clone)]
pub(crate) struct Item {
    /// The attention event's name, such as `conflicted`, or a repair
    /// problem's kind, such as `folder_missing`.
    pub kind: &'static str,
    /// The thread's name and id. `None` for something that belongs to no
    /// thread, such as a bad Rex server or a low disk.
    pub thread: Option<String>,
    pub thread_id: Option<String>,
    /// Kiki's longer words for it, such as what `kk repair` says.
    pub detail: Option<String>,
    /// For `agent_blocked`: `permission_prompt`, `gave_up` when the turn
    /// ended with an error, or `hooks_not_trusted` when a Codex run never
    /// reported in.
    pub why: Option<&'static str>,
    /// A few words that make a line specific: the first conflicted file,
    /// `3 stopped` after a Rex restart, or `14 GB free` on a low disk.
    pub about: Option<String>,
    /// When the cause began, in milliseconds, from its newest event.
    /// `None` when no event records it.
    pub since: Option<i64>,
    /// For a problem the watcher's deep repair checks saved: when the
    /// newest check that still found it ran.
    pub checked_at: Option<i64>,
}

impl Item {
    fn new(kind: &'static str, view: Option<&View>) -> Item {
        Item {
            kind,
            thread: view.map(|view| view.name().to_string()),
            thread_id: view.map(|view| view.row.thread_id.clone()),
            detail: None,
            why: None,
            about: None,
            since: None,
            checked_at: None,
        }
    }

    pub fn json(&self) -> Value {
        json!({
            "thread": self.thread,
            "thread_id": self.thread_id,
            "kind": self.kind,
            "detail": self.detail,
            "why": self.why,
            "about": self.about,
            "since": self.since.map(utc_text),
            "checked_at": self.checked_at.map(utc_text),
        })
    }
}

/// What waits for a person in one repo, newest first.
///
/// `views` are the repo's open threads. Most problems come from
/// `kk repair`'s list, so the two never disagree. The problems that only
/// jj or Rex can show come from the watcher's saved checks instead. The rest are states
/// that repair does not fix: a blocked or crashed agent, a conflict, a
/// failed check, and work that waits for approval.
pub(crate) fn attention(
    cx: &Context<'_>,
    store: &Store,
    repo: &Repo,
    views: &[View],
) -> Result<Vec<Item>, Failure> {
    let conn = store.reader();
    let mut items = Vec::new();
    for view in views {
        thread_items(conn, view, &mut items)?;
    }
    for problem in crate::thread::repair::problems(cx, store, std::slice::from_ref(repo), None)? {
        // A failed create and a diverged chain are listed above already.
        if matches!(problem.kind, "creation_failed" | "diverged") {
            continue;
        }
        let mut item = Item {
            kind: problem.kind,
            thread: problem.thread_name.clone(),
            thread_id: problem.thread_id.clone(),
            detail: Some(problem.what.clone()),
            why: None,
            about: None,
            since: None,
            checked_at: None,
        };
        item.since = newest(conn, problem.kind, problem.thread_id.as_deref())?.map(|(at, _)| at);
        if problem.kind == "rex_restarted" {
            let stopped = crate::thread::repair::stopped_by_rex_restart(conn)?;
            item.about = Some(format!("{stopped} stopped"));
        }
        items.push(item);
    }
    // What the watcher's deep repair checks found and saved, with the
    // time of the check. Reading them asks neither jj nor Rex (D-0037).
    for finding in crate::thread::repair::findings::saved(conn, &repo.repo_id)? {
        let view = views
            .iter()
            .find(|view| view.row.thread_id == finding.thread_id);
        items.push(Item {
            detail: Some(finding.what),
            since: Some(finding.found_at),
            checked_at: Some(finding.checked_at),
            thread_id: Some(finding.thread_id),
            ..Item::new(finding.kind, view)
        });
    }
    if let Some(low) = crate::cleanup::trash::disk_low_now(conn)? {
        let mut item = Item::new("trash_disk_low", None);
        item.detail = Some(low);
        if let Some((at, detail)) = newest(conn, "trash_disk_low", None)? {
            item.since = Some(at);
            item.about = detail["free"]
                .as_u64()
                .map(|free| format!("{} free", crate::cleanup::trash::human(free)));
        }
        items.push(item);
    }
    // Newest first. An item with no known start goes last, in the order
    // it was found, so the list does not jump around.
    items.sort_by_key(|item| std::cmp::Reverse(item.since.unwrap_or(i64::MIN)));
    Ok(items)
}

/// The items of one open thread.
fn thread_items(conn: &Connection, view: &View, items: &mut Vec<Item>) -> Result<(), Failure> {
    let id = view.row.thread_id.as_str();
    let since = |kind: &str| -> Result<Option<i64>, Failure> {
        Ok(newest(conn, kind, Some(id))?.map(|(at, _)| at))
    };
    let item = |kind: &'static str, at: Option<i64>| Item {
        since: at,
        ..Item::new(kind, Some(view))
    };

    if view.row.lifecycle == "failed" {
        let at = since("creation_failed")?.or(Some(view.row.touched_at));
        items.push(item("failed", at));
        return Ok(());
    }
    let agent = &view.agent;
    if agent.display == "blocked" {
        if !agent.live {
            items.push(item("agent_crashed", since("agent_crashed")?));
        } else if let Some(advice) = &agent.hooks_silent {
            // No event marks it: the run's claim is when it began.
            items.push(Item {
                why: Some("hooks_not_trusted"),
                detail: Some(format!(
                    "the agent did not report in within {} seconds, so Codex may no longer trust kiki's hooks; run {advice}",
                    crate::thread::trust::REPORT_LIMIT_MS / 1000
                )),
                ..item("agent_blocked", None)
            });
        } else if agent.limited {
            items.push(item("usage_limit", since("usage_limit")?));
        } else {
            items.push(Item {
                why: Some(if agent.gave_up {
                    "gave_up"
                } else {
                    "permission_prompt"
                }),
                ..item("agent_blocked", since("agent_blocked")?)
            });
        }
    }
    // A wake that failed says the same as an agent that gave up, so a
    // thread gets one "could not continue" line, not two.
    if !(agent.display == "blocked" && agent.gave_up)
        && let Some(at) = delivery_failed_since(conn, view)?
    {
        items.push(item("delivery_failed", Some(at)));
    }
    if view.has("conflicted") {
        let found = newest(conn, "conflicted", Some(id))?;
        let file = found.as_ref().and_then(|(_, detail)| {
            detail["conflicts"]
                .as_array()
                .and_then(|files| files.first())
                .and_then(Value::as_str)
                .map(str::to_string)
        });
        items.push(Item {
            about: file,
            ..item("conflicted", found.map(|(at, _)| at))
        });
    }
    if view.has("diverged") {
        items.push(Item {
            detail: view.row.diverged.clone(),
            ..item("diverged", since("diverged")?)
        });
    }
    // The agent undid part of a base update on purpose
    // (`docs/reference/book/03-threads.md#finishing-work`). Only an open
    // thread is in `views`, so the line leaves when the work lands and
    // the thread closes.
    if let Some((at, detail)) = newest(conn, "base_change_undone", Some(id))? {
        let files: Vec<&str> = detail["files"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        items.push(Item {
            detail: Some(format!(
                "base change undone on purpose in {}",
                files.join(", ")
            )),
            about: files.first().map(|file| file.to_string()),
            ..item("base_change_undone", Some(at))
        });
    }
    if let Some(arrival) = crate::arrive::open_of(conn, id)? {
        match arrival.state.as_str() {
            "waiting_approval" => items.push(item("approval_wanted", since("approval_wanted")?)),
            // After its last failed check, kiki stops proposing the work,
            // and it waits for a person. A new `kk close` resets the count.
            "wanted" => {
                if let Some((at, detail)) = newest(conn, "gate_failed", Some(id))?
                    && detail["arrival_id"] == arrival.arrival_id.as_str()
                    && detail["attempts"].as_i64() == Some(arrival.check_tries)
                {
                    items.push(Item {
                        detail: detail["command"].as_str().map(str::to_string),
                        ..item("gate_failed", Some(at))
                    });
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// When every try to give a note or wake the agent was used, if that still
/// stands. It stops standing when the agent works again, when someone
/// tries again with a new wake (`kk prompt` makes one), or when the agent
/// is started again.
fn delivery_failed_since(conn: &Connection, view: &View) -> Result<Option<i64>, Failure> {
    if !matches!(view.row.lifecycle.as_str(), "active" | "proposed")
        || view.agent.display == "working"
    {
        return Ok(None);
    }
    let id = view.row.thread_id.as_str();
    let Some((at, _)) = newest(conn, "delivery_failed", Some(id))? else {
        return Ok(None);
    };
    let tried_again: bool = conn
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM wakes WHERE thread_id = ?1 AND created_at > ?2)
                 OR EXISTS (SELECT 1 FROM sessions WHERE thread_id = ?1 AND created_at > ?2)",
            params![id, at],
            |row| row.get(0),
        )
        .map_err(db("look for a new wake"))?;
    Ok((!tried_again).then_some(at))
}

/// The time and details of the newest event of `kind`, for one thread or,
/// with `None`, for none.
fn newest(
    conn: &Connection,
    kind: &str,
    thread_id: Option<&str>,
) -> Result<Option<(i64, Value)>, Failure> {
    conn.query_row(
        "SELECT at, detail FROM events WHERE kind = ?1 AND thread_id IS ?2
         ORDER BY seq DESC LIMIT 1",
        params![kind, thread_id],
        |row| {
            let detail: String = row.get(1)?;
            Ok((
                row.get(0)?,
                serde_json::from_str(&detail).unwrap_or(Value::Null),
            ))
        },
    )
    .optional()
    .map_err(db("read the newest event"))
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
