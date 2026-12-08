//! Bringing a thread up to date with its base now: `kk sync`. See
//! `docs/reference/book/09-commands.md#kk-sync` and
//! `docs/reference/book/05-cascade.md#kk-sync-inside-a-turn`.
//!
//! Catch-up, which every command runs first, writes the waiting base
//! update ([`crate::catchup::behind`]). `kk sync` then checks that this is
//! a safe moment and asks the update module to run it.
//!
//! The update module, which saves, moves, and proves, now exists
//! ([`crate::update::run`]). But nothing calls it at a safe moment yet, and
//! `kk sync` is one of those moments. So for now `kk sync` stops after the
//! checks: it says which update waits and exits with code 4. The safe-moment
//! work should make [`run_waiting`] call the update module. The two meet
//! only in the `base_updates` table, as issue #38 asks. Folding helpers
//! whose gates passed waits for that work too.

use std::path::Path;

use rusqlite::OptionalExtension;

use super::done::{open_update, own_thread_only};
use super::{view, which};
use crate::catchup::{self, Repo};
use crate::chain;
use crate::failure::Failure;
use crate::operations::Context;
use crate::store::Store;

/// What `kk sync` found or did.
#[derive(Debug, Clone)]
pub struct Synced {
    pub thread_id: String,
    pub repo: Repo,
    /// The parent's name, or `None` on trunk.
    pub base_name: Option<String>,
    pub base: String,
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
        Some(_) => {
            return Err(Failure::new(
                4,
                "updating",
                format!("kiki is already moving the files of {}", row.slug),
            ));
        }
        None => {}
    }
    refuse_background(store, &row)?;
    let base_name = parent_name(store, &row)?;
    let Some(waiting) = waiting(store, &thread_id)? else {
        return Ok(Synced {
            thread_id,
            repo,
            base_name,
            base: row.synced_base,
        });
    };
    refuse_conflicted_parent(cx, store, &repo, &row)?;
    run_waiting(&row, base_name.as_deref(), &waiting)
}

/// Runs the waiting update. Until `kk sync` starts updates itself, this
/// says what waits and refuses with code 4.
fn run_waiting(
    row: &view::Row,
    base_name: Option<&str>,
    waiting: &Waiting,
) -> Result<Synced, Failure> {
    Err(Failure::new(
        4,
        "update_waiting",
        format!(
            "base {} {} → {} waits ({}): kiki cannot run base updates yet, so {}'s files stay as they are",
            base_name.unwrap_or("trunk"),
            chain::short(&waiting.from),
            chain::short(&waiting.to),
            waiting.shape,
            row.slug
        ),
    ))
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
fn refuse_background(store: &Store, row: &view::Row) -> Result<(), Failure> {
    if !crate::caller::is_agent() {
        return Ok(());
    }
    let background: Option<i64> = store
        .reader()
        .query_row(
            "SELECT background FROM sessions
             WHERE thread_id = ?1 AND state IN ('claimed','running')
             ORDER BY attempt DESC LIMIT 1",
            [&row.thread_id],
            |found| found.get(0),
        )
        .optional()
        .map_err(db("read the agent's session"))?
        .flatten();
    if background.is_some_and(|count| count > 0) {
        return Err(Failure::new(
            4,
            "background_work",
            "a background task or subagent of this turn may still change files; \
             the update waits for the end of the turn",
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
