//! Automatic cleanup: kiki puts a thread away by itself, with no command,
//! once nothing in it is left to do. See the table "What is cleaned up by
//! itself" in `docs/reference/book/03-threads.md#cleanup-and-trash`.
//!
//! Two kinds of thread qualify:
//!
//! - **A landed thread.** Its work is on trunk. Kiki waits until its agent
//!   is idle, no file is unsaved, and no open thread still sits on its
//!   revisions. Then it waits `[cleanup] after_landing` (one hour by
//!   default). The hour starts at the landing or at the agent's last hook,
//!   whichever came later, so a new turn starts the hour again.
//! - **A helper with no changes** whose parent landed or closed. A helper
//!   is a thread that an agent made. When its parent landed, the landing
//!   gave it no parent, so its maker (`created_by`) tells instead.
//!
//! Nothing else is cleaned up by itself. An unlanded thread that nobody
//! touched for `[cleanup] stale_after` is only listed as `stale`
//! ([`crate::thread::view`]), and a thread the owner made with nothing to
//! land stays until the owner closes it.
//!
//! Only the watcher runs this, once per catch-up, as it does all due work
//! (`13-architecture/op-log-watcher.md#what-catch-up-does`). The cleanup itself is
//! the same journaled operation that `kk close` runs ([`super::Cleanup`]),
//! so a crash is finished or undone by the next catch-up. Before it starts,
//! kiki refuses while jj left a file unsaved, and names the file and the
//! fixes (`02-invariants.md#unsaved-files`). `kk status` shows why a
//! cleanup waits.
//!
//! **A false landing turns it off.** The book's fallback for a landing
//! test that reports a false landing is that automatic cleanup stays off
//! (`15-build-sequencing.md#what-each-result-changes`). Kiki cannot tell by
//! itself that a merge test was wrong, but it can see one sign of it: the
//! trunk commit a landing named is no longer on trunk. Just before it
//! cleans up a landed thread, kiki checks that. If the commit is gone, it
//! cleans nothing, raises a loud `false_landing` event, and from then on
//! never cleans up a landing that it detected by itself. A landing that the
//! owner declared with `kk landed` is still cleaned up. The book names no
//! way to turn automatic cleanup back on, so it stays off for good.

use std::collections::HashSet;
use std::path::PathBuf;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use crate::failure::Failure;
use crate::operations::locks::{CATCH_UP_WAIT, Held, Taken};
use crate::operations::{self, Context, Outcome};
use crate::store::{Event, Store, record_event};
use crate::thread::unsaved;

use super::{Plan, trash};

/// The `meta` key that records the first false landing. Once it is set,
/// detected landings are never cleaned up by themselves.
pub const FALSE_LANDING: &str = "cleanup.false_landing";

/// The `meta` key where a thread's automatic cleanup says why it waits,
/// for `kk status`.
pub fn waits_key(thread_id: &str) -> String {
    format!("cleanup_waits.{thread_id}")
}

/// Why a thread may be cleaned up by itself.
#[derive(Debug, Clone)]
enum Why {
    /// Its work landed: the newest finished revision `tip`, which sat on
    /// `base`, is in the trunk commit `commit`. `by` says how kiki knew,
    /// and `at` is when.
    Landed {
        tip: String,
        base: String,
        commit: String,
        by: String,
        at: i64,
    },
    /// A helper with no changes. `on_landing` says that it qualifies only
    /// because its parent landed, not because it closed.
    NoChanges { on_landing: bool },
}

/// A thread that may be due.
#[derive(Debug, Clone)]
struct Candidate {
    thread_id: String,
    repo_id: String,
    slug: String,
    root: PathBuf,
    workspace: PathBuf,
    synced_base: String,
    why: Why,
}

/// The watcher's cleanup step: cleans up each thread that is due, helpers
/// first, since a helper on a landed thread's revisions holds that thread
/// back. Returns warnings; a problem with one thread never stops the rest.
pub fn run_all(cx: &Context<'_>, store: &mut Store) -> Result<Vec<String>, Failure> {
    let mut warnings = Vec::new();
    let mut waiting: HashSet<String> = HashSet::new();
    let mut candidates = helpers(store.reader())?;
    candidates.extend(landed(store.reader())?);
    for candidate in candidates {
        match consider(cx, store, &candidate) {
            Ok(Some(why)) => {
                waiting.insert(candidate.thread_id.clone());
                if let Err(failure) = record_waits(cx, store, &candidate, &why) {
                    warnings.push(failure.message);
                }
            }
            Ok(None) => {}
            Err(failure) => warnings.push(format!(
                "could not clean up {}: {}",
                candidate.slug, failure.message
            )),
        }
    }
    forget_old_waits(store, &waiting)?;
    Ok(warnings)
}

