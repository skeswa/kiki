//! Bringing a thread up to date with its base now: `kk sync`. See
//! `docs/reference/book/09-commands.md#kk-sync` and
//! `docs/reference/book/05-cascade.md#kk-sync-inside-a-turn`.
//!
//! Catch-up, which every command runs first, writes the waiting base
//! update ([`crate::catchup::behind`]). `kk sync` checks that this is a
//! safe moment, then runs it through [`crate::update::due`], the same path
//! the hooks and the watcher use. An agent's own `kk sync` is safe only
//! when no other work of its turn may still change files: no background
//! task or subagent, and no other program below its harness. The two
//! modules meet only in the `base_updates` table, as issue #38 asks.
//!
//! Not built here: folding helpers whose gates passed (Stage 3).

use std::path::Path;

use rusqlite::OptionalExtension;

use super::done::{open_update, own_thread_only};
use super::{view, which};
use crate::catchup::{self, Repo};
use crate::chain;
use crate::failure::Failure;
use crate::operations::Context;
use crate::store::Store;
use crate::update::due::{self, Due};
use crate::update::moment::{self, Moment};

/// What `kk sync` found or did.
#[derive(Debug, Clone)]
pub struct Synced {
    pub thread_id: String,
    pub repo: Repo,
    /// The parent's name, or `None` on trunk.
    pub base_name: Option<String>,
    pub base: String,
    /// The update that ran, as [`crate::update::run`] answers, with its
    /// note. `None` when there was nothing to do.
    pub update: Option<serde_json::Value>,
}

/// One waiting base update.
#[derive(Debug, Clone)]
pub struct Waiting {
    pub update_id: String,
    pub shape: String,
    pub from: String,
    pub to: String,
}

/// Brings the thread meant by `thread` and `cwd` up to date, as `kk sync`
/// does. With nothing to do it says so.
pub fn sync(
    cx: &Context<'_>,
    store: &mut Store,
    cwd: &Path,
    thread: Option<&str>,
) -> Result<Synced, Failure> {
    let thread_id = which::one(store, thread, cwd, "kk sync")?;
    own_thread_only(&thread_id, "kk sync")?;
    let row = view::row(store.reader(), &thread_id)?
        .ok_or_else(|| Failure::new(2, "no_thread", format!("there is no thread {thread_id}")))?;
    if !matches!(row.lifecycle.as_str(), "active" | "proposed") {
        return Err(Failure::new(
            4,
            "not_open",
            format!(
                "{} is {}; only an open thread is updated",
                row.slug, row.lifecycle
            ),
        ));
    }
    let repo = super::close::repo_of(store, &row.repo_id)?;
    if let Some(why) = &row.diverged {
        return Err(Failure::new(
            4,
            "diverged",
            format!(
                "{} is diverged ({why}), so kiki does not update it",
                row.slug
            ),
        )
        .with_next(format!("kk repair {}", row.slug)));
    }
    match open_update(store, &thread_id)?.as_deref() {
        Some("recovery") => {
            return Err(Failure::new(
                4,
                "recovery",
                format!(
                    "{} is in recovery: kiki could not prove that an update kept every edit",
                    row.slug
                ),
            )
            .with_next(format!("kk repair {}", row.slug)));
        }
        // An update that a crash cut short is finished below. One that
        // another kk runs now holds the lock, and this one waits.
        Some(_) => {}
        None => {}
    }
    refuse_background(cx, store, &row)?;
    let base_name = parent_name(store, &row)?;
    let cut_short = crate::update::due::cut_short(store, &thread_id)?;
    let waiting = waiting(store, &thread_id)?;
    if waiting.is_none() && !cut_short {
        return Ok(Synced {
            thread_id,
            repo,
            base_name,
            base: row.synced_base,
            update: None,
        });
    }
    if waiting.is_some() {
        refuse_conflicted_parent(cx, store, &repo, &row)?;
    }
    match due::run(cx, store, &thread_id, Some(Moment::Sync))? {
        Due::Ran(update) => {
            // The output is the note. When the thread's own agent ran
            // `kk sync`, it has the note now (`05-cascade.md#notes`).
            let own_agent = std::env::var("KIKI_THREAD").is_ok_and(|id| id == thread_id);
            if own_agent
                && let Some(session) = live_session(store, &thread_id)?
                && let Some(note_id) = update["note"]["note_id"].as_str()
            {
                crate::note::given_by_command(store, note_id, &session, cx.now())?;
            }
            let base = view::row(store.reader(), &thread_id)?
                .map(|row| row.synced_base)
                .unwrap_or(row.synced_base);
            Ok(Synced {
                thread_id,
                repo,
                base_name,
                base,
                update: Some(update),
            })
        }
        Due::Waits(why) => Err(Failure::new(
            4,
            "update_waiting",
            format!("the update of {} waits: {why}", row.slug),
        )),
        Due::Nothing => Ok(Synced {
            thread_id,
            repo,
            base_name,
            base: row.synced_base,
            update: None,
        }),
    }
}

