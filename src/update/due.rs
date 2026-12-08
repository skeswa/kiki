//! Starting the updates that are due, each at a safe moment. See
//! `docs/reference/book/05-cascade.md#safe-moments`.
//!
//! Catch-up writes a `waiting` row when a thread's base changes
//! ([`crate::catchup::behind`]). This module runs that row, or finishes an
//! update a crash cut short, once [`super::moment`] says the thread's
//! files may change. Who calls it:
//!
//! | Caller                       | Moment                     | Threads          |
//! | ---------------------------- | -------------------------- | ---------------- |
//! | A hook at `PostToolBatch`    | 1, batch                   | its own          |
//! | A hook at `Stop`             | 2, the end of a turn       | its own          |
//! | The watcher                  | 3 or 4, idle or no harness | every thread     |
//! | `kk sync`                    | 5                          | its own          |
//!
//! A command or hook that notices another thread's update leaves it to
//! the watcher (`05-cascade.md#idle-agents`).

use rusqlite::OptionalExtension;
use serde_json::Value;

use super::moment::{self, Moment, Verdict};
use crate::config::TrunkUpdates;
use crate::failure::Failure;
use crate::operations::locks::{CATCH_UP_WAIT, COMMAND_WAIT};
use crate::operations::{self, Context, Within};
use crate::store::{self, Store};

/// What [`run`] did.
#[derive(Debug, Clone)]
pub enum Due {
    /// No update waits, and none was cut short.
    Nothing,
    /// One waits, for this reason.
    Waits(String),
    /// An update ran to its end: `done` or `recovery`. The value is the
    /// update's row, as [`super::run`] answers.
    Ran(Value),
}

/// Runs the thread's waiting update, or finishes one that a crash cut
/// short, if `at` (or, without it, the records) makes this a safe moment.
///
/// When the update waits, the reason is kept in `meta` under
/// `waits.<thread_id>`, so `kk status` can say why
/// (`docs/reference/book/09-commands.md#kk-status`).
pub fn run(
    cx: &Context<'_>,
    store: &mut Store,
    thread_id: &str,
    at: Option<Moment>,
) -> Result<Due, Failure> {
    let due = run_now(cx, store, thread_id, at)?;
    let why = match &due {
        Due::Waits(why) => Some(why.as_str()),
        Due::Nothing | Due::Ran(_) => None,
    };
    let key = waits_key(thread_id);
    if store::meta(store.reader(), &key)?.as_deref() != why {
        store.write(|tx| match why {
            Some(why) => store::set_meta(tx, &key, why),
            None => {
                tx.execute("DELETE FROM meta WHERE key = ?1", [&key])
                    .map_err(db("forget why an update waits"))?;
                Ok(())
            }
        })?;
    }
    Ok(due)
}

/// The `meta` key that holds why the thread's update last waited.
pub fn waits_key(thread_id: &str) -> String {
    format!("waits.{thread_id}")
}

fn run_now(
    cx: &Context<'_>,
    store: &mut Store,
    thread_id: &str,
    at: Option<Moment>,
) -> Result<Due, Failure> {
    let Some(thread) = read_thread(store, thread_id)? else {
        return Ok(Due::Nothing);
    };
    if let Some(operation_id) = interrupted(store, thread_id)? {
        // A cut-short trunk move keeps the trunk rule: it goes on at the
        // end of a turn, not between batches. Its files are half moved, so
        // finishing sooner would be defensible, but the owner chose when
        // trunk changes may reach a busy agent (`05-cascade.md#trunk`).
        // Pinning does not stop it: the thread was not pinned when it began.
        if let Some(why) = trunk_waits(store, &thread, at)? {
            return Ok(Due::Waits(why));
        }
        return finish_interrupted(cx, store, &thread, &operation_id, at);
    }
    let Some(shape) = waiting(store, thread_id)? else {
        return Ok(Due::Nothing);
    };
    if let Some(why) = held_back(store, &thread, &shape, at)? {
        return Ok(Due::Waits(why));
    }
    if let Verdict::Wait(why) = moment::check(cx, store, thread_id, at)? {
        return Ok(Due::Waits(why));
    }
    // Under the lock, the moment must still be safe: a launch may have
    // claimed the thread, or a prompt may have come in, since the look.
    let recheck = |cx: &Context<'_>, store: &mut Store| -> Result<Option<String>, Failure> {
        Ok(match moment::check(cx, store, thread_id, at)? {
            Verdict::Safe(_) => None,
            Verdict::Wait(why) => Some(why),
        })
    };
    // Only `kk sync` waits for a busy thread lock. A hook or the watcher
    // leaves the update waiting for the next chance
    // (`docs/reference/book/13-architecture/harness-adapter.md#hooks-never-block`).
    let wait = match at {
        Some(Moment::Sync | Moment::OwnerSync) => COMMAND_WAIT,
        _ => CATCH_UP_WAIT,
    };
    let start = super::Start {
        target: super::Target::Waiting,
        recheck: Some(&recheck),
        wait,
    };
    match super::run_checked(cx, store, thread_id, start) {
        // Another caller ran it first, or catch-up dropped it.
        Ok(answer) if answer["state"] == "nothing" => Ok(Due::Nothing),
        Ok(answer) => {
            moment::forget_quiet(store, thread_id)?;
            Ok(Due::Ran(answer))
        }
        Err(failure) if failure.reason == "thread_lock_busy" => Ok(Due::Waits(failure.message)),
        Err(failure) if failure.code == 4 => Ok(Due::Waits(failure.message)),
        Err(failure) => Err(failure),
    }
}