/// Helpers with no changes whose parent closed or landed, as their rows
/// say. jj is asked again under the locks before anything moves.
fn helpers(conn: &Connection) -> Result<Vec<Candidate>, Failure> {
    let mut statement = conn
        .prepare(
            "SELECT t.thread_id, t.repo_id, t.slug, r.root_path, t.workspace_path,
               t.synced_base,
               -- 1 when it qualifies only because a thread above it landed.
               CASE WHEN p.lifecycle = 'closed' OR c.lifecycle = 'closed' THEN 0 ELSE 1 END
             FROM threads t JOIN repos r ON r.repo_id = t.repo_id
             LEFT JOIN threads p ON p.thread_id = t.parent_id
             LEFT JOIN threads c ON c.thread_id = t.created_by
             WHERE r.unregistered_at IS NULL AND t.lifecycle = 'active'
               AND t.created_by IS NOT NULL AND t.tip_commit IS NULL
               AND t.unfinished = 0 AND t.unsaved = '[]' AND t.diverged IS NULL
               AND ((t.parent_id IS NOT NULL
                     AND (p.lifecycle = 'closed' OR p.arrived_how = 'landed'))
                 OR (t.parent_id IS NULL AND t.detached_from IS NULL
                     AND (c.lifecycle = 'closed' OR c.arrived_how = 'landed')))
             ORDER BY t.created_at, t.thread_id",
        )
        .map_err(db("list the helpers to clean up"))?;
    let rows = statement
        .query_map([], |row| {
            Ok(Candidate {
                thread_id: row.get(0)?,
                repo_id: row.get(1)?,
                slug: row.get(2)?,
                root: PathBuf::from(row.get::<_, String>(3)?),
                workspace: PathBuf::from(row.get::<_, String>(4)?),
                synced_base: row.get(5)?,
                why: Why::NoChanges {
                    on_landing: row.get::<_, i64>(6)? == 1,
                },
            })
        })
        .map_err(db("list the helpers to clean up"))?
        .collect::<Result<_, _>>()
        .map_err(db("list the helpers to clean up"))?;
    Ok(rows)
}

/// Landed threads, each with its newest landing.
fn landed(conn: &Connection) -> Result<Vec<Candidate>, Failure> {
    let mut statement = conn
        .prepare(
            "SELECT t.thread_id, t.repo_id, t.slug, r.root_path, t.workspace_path,
               t.synced_base, a.tip, a.base, a.landed_commit, a.landed_by,
               COALESCE(a.ended_at, a.created_at)
             FROM threads t JOIN repos r ON r.repo_id = t.repo_id
             JOIN arrivals a ON a.arrival_id = (
               SELECT arrival_id FROM arrivals WHERE thread_id = t.thread_id
                 AND state = 'arrived' AND landed_commit IS NOT NULL
               ORDER BY ended_at DESC, created_at DESC LIMIT 1)
             WHERE r.unregistered_at IS NULL AND t.lifecycle = 'arrived'
               AND t.arrived_how = 'landed'
             ORDER BY t.created_at, t.thread_id",
        )
        .map_err(db("list the landed threads"))?;
    let rows = statement
        .query_map([], |row| {
            Ok(Candidate {
                thread_id: row.get(0)?,
                repo_id: row.get(1)?,
                slug: row.get(2)?,
                root: PathBuf::from(row.get::<_, String>(3)?),
                workspace: PathBuf::from(row.get::<_, String>(4)?),
                synced_base: row.get(5)?,
                why: Why::Landed {
                    tip: row.get(6)?,
                    base: row.get(7)?,
                    commit: row.get(8)?,
                    by: row.get(9)?,
                    at: row.get(10)?,
                },
            })
        })
        .map_err(db("list the landed threads"))?
        .collect::<Result<_, _>>()
        .map_err(db("list the landed threads"))?;
    Ok(rows)
}