/// The thread's live session, if a harness runs.
fn live_session(store: &Store, thread_id: &str) -> Result<Option<String>, Failure> {
    store
        .reader()
        .query_row(
            "SELECT session_id FROM sessions
             WHERE thread_id = ?1 AND state IN ('claimed','running')
             ORDER BY attempt DESC LIMIT 1",
            [thread_id],
            |found| found.get(0),
        )
        .optional()
        .map_err(db("read the agent's session"))
}

/// The thread's waiting base update, if any.
pub fn waiting(store: &Store, thread_id: &str) -> Result<Option<Waiting>, Failure> {
    store
        .reader()
        .query_row(
            "SELECT update_id, shape, from_commit, to_commit FROM base_updates
             WHERE thread_id = ?1 AND state = 'waiting'",
            [thread_id],
            |row| {
                Ok(Waiting {
                    update_id: row.get(0)?,
                    shape: row.get(1)?,
                    from: row.get(2)?,
                    to: row.get(3)?,
                })
            },
        )
        .optional()
        .map_err(db("read the waiting update"))
}

/// An agent's `kk sync` is a safe moment only when no other work of its
/// turn may still change files. A background task or a subagent that the
/// hooks reported is such work (`05-cascade.md#background-tasks-and-subagents`).
/// So is another program that the harness started, apart from its tool
/// servers and kiki itself, such as `npm test &`
/// (`05-cascade.md#kk-sync-inside-a-turn`).
fn refuse_background(cx: &Context<'_>, store: &Store, row: &view::Row) -> Result<(), Failure> {
    if !crate::caller::is_agent() {
        return Ok(());
    }
    let live: Option<(String, Option<i64>, Option<i32>)> = store
        .reader()
        .query_row(
            "SELECT session_id, background, pid FROM sessions
             WHERE thread_id = ?1 AND state IN ('claimed','running')
             ORDER BY attempt DESC LIMIT 1",
            [&row.thread_id],
            |found| Ok((found.get(0)?, found.get(1)?, found.get(2)?)),
        )
        .optional()
        .map_err(db("read the agent's session"))?;
    let Some((session_id, background, pid)) = live else {
        return Ok(());
    };
    if background.is_some_and(|count| count > 0) {
        return Err(Failure::new(
            4,
            "background_work",
            "a background task or subagent of this turn may still change files; \
             the update waits for the end of the turn",
        ));
    }
    if let Some(pid) = pid
        && let Some(other) = moment::new_processes(cx, store, &session_id, pid)?.first()
    {
        return Err(Failure::new(
            4,
            "background_work",
            format!(
                "the harness runs another program (process {}) that may still change files; \
                 the update waits for the end of the turn",
                other.pid
            ),
        ));
    }
    Ok(())
}

/// A parent whose own revisions have a conflict holds its children back:
/// they wait until it is fixed (`05-cascade.md#a-conflict-in-the-middle`).
fn refuse_conflicted_parent(
    cx: &Context<'_>,
    store: &Store,
    repo: &Repo,
    row: &view::Row,
) -> Result<(), Failure> {
    let Some(parent_id) = &row.parent_id else {
        return Ok(());
    };
    let seen = catchup::seen(store, &repo.repo_id)?;
    let Some(op) = seen.op_heads.first() else {
        return Ok(());
    };
    let Some(parent) = chain::read_thread(cx, store.reader(), &repo.root_path, op, parent_id)?
    else {
        return Ok(());
    };
    if parent.conflicted {
        let name = parent_name(store, row)?.unwrap_or_default();
        return Err(Failure::new(
            4,
            "parent_conflicted",
            format!("{} waits for {name} to fix its conflict", row.slug),
        ));
    }
    Ok(())
}

fn parent_name(store: &Store, row: &view::Row) -> Result<Option<String>, Failure> {
    let Some(parent_id) = &row.parent_id else {
        return Ok(None);
    };
    store
        .reader()
        .query_row(
            "SELECT slug FROM threads WHERE thread_id = ?1",
            [parent_id],
            |found| found.get(0),
        )
        .optional()
        .map_err(db("read the parent"))
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