/// Runs every due update that the watcher may start, nearest trunk first,
/// so a stack moves from the bottom up (`05-cascade.md#stacks`). Returns
/// one warning for each update that failed.
pub fn run_all(cx: &Context<'_>, store: &mut Store) -> Result<Vec<String>, Failure> {
    let mut due: Vec<(usize, String, String)> = Vec::new();
    {
        let conn = store.reader();
        let mut statement = conn
            .prepare(
                "SELECT DISTINCT t.thread_id, t.slug FROM threads t JOIN base_updates u
                   USING (thread_id)
                 WHERE u.state = 'waiting' AND t.lifecycle IN ('active','proposed')
                 ORDER BY t.created_at, t.thread_id",
            )
            .map_err(db("list the waiting updates"))?;
        let rows: Vec<(String, String)> = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(db("list the waiting updates"))?
            .collect::<Result<_, _>>()
            .map_err(db("list the waiting updates"))?;
        for (thread_id, slug) in rows {
            due.push((operations::depth(store, &thread_id)?, thread_id, slug));
        }
    }
    due.sort();
    let mut warnings = Vec::new();
    for (_, thread_id, slug) in due {
        match run(cx, store, &thread_id, None) {
            // An idle update that left conflicts wakes an autonomous agent
            // to fix them (`05-cascade.md#conflicts`).
            Ok(Due::Ran(update)) => {
                let conflicted = update["conflicts"]
                    .as_array()
                    .is_some_and(|conflicts| !conflicts.is_empty());
                if conflicted
                    && let Some(note_id) = update["note"]["note_id"].as_str()
                    && let Err(failure) = crate::note::wake::for_conflict(cx, store, note_id)
                {
                    warnings.push(format!("could not wake {slug}: {}", failure.message));
                }
            }
            Ok(_) => {}
            Err(failure) => {
                warnings.push(format!("could not update {slug}: {}", failure.message));
            }
        }
    }
    Ok(warnings)
}

/// The thread as this module needs it.
struct Thread {
    thread_id: String,
    slug: String,
    root: std::path::PathBuf,
    on_trunk: bool,
    pinned: bool,
    diverged: Option<String>,
}

fn read_thread(store: &Store, thread_id: &str) -> Result<Option<Thread>, Failure> {
    store
        .reader()
        .query_row(
            "SELECT t.thread_id, t.slug, r.root_path, t.parent_id IS NULL, t.pinned, t.diverged
             FROM threads t JOIN repos r USING (repo_id)
             WHERE t.thread_id = ?1 AND t.lifecycle IN ('active','proposed')",
            [thread_id],
            |row| {
                Ok(Thread {
                    thread_id: row.get(0)?,
                    slug: row.get(1)?,
                    root: std::path::PathBuf::from(row.get::<_, String>(2)?),
                    on_trunk: row.get(3)?,
                    pinned: row.get(4)?,
                    diverged: row.get(5)?,
                })
            },
        )
        .optional()
        .map_err(db("read the thread"))
}