/// Cleans up one thread if it is due. Returns why it waits, when the
/// owner may need to know, or `None` when it ran or simply is not due yet.
fn consider(
    cx: &Context<'_>,
    store: &mut Store,
    candidate: &Candidate,
) -> Result<Option<String>, Failure> {
    let settings = crate::config::Config::read()
        .map(|config| config.settings(Some(&candidate.root)))
        .map_err(|failure| failure.with_next("kk config show"))?;
    let switched_off = crate::store::meta(store.reader(), FALSE_LANDING)?.is_some();
    match &candidate.why {
        Why::Landed { by, at, .. } => {
            let last_hook: Option<i64> = store
                .reader()
                .query_row(
                    "SELECT MAX(last_hook_at) FROM sessions WHERE thread_id = ?1",
                    [&candidate.thread_id],
                    |row| row.get(0),
                )
                .map_err(db("read the agent's last hook"))?;
            let after = settings.cleanup.after_landing.as_millis() as i64;
            let since = (*at).max(last_hook.unwrap_or(0));
            if cx.now() < since + after {
                return Ok(None);
            }
            if switched_off && by != "owner" {
                return Ok(Some(
                    "automatic cleanup of detected landings is off, because a landing kiki \
                     detected turned out false; close it yourself with kk close"
                        .to_string(),
                ));
            }
        }
        Why::NoChanges { on_landing } => {
            if switched_off && *on_landing {
                return Ok(Some(
                    "automatic cleanup after a detected landing is off, because a landing kiki \
                     detected turned out false; close it yourself with kk close"
                        .to_string(),
                ));
            }
        }
    }
    // Ending its terminals would cut off a turn: wait until it ends.
    if crate::thread::view::in_a_turn(store.reader(), &candidate.thread_id)? {
        return Ok(None);
    }
    if let Why::Landed { tip, base, .. } = &candidate.why
        && let Some(child) = child_left(cx, store.reader(), candidate, base, tip)?
    {
        return Ok(Some(format!("{child} still sits on its revisions")));
    }
    if candidate.workspace.symlink_metadata().is_err() {
        return Ok(Some(format!(
            "its folder {} is missing; see kk repair {}",
            candidate.workspace.display(),
            candidate.slug
        )));
    }
    if let Err(failure) = trash::check_same_disk(&candidate.workspace, &settings.paths.trash_dir) {
        return Ok(Some(failure.message));
    }

    let depth = operations::depth(store, &candidate.thread_id)?;
    let mut held = Held::new(&cx.locks);
    if held
        .thread(&candidate.thread_id, depth, CATCH_UP_WAIT)
        .is_err()
    {
        return Ok(None);
    }
    if !still_due(store.reader(), candidate)? {
        return Ok(None);
    }
    match held.repo(&candidate.repo_id, CATCH_UP_WAIT) {
        Ok(()) => {}
        Err(Taken::Busy) => return Ok(None),
        Err(Taken::Failed(failure)) => return Err(failure),
    }
    let looked = look_under_locks(cx, store, candidate, &held);
    held.release_repo();
    let head = match looked? {
        Looked::Head(head) => head,
        Looked::Waits(why) => return Ok(Some(why)),
        Looked::NotDue => return Ok(None),
    };

    let plan = match &candidate.why {
        Why::Landed { tip, .. } => Plan {
            // `kk reopen` starts a thread that closed as `arrived` at the
            // current trunk, which is right for work that landed.
            how: "arrived".to_string(),
            covered_head: Some(head),
            tip: Some(tip.clone()),
            delete_bookmark: true,
            from: "arrived".to_string(),
            ..Plan::default()
        },
        Why::NoChanges { .. } => Plan {
            how: "no_changes".to_string(),
            covered_head: Some(head),
            delete_bookmark: true,
            from: "active".to_string(),
            ..Plan::default()
        },
    };
    let now = cx.now();
    let trash_dir = settings.paths.trash_dir.clone();
    let days = settings.cleanup.trash_days;
    let key = waits_key(&candidate.thread_id);
    let began = store.write(|tx| {
        tx.execute("DELETE FROM meta WHERE key = ?1", [&key])
            .map_err(db("clear why the cleanup waited"))?;
        super::begin(
            tx,
            &candidate.thread_id,
            "kiki",
            &plan,
            &trash_dir,
            days,
            now,
        )
    })?;
    let Some(operation_id) = began else {
        return Ok(None);
    };
    match super::drive(cx, store, &operation_id, &mut held)? {
        Outcome::Done | Outcome::Undone | Outcome::Waiting | Outcome::Busy => Ok(None),
        Outcome::Stuck => Err(Failure::failed(
            "operation_stuck",
            format!("its cleanup is stuck; see kk repair {}", candidate.slug),
        )),
        Outcome::Failed(failure) => Err(failure),
    }
}

