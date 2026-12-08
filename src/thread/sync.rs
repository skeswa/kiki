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
//! After the update, `kk sync` folds every helper whose gates passed into
//! this thread, at the same safe moment
//! (`docs/reference/book/07-publishing.md#folding-into-a-parent`).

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
use crate::update::moment::{self, Moment, Verdict};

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
    /// The helpers that folded into this thread, as
    /// [`crate::arrive::fold::fold`] answers.
    pub folded: Vec<serde_json::Value>,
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
    let mut synced = update(cx, store, cwd, thread)?;
    let ready: bool = store
        .reader()
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM arrivals WHERE target_id = ?1 AND state = 'ready')",
            [&synced.thread_id],
            |found| found.get(0),
        )
        .map_err(db("look for helpers to fold"))?;
    if ready {
        let row = view::row(store.reader(), &synced.thread_id)?
            .ok_or_else(|| Failure::new(2, "no_thread", "the thread is gone"))?;
        let at = moment_for(cx, store, &row)?;
        synced.folded = crate::arrive::fold_into(cx, store, &synced.thread_id, Some(at), true)?;
    }
    Ok(synced)
}

/// The update part of [`sync`].
fn update(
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
            folded: Vec::new(),
        });
    }
    if waiting.is_some() {
        refuse_conflicted_parent(cx, store, &repo, &row)?;
    }
    let at = moment_for(cx, store, &row)?;
    match due::run(cx, store, &thread_id, Some(at))? {
        Due::Ran(update) => {
            // The output is the note. When the thread's own agent ran
            // `kk sync`, it has the note now (`05-cascade.md#notes`).
            let own_agent = crate::caller::current().agent_thread() == Some(thread_id.as_str());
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
                folded: Vec::new(),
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
            folded: Vec::new(),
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

/// Whether this `kk sync` may move files now.
///
/// The thread's own agent makes moment 5, which is safe only when no
/// other work of its turn may still change files: a background task or a
/// subagent, known or unknown, or another program that the harness
/// started, such as `npm test &` (`05-cascade.md#kk-sync-inside-a-turn`).
///
/// Anyone else, such as the owner at a terminal, does not make moment 5.
/// Then the agent must be idle, or no harness may run, as at moments 3
/// and 4, so files never move under a working agent
/// (`02-invariants.md`, "Files change only at safe moments"). The update
/// itself checks again under the lock.
fn moment_for(cx: &Context<'_>, store: &mut Store, row: &view::Row) -> Result<Moment, Failure> {
    let own_agent = crate::caller::current().agent_thread() == Some(row.thread_id.as_str());
    if own_agent {
        if let Some(why) = moment::agent_sync_waits(cx, store, &row.thread_id)? {
            return Err(Failure::new(4, "background_work", why));
        }
        return Ok(Moment::Sync);
    }
    if let Verdict::Wait(why) = moment::check(cx, store, &row.thread_id, Some(Moment::OwnerSync))? {
        return Err(Failure::new(
            4,
            "agent_busy",
            format!(
                "the update of {} waits: {why}; it runs at the agent's next safe moment",
                row.slug
            ),
        ));
    }
    Ok(Moment::OwnerSync)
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