/// Why a waiting update cannot run at all now, whatever the moment.
fn held_back(
    store: &Store,
    thread: &Thread,
    shape: &str,
    at: Option<Moment>,
) -> Result<Option<String>, Failure> {
    if let Some(why) = &thread.diverged {
        return Ok(Some(format!("{} is diverged ({why})", thread.slug)));
    }
    // Catch-up wrote down that a conflict, or an unfinished revision,
    // beneath the thread holds it back (`05-cascade.md#a-conflict-in-the-middle`).
    if let Some(why) = store::meta(
        store.reader(),
        &crate::catchup::behind::held_key(&thread.thread_id),
    )? {
        return Ok(Some(format!("{}: {why}", thread.slug)));
    }
    let open: Option<String> = store
        .reader()
        .query_row(
            "SELECT state FROM base_updates
             WHERE thread_id = ?1 AND state IN ('updating','recovery')",
            [&thread.thread_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("look for an open update"))?;
    if let Some(state) = open {
        return Ok(Some(format!("{} has an update in {state}", thread.slug)));
    }
    // An in-place check uses the folder as it is (`07-publishing.md#checks`).
    if let Some(why) = crate::arrive::checks::running_in_place(store, &thread.thread_id)? {
        return Ok(Some(format!("{}: {why}", thread.slug)));
    }
    // Only a root thread's move follows trunk. A Rewritten update of a
    // root thread, as after a `jj rebase` by hand, is an ordinary one.
    if thread.on_trunk && shape == "move" {
        // A pinned thread gets no trunk updates. Trunk changes rarely
        // concern the work, so a busy agent is not disturbed for them
        // between batches unless the owner asks (`05-cascade.md#trunk`).
        // One move still reaches a pinned thread: off work that landed and
        // onto the trunk commit that holds it
        // (`07-publishing.md#landing-on-trunk`).
        if thread.pinned && !leaves_landed_work(store, &thread.thread_id)? {
            return Ok(Some(format!("{} is pinned", thread.slug)));
        }
        if let Some(why) = batch_too_soon(thread, at) {
            return Ok(Some(why));
        }
    }
    Ok(None)
}

/// Whether the thread's waiting move goes to a trunk commit that holds
/// landed work. Catch-up writes such a move for a pinned thread only when
/// it sits on that work ([`crate::catchup::behind`]). So the move takes it
/// off a landed parent, or off its own landed revisions, and no further.
fn leaves_landed_work(store: &Store, thread_id: &str) -> Result<bool, Failure> {
    store
        .reader()
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM base_updates u JOIN arrivals a
               ON a.landed_commit = u.to_commit AND a.state = 'arrived'
             WHERE u.thread_id = ?1 AND u.state = 'waiting' AND u.shape = 'move')",
            [thread_id],
            |row| row.get(0),
        )
        .map_err(db("look for a move off landed work"))
}

/// With `[update] trunk = "idle"`, a trunk update waits for the end of
/// the turn rather than run between batches.
fn batch_too_soon(thread: &Thread, at: Option<Moment>) -> Option<String> {
    (at == Some(Moment::Batch) && moment::settings(&thread.root).trunk == TrunkUpdates::Idle).then(
        || "a trunk update waits for the end of the turn ([update] trunk = \"idle\")".to_string(),
    )
}

/// Why a cut-short update of a root thread onto trunk waits at this
/// moment, if it does.
fn trunk_waits(
    store: &Store,
    thread: &Thread,
    at: Option<Moment>,
) -> Result<Option<String>, Failure> {
    if !thread.on_trunk {
        return Ok(None);
    }
    let shape: Option<String> = store
        .reader()
        .query_row(
            "SELECT shape FROM base_updates WHERE thread_id = ?1 AND state = 'updating'",
            [&thread.thread_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("read the cut-short update"))?;
    Ok(match shape.as_deref() {
        Some("move") => batch_too_soon(thread, at),
        _ => None,
    })
}

/// The shape of the thread's waiting update, if one waits. Its target is
/// read again under the thread lock ([`super::Target::Waiting`]).
fn waiting(store: &Store, thread_id: &str) -> Result<Option<String>, Failure> {
    store
        .reader()
        .query_row(
            "SELECT shape FROM base_updates WHERE thread_id = ?1 AND state = 'waiting'",
            [thread_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("read the waiting update"))
}

/// Whether a crash cut an update of this thread short.
pub fn cut_short(store: &Store, thread_id: &str) -> Result<bool, Failure> {
    Ok(interrupted(store, thread_id)?.is_some())
}

/// An update of this thread that a crash cut short.
fn interrupted(store: &Store, thread_id: &str) -> Result<Option<String>, Failure> {
    store
        .reader()
        .query_row(
            "SELECT operation_id FROM operations
             WHERE thread_id = ?1 AND kind = 'update' AND state IN ('running','undoing')",
            [thread_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("look for a cut-short update"))
}

/// Finishes a cut-short update at this moment, through the same catch-up
/// path as any other caller, so there is one recovery path
/// (`docs/reference/book/02-invariants.md#one-recovery-path`).
fn finish_interrupted(
    cx: &Context<'_>,
    store: &mut Store,
    thread: &Thread,
    operation_id: &str,
    at: Option<Moment>,
) -> Result<Due, Failure> {
    let before = cx.moment();
    cx.set_moment(at.or(before));
    let recovered = operations::recover(cx, store, &Within::Thread(thread.thread_id.clone()));
    cx.set_moment(before);
    let recovered = recovered?;
    if let Some((_, message)) = recovered.failed.into_iter().next() {
        return Ok(Due::Waits(message));
    }
    let state: String = store
        .reader()
        .query_row(
            "SELECT state FROM operations WHERE operation_id = ?1",
            [operation_id],
            |row| row.get(0),
        )
        .map_err(db("read the update's state"))?;
    match state.as_str() {
        "done" => Ok(Due::Ran(super::answer(store, &thread.slug, operation_id)?)),
        "undone" => Ok(Due::Waits(
            "the update was cut short before anything moved, and waits again".to_string(),
        )),
        _ => Ok(Due::Waits(format!(
            "an update of {} was cut short and waits for a safe moment",
            thread.slug
        ))),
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