/// What kiki found under the thread and repo locks.
enum Looked {
    /// All is ready. The cleanup covers this `@`; anything else that
    /// shows up before the rename is a late edit.
    Head(String),
    /// The owner must act first.
    Waits(String),
    /// Not due after all, as when new work appeared. Catch-up sees it.
    NotDue,
}

/// The last checks, which read jj, under the thread lock and the repo
/// lock: the landing is still on trunk, nothing new sits above the work,
/// and jj saved every file.
///
/// `@` is read before the snapshot that looks for unsaved files. So an
/// edit that only that snapshot saves makes `@` differ from the covered
/// head, and the cleanup stops with a late edit, as the book asks.
fn look_under_locks(
    cx: &Context<'_>,
    store: &mut Store,
    candidate: &Candidate,
    held: &Held,
) -> Result<Looked, Failure> {
    let from = match &candidate.why {
        Why::Landed {
            tip, commit, by, ..
        } => {
            match on_trunk(cx, store.reader(), candidate, commit)? {
                Some(true) => {}
                Some(false) if by == "owner" => {
                    return Ok(Looked::Waits(format!(
                        "the trunk commit {} that you said holds its work is no longer on trunk",
                        crate::chain::short(commit)
                    )));
                }
                Some(false) => {
                    false_landing(cx, store, candidate, commit)?;
                    return Ok(Looked::Waits(format!(
                        "its landing in {} is no longer on trunk, so automatic cleanup of \
                         detected landings is now off",
                        crate::chain::short(commit)
                    )));
                }
                None => return Ok(Looked::NotDue),
            }
            tip.clone()
        }
        Why::NoChanges { .. } => candidate.synced_base.clone(),
    };
    let head = super::head_of(cx, &candidate.workspace, &held.fds())?;
    let above = crate::update::commits(
        cx,
        &candidate.workspace,
        &format!("({from}..{head}) ~ empty()"),
    )?;
    if !above.is_empty() {
        return Ok(Looked::NotDue);
    }
    if let Err(failure) = unsaved::guard(
        cx,
        store,
        &candidate.thread_id,
        unsaved::Action::Cleanup,
        &held.fds(),
    ) {
        if failure.reason != unsaved::REASON {
            return Err(failure);
        }
        let fixes = failure
            .next
            .iter()
            .map(|next| format!(" Or run: {next}"))
            .collect::<String>();
        return Ok(Looked::Waits(format!("{}{fixes}", failure.message)));
    }
    Ok(Looked::Head(head))
}

/// Whether trunk, as catch-up last saw it, holds `commit`. `None` when
/// kiki has no trunk for the repo, so it cannot tell.
fn on_trunk(
    cx: &Context<'_>,
    conn: &Connection,
    candidate: &Candidate,
    commit: &str,
) -> Result<Option<bool>, Failure> {
    let Some(trunk) = crate::catchup::seen_with(conn, &candidate.repo_id)?.trunk else {
        return Ok(None);
    };
    let found = crate::update::commits(
        cx,
        &candidate.root,
        &format!("present({commit}) & ::{trunk}"),
    )?;
    Ok(Some(!found.is_empty()))
}

/// Saves the first false landing, which turns automatic cleanup of
/// detected landings off, and raises a loud event. The thread itself is
/// left as it is, for the owner to look at.
fn false_landing(
    cx: &Context<'_>,
    store: &mut Store,
    candidate: &Candidate,
    commit: &str,
) -> Result<(), Failure> {
    let now = cx.now();
    store.write(|tx| {
        if crate::store::meta(tx, FALSE_LANDING)?.is_some() {
            return Ok(());
        }
        crate::store::set_meta(
            tx,
            FALSE_LANDING,
            &json!({ "thread_id": candidate.thread_id, "commit": commit, "at": now }).to_string(),
        )?;
        record_event(
            tx,
            &Event {
                at: now,
                repo_id: Some(&candidate.repo_id),
                thread_id: Some(&candidate.thread_id),
                actor: "kiki",
                kind: "false_landing",
                level: "loud",
                detail: json!({
                    "commit": commit,
                    "what": "the trunk commit that a landing named is no longer on trunk; \
                             automatic cleanup of detected landings is off",
                }),
            },
        )?;
        Ok(())
    })
}

/// The name of an open thread that has not moved off the landed work
/// yet: a child of the thread, or any thread whose base is one of the
/// landed revisions (`base..tip`). A landing gives the children a new
/// parent at once, but each moves onto trunk only at its own safe moment.
fn child_left(
    cx: &Context<'_>,
    conn: &Connection,
    candidate: &Candidate,
    base: &str,
    tip: &str,
) -> Result<Option<String>, Failure> {
    let mut statement = conn
        .prepare(
            "SELECT slug, synced_base, parent_id = ?2 FROM threads
             WHERE repo_id = ?1 AND thread_id <> ?2
               AND lifecycle NOT IN ('closed','failed')
             ORDER BY created_at, thread_id",
        )
        .map_err(db("list the threads on the landed work"))?;
    let rows: Vec<(String, String, Option<bool>)> = statement
        .query_map(params![candidate.repo_id, candidate.thread_id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .map_err(db("list the threads on the landed work"))?
        .collect::<Result<_, _>>()
        .map_err(db("list the threads on the landed work"))?;
    if let Some((slug, _, _)) = rows.iter().find(|(_, _, child)| *child == Some(true)) {
        return Ok(Some(slug.clone()));
    }
    let bases: Vec<&str> = rows
        .iter()
        .map(|(_, base, _)| base.as_str())
        .filter(|base| base.chars().all(|c| c.is_ascii_hexdigit()) && !base.is_empty())
        .collect();
    if bases.is_empty() {
        return Ok(None);
    }
    let named = bases
        .iter()
        .map(|base| format!("present({base})"))
        .collect::<Vec<_>>()
        .join(" | ");
    let on = crate::update::commits(cx, &candidate.root, &format!("({base}..{tip}) & ({named})"))?;
    Ok(rows
        .iter()
        .find(|(_, base, _)| on.contains(base))
        .map(|(slug, _, _)| slug.clone()))
}

/// Whether the row, read again under the thread lock, still qualifies.
fn still_due(conn: &Connection, candidate: &Candidate) -> Result<bool, Failure> {
    let row: Option<(String, Option<String>, String)> = conn
        .query_row(
            "SELECT lifecycle, arrived_how, synced_base FROM threads WHERE thread_id = ?1",
            [&candidate.thread_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(db("read the thread again"))?;
    let Some((lifecycle, arrived_how, synced_base)) = row else {
        return Ok(false);
    };
    Ok(match candidate.why {
        Why::Landed { .. } => lifecycle == "arrived" && arrived_how.as_deref() == Some("landed"),
        Why::NoChanges { .. } => lifecycle == "active" && synced_base == candidate.synced_base,
    })
}

/// Saves why a thread's cleanup waits, for `kk status`. A new reason
/// also adds a silent `cleanup_waits` event, so the event list shows when
/// it began.
fn record_waits(
    cx: &Context<'_>,
    store: &mut Store,
    candidate: &Candidate,
    why: &str,
) -> Result<(), Failure> {
    let key = waits_key(&candidate.thread_id);
    if crate::store::meta(store.reader(), &key)?.as_deref() == Some(why) {
        return Ok(());
    }
    let now = cx.now();
    store.write(|tx| {
        crate::store::set_meta(tx, &key, why)?;
        record_event(
            tx,
            &Event {
                at: now,
                repo_id: Some(&candidate.repo_id),
                thread_id: Some(&candidate.thread_id),
                actor: "kiki",
                kind: "cleanup_waits",
                level: "silent",
                detail: json!({ "why": why }),
            },
        )?;
        Ok(())
    })
}

/// Drops the reasons of threads that no longer wait, as after they were
/// cleaned up or got new work.
fn forget_old_waits(store: &mut Store, waiting: &HashSet<String>) -> Result<(), Failure> {
    let keys: Vec<String> = {
        let mut statement = store
            .reader()
            .prepare("SELECT key FROM meta WHERE key LIKE 'cleanup\\_waits.%' ESCAPE '\\'")
            .map_err(db("list the waiting cleanups"))?;
        statement
            .query_map([], |row| row.get(0))
            .map_err(db("list the waiting cleanups"))?
            .collect::<Result<_, _>>()
            .map_err(db("list the waiting cleanups"))?
    };
    let old: Vec<String> = keys
        .into_iter()
        .filter(|key| {
            key.strip_prefix("cleanup_waits.")
                .is_some_and(|id| !waiting.contains(id))
        })
        .collect();
    if old.is_empty() {
        return Ok(());
    }
    store.write(|tx| {
        for key in &old {
            tx.execute("DELETE FROM meta WHERE key = ?1", [key])
                .map_err(db("forget why a cleanup waited"))?;
        }
        Ok(())
    })
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
