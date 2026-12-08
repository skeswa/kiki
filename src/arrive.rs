//! Arriving: proposing finished work, its gates, and folding it into a
//! parent. See `docs/reference/book/07-publishing.md` and the `arrivals`
//! table in `docs/reference/book/13-architecture/schema.md#arrivals`.
//!
//! One row of `arrivals` is one try to reach the base, like a parcel with
//! a tracking number. `kk close` writes it ([`propose`]) and makes the
//! thread `proposed`. From then on nobody waits: each catch-up moves the
//! row forward as far as it can go ([`advance`]):
//!
//! | State              | Meaning                                                   |
//! | ------------------ | --------------------------------------------------------- |
//! | `checking`         | the checks run at one exact tip ([`checks`])              |
//! | `waiting_approval` | the checks passed; the owner runs `kk approve`            |
//! | `ready`            | every gate passed; the fold waits for the parent, or the pull request is open |
//! | `moving`           | the fold runs ([`fold`])                                  |
//! | `arrived`          | the work is in the parent                                 |
//! | `wanted`           | sent back by a check or a conflict; the thread still wants to arrive |
//! | `returned`         | the wish is dropped: cancelled, rejected, or the target went |
//!
//! A gate judges one exact tip. If the thread finishes a new tip, every
//! gate runs again and an approval is dropped. If only its base moved and
//! jj moved the thread cleanly, the checks run again and the approval
//! stays, since what the owner saw did not change.
//!
//! Who may do what (`docs/reference/book/13-architecture/op-log-watcher.md`):
//!
//! | Caller                   | Collects results | Starts checks   | Folds                   | Cleans up |
//! | ------------------------ | ---------------- | --------------- | ----------------------- | --------- |
//! | any catch-up             | yes              | no              | no                      | no        |
//! | a hook                   | yes              | its own thread's | into its own thread, at its safe moment | no |
//! | a command that names it  | yes              | yes             | if the parent is idle   | yes       |
//! | the watcher              | yes              | yes             | if the parent is idle   | yes       |
//!
//! [`landing`] notices work that reached trunk, and `kk close --landed` lets you
//! say so. [`pull_request`] pushes work to GitHub and opens a pull
//! request, where the owner turned that on.
//! In-place checks are not built either; the settings refuse
//! `in_place = true` until they are.

use std::path::{Path, PathBuf};

use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::{Value, json};

use crate::config::{Approval, Gate};
use crate::failure::Failure;
use crate::operations::{Context, Within};
use crate::store::{Event, Store, new_id, record_event};
use crate::update::moment::Moment;

pub mod checks;
pub mod fold;
pub mod landing;
pub mod pull_request;

/// The states of an arrival that is still on its way.
pub const OPEN: &str = "'wanted','checking','waiting_approval','ready','moving'";

/// One row of `arrivals`.
#[derive(Debug, Clone)]
pub struct Arrival {
    pub arrival_id: String,
    pub thread_id: String,
    /// The parent thread it folds into, or `None` for trunk.
    pub target_id: Option<String>,
    pub tip: String,
    pub base: String,
    pub state: String,
    pub approval: String,
    pub approved_tip: Option<String>,
    pub check_tries: i64,
    pub reason: Option<String>,
    /// The tip that kiki pushed to GitHub for a pull request, if any.
    pub pushed_tip: Option<String>,
    /// The pull request's address, once kiki opened or found it.
    pub pr_url: Option<String>,
}

const COLUMNS: &str = "arrival_id, thread_id, target_id, tip, base, state, approval,
    approved_tip, check_tries, reason, pushed_tip, pr_url";

fn from_sql(row: &rusqlite::Row<'_>) -> rusqlite::Result<Arrival> {
    Ok(Arrival {
        arrival_id: row.get(0)?,
        thread_id: row.get(1)?,
        target_id: row.get(2)?,
        tip: row.get(3)?,
        base: row.get(4)?,
        state: row.get(5)?,
        approval: row.get(6)?,
        approved_tip: row.get(7)?,
        check_tries: row.get(8)?,
        reason: row.get(9)?,
        pushed_tip: row.get(10)?,
        pr_url: row.get(11)?,
    })
}

/// One arrival by id.
pub fn load(store: &Store, arrival_id: &str) -> Result<Option<Arrival>, Failure> {
    store
        .reader()
        .query_row(
            &format!("SELECT {COLUMNS} FROM arrivals WHERE arrival_id = ?1"),
            [arrival_id],
            from_sql,
        )
        .optional()
        .map_err(db("read an arrival"))
}

/// The thread's arrival that is still on its way, if any.
pub fn open_of(conn: &rusqlite::Connection, thread_id: &str) -> Result<Option<Arrival>, Failure> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM arrivals WHERE thread_id = ?1 AND state IN ({OPEN})"),
        [thread_id],
        from_sql,
    )
    .optional()
    .map_err(db("read a thread's arrival"))
}

/// A thread, as arriving needs it.
#[derive(Debug, Clone)]
pub struct Thread {
    pub thread_id: String,
    pub repo_id: String,
    pub slug: String,
    pub root: PathBuf,
    pub lifecycle: String,
    pub parent_id: Option<String>,
    pub workspace: PathBuf,
    pub workspace_name: String,
    pub synced_base: String,
    pub tip_commit: Option<String>,
    pub tip_change: Option<String>,
    pub head_commit: Option<String>,
    pub bookmark: Option<String>,
    pub bookmark_commit: Option<String>,
    pub conflicted: bool,
    pub diverged: Option<String>,
}

/// One thread by id, whatever its state.
pub fn thread(conn: &rusqlite::Connection, thread_id: &str) -> Result<Option<Thread>, Failure> {
    conn.query_row(
        "SELECT t.thread_id, t.repo_id, t.slug, r.root_path, t.lifecycle, t.parent_id,
                t.workspace_path, t.workspace_name, t.synced_base, t.tip_commit, t.tip_change,
                t.head_commit, t.bookmark, t.bookmark_commit, t.conflicted, t.diverged
         FROM threads t JOIN repos r USING (repo_id) WHERE t.thread_id = ?1",
        [thread_id],
        |row| {
            Ok(Thread {
                thread_id: row.get(0)?,
                repo_id: row.get(1)?,
                slug: row.get(2)?,
                root: PathBuf::from(row.get::<_, String>(3)?),
                lifecycle: row.get(4)?,
                parent_id: row.get(5)?,
                workspace: PathBuf::from(row.get::<_, String>(6)?),
                workspace_name: row.get(7)?,
                synced_base: row.get(8)?,
                tip_commit: row.get(9)?,
                tip_change: row.get(10)?,
                head_commit: row.get(11)?,
                bookmark: row.get(12)?,
                bookmark_commit: row.get(13)?,
                conflicted: row.get(14)?,
                diverged: row.get(15)?,
            })
        },
    )
    .optional()
    .map_err(db("read a thread"))
}

/// The gate for a repo: `[arrive.parent]` for a fold, `[arrive.trunk]`
/// otherwise. A mistake in the settings file gives the defaults, which
/// run no checks.
pub fn gate(root: &Path, to_parent: bool) -> Gate {
    let settings = crate::config::Config::read()
        .map(|config| config.settings(Some(root)))
        .ok();
    match settings {
        Some(settings) if to_parent => settings.arrive_parent,
        Some(settings) => settings.arrive_trunk,
        None => Gate {
            checks: Vec::new(),
            approval: Approval::None,
            check_attempts: 2,
            check_timeout: std::time::Duration::from_secs(600),
            setup: String::new(),
            in_place: false,
        },
    }
}

/// The word saved in `arrivals.approval`.
pub fn approval_word(approval: Approval) -> &'static str {
    match approval {
        Approval::None => "none",
        Approval::Human => "human",
        Approval::Pr => "pr",
    }
}

/// The commit a thread must sit on to arrive: its parent's finished tip,
/// or the parent's own base when it has finished nothing. For trunk, the
/// thread's own base.
pub fn target_base(
    conn: &rusqlite::Connection,
    thread: &Thread,
    target: Option<&str>,
) -> Result<Option<String>, Failure> {
    let Some(target) = target else {
        return Ok(Some(thread.synced_base.clone()));
    };
    Ok(self::thread(conn, target)?.map(|parent| parent.tip_commit.unwrap_or(parent.synced_base)))
}

/// Proposes the thread's finished tip: writes its arrival as `checking`
/// and makes the thread `proposed`, in one transaction. A thread that
/// still wants to arrive after a failed check gets its old row back, and
/// `reset` starts its count of failed attempts again, as a new `kk close`
/// does. Returns the arrival's id.
#[allow(clippy::too_many_arguments)]
pub fn propose(
    tx: &Transaction<'_>,
    thread: &Thread,
    target: Option<&str>,
    tip: &str,
    base: &str,
    approval: Approval,
    actor: &str,
    reset: bool,
    now: i64,
) -> Result<String, Failure> {
    let open: Option<(String, String)> = tx
        .query_row(
            &format!(
                "SELECT arrival_id, state FROM arrivals WHERE thread_id = ?1 AND state IN ({OPEN})"
            ),
            [&thread.thread_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(db("read the thread's arrival"))?;
    let arrival_id = match open {
        Some((id, state)) if state == "wanted" => {
            tx.execute(
                "UPDATE arrivals SET state = 'checking', tip = ?1, base = ?2, target_id = ?3,
                   approval = ?4, approved_tip = NULL, approved_by = NULL, reason = NULL,
                   check_tries = CASE WHEN ?5 THEN 0 ELSE check_tries END
                 WHERE arrival_id = ?6",
                params![tip, base, target, approval_word(approval), reset, id],
            )
            .map_err(db("propose again"))?;
            id
        }
        Some((id, _)) => {
            if reset {
                tx.execute(
                    "UPDATE arrivals SET check_tries = 0 WHERE arrival_id = ?1",
                    [&id],
                )
                .map_err(db("reset the failed attempts"))?;
            }
            id
        }
        None => {
            let id = new_id();
            tx.execute(
                "INSERT INTO arrivals (arrival_id, thread_id, target_id, tip, base, state,
                   approval, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'checking', ?6, ?7)",
                params![
                    id,
                    thread.thread_id,
                    target,
                    tip,
                    base,
                    approval_word(approval),
                    now
                ],
            )
            .map_err(db("save the arrival"))?;
            id
        }
    };
    tx.execute(
        "UPDATE threads SET lifecycle = 'proposed', touched_at = ?1
         WHERE thread_id = ?2 AND lifecycle = 'active'",
        params![now, thread.thread_id],
    )
    .map_err(db("make the thread proposed"))?;
    event(
        tx,
        thread,
        actor,
        "proposed",
        "silent",
        json!({ "arrival_id": arrival_id, "tip": tip, "base": base, "target": target }),
        now,
    )?;
    Ok(arrival_id)
}

/// Drops the wish to arrive, as `kk close --cancel` does: the arrival is
/// `returned` with `reason`, and a `proposed` thread is `active` again.
/// Returns false if nothing was on its way.
pub fn cancel(
    store: &mut Store,
    thread: &Thread,
    actor: &str,
    reason: &str,
    now: i64,
) -> Result<bool, Failure> {
    store.write(|tx| {
        let changed = tx
            .execute(
                &format!(
                    "UPDATE arrivals SET state = 'returned', reason = ?1, ended_at = ?2
                     WHERE thread_id = ?3 AND state IN ({OPEN}) AND state <> 'moving'"
                ),
                params![reason, now, thread.thread_id],
            )
            .map_err(db("drop the arrival"))?;
        if changed == 0 {
            return Ok(false);
        }
        back_to_active(tx, &thread.thread_id, now)?;
        event(
            tx,
            thread,
            actor,
            "arrival_returned",
            "silent",
            json!({ "reason": reason }),
            now,
        )?;
        Ok(true)
    })
}

/// What a caller may do while it moves arrivals forward.
#[derive(Debug, Clone, Copy, Default)]
pub struct May {
    /// Start checks.
    pub spawn: bool,
    /// Fold a `ready` helper into its parent. The moment is the parent's:
    /// `None` reads it from the records, as the watcher does.
    pub fold: Option<Option<Moment>>,
    /// Clean up a thread whose work arrived, or keep a trunk thread whose
    /// gates passed. It also lets the caller push a trunk thread and open
    /// its pull request ([`pull_request`]).
    pub cleanup: bool,
}

impl May {
    /// Only collect results and follow what changed.
    pub fn look() -> May {
        May::default()
    }

    /// Everything, at the parent's moment `moment`.
    pub fn all(moment: Option<Moment>) -> May {
        May {
            spawn: true,
            fold: Some(moment),
            cleanup: true,
        }
    }
}

/// Catch-up's part: moves every arrival `within` reach forward. The
/// watcher may do everything; a hook may also start its own thread's
/// checks; any other caller only collects results. Problems become
/// warnings, so one arrival never stops the rest.
pub fn look(cx: &Context<'_>, store: &mut Store, within: &Within, watcher: bool) -> Vec<String> {
    let mut warnings = Vec::new();
    let ids = match in_reach(store, within) {
        Ok(ids) => ids,
        Err(failure) => return vec![failure.message],
    };
    for (arrival_id, thread_id) in ids {
        let may = match within {
            _ if watcher => May::all(None),
            Within::Thread(own) if *own == thread_id => May {
                spawn: true,
                ..May::default()
            },
            _ => May::look(),
        };
        if let Err(failure) = advance(cx, store, &arrival_id, may) {
            warnings.push(format!(
                "could not move arrival {arrival_id} forward: {}",
                failure.message
            ));
        }
    }
    // A folded helper whose cleanup has not run yet, as after a crash
    // between the fold and its cleanup (the crash table in
    // `07-publishing.md#folding-into-a-parent`).
    if watcher && let Err(failure) = fold::clean_up_folded(cx, store, None) {
        warnings.push(format!(
            "could not clean up a folded thread: {}",
            failure.message
        ));
    }
    warnings
}

/// A command's part, for the threads it was asked about: moves their
/// arrivals as far as they go, with everything allowed. A fold waits for
/// the parent's own safe moment, quiet period included, as the watcher's
/// does: only the owner's `kk sync` may skip the quiet period
/// (`05-cascade.md#safe-moments`). Returns what the last fold did, if one
/// ran.
pub fn drive_threads(
    cx: &Context<'_>,
    store: &mut Store,
    thread_ids: &[String],
) -> Result<Option<Value>, Failure> {
    let mut folded = None;
    for thread_id in thread_ids {
        if let Some(arrival) = open_of(store.reader(), thread_id)?
            && let Some(done) = advance(cx, store, &arrival.arrival_id, May::all(None))?
        {
            folded = Some(done);
        }
        fold::clean_up_folded(cx, store, Some(thread_id))?;
    }
    Ok(folded)
}

/// A command that only looks, such as `kk status`, starts the checks of
/// the thread it was asked about, and folds nothing.
pub fn start_checks(cx: &Context<'_>, store: &mut Store, thread_id: &str) -> Vec<String> {
    let may = May {
        spawn: true,
        ..May::default()
    };
    match open_of(store.reader(), thread_id) {
        Ok(Some(arrival)) => match advance(cx, store, &arrival.arrival_id, may) {
            Ok(_) => Vec::new(),
            Err(failure) => vec![failure.message],
        },
        Ok(None) => Vec::new(),
        Err(failure) => vec![failure.message],
    }
}

/// Folds every `ready` helper into `parent_id` at `moment`: a hook at its
/// safe moment, or `kk sync`. A hook leaves the helper's cleanup to
/// others, since cleanup ends terminals and a hook must be quick.
pub fn fold_into(
    cx: &Context<'_>,
    store: &mut Store,
    parent_id: &str,
    moment: Option<Moment>,
    cleanup: bool,
) -> Result<Vec<Value>, Failure> {
    let ready: Vec<String> = {
        let mut statement = store
            .reader()
            .prepare(
                "SELECT arrival_id FROM arrivals WHERE target_id = ?1
                   AND state IN ('checking','waiting_approval','ready')
                 ORDER BY created_at, arrival_id",
            )
            .map_err(db("list the helpers to fold"))?;
        statement
            .query_map([parent_id], |row| row.get(0))
            .map_err(db("list the helpers to fold"))?
            .collect::<Result<_, _>>()
            .map_err(db("list the helpers to fold"))?
    };
    let mut folded = Vec::new();
    for arrival_id in ready {
        let may = May {
            spawn: false,
            fold: Some(moment),
            cleanup,
        };
        if let Some(done) = advance(cx, store, &arrival_id, may)? {
            folded.push(done);
        }
    }
    Ok(folded)
}

/// The open arrivals within reach, as `(arrival_id, thread_id)`.
fn in_reach(store: &Store, within: &Within) -> Result<Vec<(String, String)>, Failure> {
    let mut statement = store
        .reader()
        .prepare(&format!(
            "SELECT a.arrival_id, a.thread_id, t.repo_id FROM arrivals a
             JOIN threads t ON t.thread_id = a.thread_id
             WHERE a.state IN ({OPEN}) ORDER BY a.created_at, a.arrival_id"
        ))
        .map_err(db("list the arrivals"))?;
    let rows: Vec<(String, String, String)> = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .map_err(db("list the arrivals"))?
        .collect::<Result<_, _>>()
        .map_err(db("list the arrivals"))?;
    Ok(rows
        .into_iter()
        .filter(|(_, thread_id, repo_id)| match within {
            Within::Thread(id) => id == thread_id,
            Within::Repos(ids) => ids.contains(repo_id),
            Within::Everywhere => true,
        })
        .map(|(arrival, thread, _)| (arrival, thread))
        .collect())
}

/// Moves one arrival forward as far as it goes now. Returns what a fold
/// did, if one ran.
pub fn advance(
    cx: &Context<'_>,
    store: &mut Store,
    arrival_id: &str,
    may: May,
) -> Result<Option<Value>, Failure> {
    // Each pass makes one change. A handful is enough to go from a new
    // tip to `ready`; the limit only guards against a loop.
    for _ in 0..8 {
        let Some(arrival) = load(store, arrival_id)? else {
            return Ok(None);
        };
        let Some(thread) = thread(store.reader(), &arrival.thread_id)? else {
            return Ok(None);
        };
        match next(cx, store, &arrival, &thread, may)? {
            Next::Again => continue,
            Next::Stop => return Ok(None),
            Next::Folded(answer) => return Ok(Some(answer)),
        }
    }
    Ok(None)
}

/// What [`next`] did.
enum Next {
    /// It changed something; look again.
    Again,
    /// Nothing more to do now.
    Stop,
    /// A fold ran.
    Folded(Value),
}

fn next(
    cx: &Context<'_>,
    store: &mut Store,
    arrival: &Arrival,
    thread: &Thread,
    may: May,
) -> Result<Next, Failure> {
    let now = cx.now();
    let gate = gate(&thread.root, arrival.target_id.is_some());
    if arrival.state == "moving" {
        // The fold's own operation owns it; catch-up finishes or undoes it.
        return Ok(Next::Stop);
    }
    // The target thread folded, landed, or closed first.
    if let Some(target) = &arrival.target_id {
        let target_row = self::thread(store.reader(), target)?;
        let gone = match &target_row {
            Some(row) => !matches!(row.lifecycle.as_str(), "active" | "proposed"),
            None => true,
        };
        if gone {
            let (name, how) = target_row
                .map(|row| (row.slug, row.lifecycle))
                .unwrap_or_else(|| ("its parent".to_string(), "gone".to_string()));
            let reason = format!("{name} is {how}, so there is nothing to fold into");
            give_back(store, arrival, thread, "returned", &reason, now)?;
            return Ok(Next::Stop);
        }
    }
    if arrival.state == "wanted" {
        return propose_again(cx, store, arrival, thread, &gate, now);
    }
    if !matches!(thread.lifecycle.as_str(), "proposed") {
        return Ok(Next::Stop);
    }
    if thread.conflicted {
        // A base update left conflicts: the agent fixes them first, and
        // every gate runs again later. Work already pushed for a pull
        // request needs a new close, since it is pushed once for each.
        let state = if arrival.pushed_tip.is_some() {
            "returned"
        } else {
            "wanted"
        };
        give_back(
            store,
            arrival,
            thread,
            state,
            "its revisions have conflicts to fix first",
            now,
        )?;
        return Ok(Next::Stop);
    }
    // An in-place check holds the thread's update back, so its result is
    // read before the rule below, or the two would wait for each other.
    if arrival.state == "checking" && checks::running_in_place(store, &thread.thread_id)?.is_some()
    {
        match checks::step(cx, store, arrival, &gate, false)? {
            checks::Step::Running | checks::Step::Passed => {}
            checks::Step::Failed(failed) => {
                check_failed(store, arrival, thread, &gate, &failed, now)?;
                return Ok(Next::Stop);
            }
        }
    }
    // Up to date first: a base update that waits or runs comes first.
    let open_update: bool = store
        .reader()
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM base_updates WHERE thread_id = ?1
               AND state IN ('waiting','updating','recovery'))",
            [&thread.thread_id],
            |row| row.get(0),
        )
        .map_err(db("read the thread's updates"))?;
    let Some(base_now) = target_base(store.reader(), thread, arrival.target_id.as_deref())? else {
        return Ok(Next::Stop);
    };
    if open_update || thread.synced_base != base_now {
        return Ok(Next::Stop);
    }
    // With nothing finished, the tip is the base.
    let tip_now = thread
        .tip_commit
        .clone()
        .unwrap_or_else(|| thread.synced_base.clone());
    if tip_now == base_now && arrival.tip != arrival.base {
        give_back(
            store,
            arrival,
            thread,
            "returned",
            "it has no finished work any more",
            now,
        )?;
        return Ok(Next::Stop);
    }
    if arrival.pushed_tip.is_some() && tip_now != arrival.tip {
        // A pull request is pushed only once for each close. A new close
        // runs every gate again and pushes to the same pull request
        // (`07-publishing.md#pull-requests`).
        give_back(
            store,
            arrival,
            thread,
            "returned",
            "its tip changed after it was pushed for a pull request; run kk close again to \
             push the new tip",
            now,
        )?;
        return Ok(Next::Stop);
    }
    if tip_now != arrival.tip || base_now != arrival.base {
        // The base moved and jj moved the thread with it: what was
        // approved did not change, so the approval moves to the new tip.
        // A new tip of the agent's own drops it, even when it came while
        // the base update waited, so both changes are seen at once.
        let rebased = base_now != arrival.base;
        let approved = match (&arrival.approved_tip, rebased) {
            (Some(old), true)
                if *old == arrival.tip
                    && same_changes(
                        cx,
                        &thread.root,
                        (&arrival.base, &arrival.tip),
                        (&base_now, &tip_now),
                    )? =>
            {
                Some(tip_now.clone())
            }
            _ => None,
        };
        store.write(|tx| {
            tx.execute(
                "UPDATE arrivals SET tip = ?1, base = ?2, approved_tip = ?3, state = 'checking'
                 WHERE arrival_id = ?4",
                params![tip_now, base_now, approved, arrival.arrival_id],
            )
            .map_err(db("move the arrival to the new tip"))?;
            event(
                tx,
                thread,
                "kiki",
                "gates_restarted",
                "silent",
                json!({
                    "arrival_id": arrival.arrival_id,
                    "from": arrival.tip,
                    "to": tip_now,
                    "base_moved": rebased,
                    "approval_kept": approved.is_some(),
                }),
                now,
            )?;
            Ok(())
        })?;
        return Ok(Next::Again);
    }
    match arrival.state.as_str() {
        "checking" => match checks::step(cx, store, arrival, &gate, may.spawn)? {
            checks::Step::Running => Ok(Next::Stop),
            checks::Step::Failed(failed) => {
                check_failed(store, arrival, thread, &gate, &failed, now)?;
                Ok(Next::Stop)
            }
            checks::Step::Passed => {
                let human = arrival.approval == "human";
                let approved = arrival.approved_tip.as_deref() == Some(arrival.tip.as_str());
                let state = if human && !approved {
                    "waiting_approval"
                } else {
                    "ready"
                };
                store.write(|tx| {
                    tx.execute(
                        "UPDATE arrivals SET state = ?1 WHERE arrival_id = ?2 AND state = 'checking'",
                        params![state, arrival.arrival_id],
                    )
                    .map_err(db("pass the checks"))?;
                    if state == "waiting_approval" {
                        event(
                            tx,
                            thread,
                            "kiki",
                            "approval_wanted",
                            "loud",
                            json!({ "arrival_id": arrival.arrival_id, "tip": arrival.tip }),
                            now,
                        )?;
                    } else {
                        event(
                            tx,
                            thread,
                            "kiki",
                            "gates_passed",
                            "silent",
                            json!({ "arrival_id": arrival.arrival_id, "tip": arrival.tip }),
                            now,
                        )?;
                    }
                    Ok(())
                })?;
                Ok(Next::Again)
            }
        },
        "waiting_approval" => Ok(Next::Stop),
        "ready" => match &arrival.target_id {
            Some(_) => match may.fold {
                Some(moment) => match fold::fold(cx, store, arrival, moment, may.cleanup)? {
                    fold::Folded::Done(answer) => Ok(Next::Folded(answer)),
                    fold::Folded::Waits(_) => Ok(Next::Stop),
                    fold::Folded::Changed => Ok(Next::Again),
                },
                None => Ok(Next::Stop),
            },
            None if pull_request::wanted(store.reader(), &arrival.arrival_id)? => {
                pull_request::step(cx, store, arrival, thread, may.cleanup)
            }
            None if may.cleanup => {
                fold::keep_for_trunk(cx, store, arrival, thread)?;
                Ok(Next::Stop)
            }
            None => Ok(Next::Stop),
        },
        _ => Ok(Next::Stop),
    }
}

/// Whether the revisions from `new.0` to `new.1` are the ones from `old.0`
/// to `old.1`, moved: the same jj changes, in the same order. jj keeps a
/// revision's change id when it moves it onto a new base, so a clean
/// rebase passes, and a revision the agent added does not. An approval
/// names one exact tip, so only such a move may carry it
/// (`07-publishing.md#proposed-work`).
///
/// Known limit: a finished revision that was rewritten in place keeps its
/// change id too, so an edit made with `jj squash` into it at the same
/// time as a base move would keep the approval.
fn same_changes(
    cx: &Context<'_>,
    root: &Path,
    old: (&str, &str),
    new: (&str, &str),
) -> Result<bool, Failure> {
    let changes = |(base, tip): (&str, &str)| -> Result<Vec<String>, Failure> {
        let out = crate::update::read(
            cx,
            root,
            &[
                "log",
                "--no-graph",
                "-r",
                &format!("{base}..{tip}"),
                "-T",
                r#"change_id ++ "\n""#,
            ],
        )?;
        Ok(out.lines().map(str::to_string).collect())
    };
    Ok(changes(old)? == changes(new)?)
}

/// A thread sent back by a failed check or a conflict proposes its new
/// finished tip by itself once its turn ends, up to `check_attempts`
/// failures (`07-publishing.md#proposed-work`).
fn propose_again(
    cx: &Context<'_>,
    store: &mut Store,
    arrival: &Arrival,
    thread: &Thread,
    gate: &Gate,
    now: i64,
) -> Result<Next, Failure> {
    if thread.lifecycle != "active" || thread.conflicted || thread.diverged.is_some() {
        return Ok(Next::Stop);
    }
    if arrival.check_tries >= i64::from(gate.check_attempts) {
        return Ok(Next::Stop);
    }
    let Some(tip) = &thread.tip_commit else {
        return Ok(Next::Stop);
    };
    if *tip == arrival.tip {
        return Ok(Next::Stop);
    }
    let agent = crate::thread::view::agent(store.reader(), &thread.thread_id)?;
    if agent.display == "working" {
        return Ok(Next::Stop);
    }
    let Some(base) = target_base(store.reader(), thread, arrival.target_id.as_deref())? else {
        return Ok(Next::Stop);
    };
    let _ = cx;
    store.write(|tx| {
        let approval = match arrival.approval.as_str() {
            "human" => Approval::Human,
            "pr" => Approval::Pr,
            _ => Approval::None,
        };
        propose(
            tx,
            thread,
            arrival.target_id.as_deref(),
            tip,
            &base,
            approval,
            "kiki",
            false,
            now,
        )?;
        Ok(())
    })?;
    Ok(Next::Again)
}

/// A check failed at this tip. The thread goes back to `active` and still
/// wants to arrive. Its agent is woken with the end of the output. After
/// `check_attempts` failures, kiki stops proposing, and the parent and the
/// owner are told (`07-publishing.md#checks`).
fn check_failed(
    store: &mut Store,
    arrival: &Arrival,
    thread: &Thread,
    gate: &Gate,
    failed: &checks::Failed,
    now: i64,
) -> Result<(), Failure> {
    let tries = arrival.check_tries + 1;
    let gave_up = tries >= i64::from(gate.check_attempts);
    let how = if failed.timed_out {
        format!(
            "ran longer than its limit of {}s and was stopped",
            gate.check_timeout.as_secs()
        )
    } else if failed.discarded {
        format!(
            "ran {} times in place, and each time the thread's folder changed or a turn \
             started, so no result counted",
            checks::MAX_TRIES
        )
    } else if failed.vanished {
        format!("ended {} times without a result", checks::MAX_TRIES)
    } else {
        format!("ended with code {}", failed.code.unwrap_or(-1))
    };
    let reason = format!("the check `{}` {how}", failed.command);
    store.write(|tx| {
        let changed = tx
            .execute(
                "UPDATE arrivals SET state = 'wanted', check_tries = ?1, reason = ?2
                 WHERE arrival_id = ?3 AND state = 'checking' AND tip = ?4",
                params![tries, reason, arrival.arrival_id, arrival.tip],
            )
            .map_err(db("record the failed check"))?;
        if changed == 0 {
            return Ok(());
        }
        back_to_active(tx, &thread.thread_id, now)?;
        let note_id = new_id();
        let next = if gave_up {
            "Kiki stops proposing it now; the owner or your parent decides what comes next."
                .to_string()
        } else {
            "Fix it and finish a new revision with `kk done`. When your turn ends, kiki proposes \
             it again by itself."
                .to_string()
        };
        let text = format!(
            "[kiki note {note_id}] Your work was not folded: {reason} at {}. {next}\n\
             The last lines of its output:\n{}",
            crate::chain::short(&arrival.tip),
            failed.tail
        );
        crate::note::store_waking(
            tx,
            &note_id,
            &thread.thread_id,
            "check_failed",
            &format!("{}:{}:{}", arrival.arrival_id, arrival.tip, failed.position),
            &text,
            now,
        )?;
        event(
            tx,
            thread,
            "kiki",
            "check_failed",
            "silent",
            json!({
                "arrival_id": arrival.arrival_id,
                "tip": arrival.tip,
                "command": failed.command,
                "exit_code": failed.code,
                "timed_out": failed.timed_out,
                "vanished": failed.vanished,
                "attempt": tries,
                "attempts": gate.check_attempts,
            }),
            now,
        )?;
        if let Some(parent) = &arrival.target_id {
            let note_id = new_id();
            let text = format!(
                "[kiki note {note_id}] Your helper {} was not folded: {reason} (attempt {tries} \
                 of {}). {}",
                thread.slug,
                gate.check_attempts,
                if gave_up {
                    format!(
                        "Kiki stops proposing it. Close it with `kk close {} --keep`, or ask it \
                         to fix the check and run `kk close {}` again.",
                        thread.slug, thread.slug
                    )
                } else {
                    "Its agent was told to fix it.".to_string()
                }
            );
            crate::note::store_with_id(
                tx,
                &note_id,
                parent,
                "child_result",
                &format!("{}:{}:failed:{tries}", thread.thread_id, arrival.arrival_id),
                &text,
                now,
            )?;
            // The helper is `active` again, so it may have been the last
            // one on its way (reason 2 in `harness-adapter.md#starting-a-turn`).
            crate::note::children::settle(tx, parent, now)?;
        }
        if gave_up {
            event(
                tx,
                thread,
                "kiki",
                "gate_failed",
                "loud",
                json!({
                    "arrival_id": arrival.arrival_id,
                    "command": failed.command,
                    "attempts": tries,
                }),
                now,
            )?;
        }
        Ok(())
    })
}

/// Sends an arrival back: `wanted` keeps the wish to arrive, `returned`
/// drops it. A `proposed` thread is `active` again, and its agent gets a
/// note with the reason, without being woken.
fn give_back(
    store: &mut Store,
    arrival: &Arrival,
    thread: &Thread,
    state: &str,
    reason: &str,
    now: i64,
) -> Result<(), Failure> {
    store.write(|tx| {
        give_back_in(
            tx,
            &arrival.arrival_id,
            &arrival.state,
            &arrival.tip,
            thread,
            state,
            reason,
            now,
        )
        .map(|_| ())
    })
}

/// [`give_back`], in the caller's transaction, for an arrival that is
/// still in `from`. Returns whether it changed anything.
#[allow(clippy::too_many_arguments)]
fn give_back_in(
    tx: &Transaction<'_>,
    arrival_id: &str,
    from: &str,
    tip: &str,
    thread: &Thread,
    state: &str,
    reason: &str,
    now: i64,
) -> Result<bool, Failure> {
    let ended = (state == "returned").then_some(now);
    let changed = tx
        .execute(
            "UPDATE arrivals SET state = ?1, reason = ?2, ended_at = ?3
             WHERE arrival_id = ?4 AND state = ?5",
            params![state, reason, ended, arrival_id, from],
        )
        .map_err(db("send the arrival back"))?;
    if changed == 0 {
        return Ok(false);
    }
    back_to_active(tx, &thread.thread_id, now)?;
    let note_id = new_id();
    let text = format!(
        "[kiki note {note_id}] Your work at {} was sent back and is not arriving: {reason}.",
        crate::chain::short(tip)
    );
    crate::note::store_with_id(
        tx,
        &note_id,
        &thread.thread_id,
        "returned",
        &format!("{arrival_id}:{state}:{reason}"),
        &text,
        now,
    )?;
    event(
        tx,
        thread,
        "kiki",
        "arrival_returned",
        "silent",
        json!({ "arrival_id": arrival_id, "state": state, "reason": reason }),
        now,
    )?;
    Ok(true)
}

/// Approves the tip that waits for the owner. Approving the same tip
/// again does nothing more. Refuses with exit code 4 if nothing waits, or
/// if the tip changed since the gates judged it.
///
/// `shown` is the tip the person saw, as on the TUI's card. An approval
/// covers only that tip, so if the arrival now has another, nothing
/// changes (`docs/reference/book/10-interface/spec.md#approvals`).
pub fn approve(
    store: &mut Store,
    thread: &Thread,
    shown: Option<&str>,
    now: i64,
) -> Result<Arrival, Failure> {
    let arrival = open_of(store.reader(), &thread.thread_id)?.ok_or_else(|| not_waiting(thread))?;
    if let Some(shown) = shown {
        same_tip(thread, &arrival, shown)?;
    }
    if let Some(tip) = &thread.tip_commit
        && *tip != arrival.tip
    {
        return Err(Failure::new(
            4,
            "tip_changed",
            format!(
                "the tip of {} changed from {} to {}; its gates run again before you approve",
                thread.slug,
                crate::chain::short(&arrival.tip),
                crate::chain::short(tip)
            ),
        ));
    }
    if arrival.approved_tip.as_deref() == Some(arrival.tip.as_str()) {
        return Ok(arrival);
    }
    if arrival.state != "waiting_approval" {
        return Err(not_waiting(thread));
    }
    store.write(|tx| {
        tx.execute(
            "UPDATE arrivals SET state = 'ready', approved_tip = tip, approved_by = 'owner'
             WHERE arrival_id = ?1 AND state = 'waiting_approval' AND tip = ?2",
            params![arrival.arrival_id, arrival.tip],
        )
        .map_err(db("approve"))?;
        event(
            tx,
            thread,
            "owner",
            "approved",
            "silent",
            json!({ "arrival_id": arrival.arrival_id, "tip": arrival.tip }),
            now,
        )?;
        Ok(())
    })?;
    Ok(load(store, &arrival.arrival_id)?.unwrap_or(arrival))
}

/// Rejects the proposed work: the thread is `active` again, the wish to
/// arrive is dropped, and the reason reaches the agent with its next
/// prompt, without waking it.
///
/// `shown` is the tip the person saw, as for [`approve`].
pub fn reject(
    store: &mut Store,
    thread: &Thread,
    why: &str,
    shown: Option<&str>,
    now: i64,
) -> Result<Arrival, Failure> {
    let arrival = open_of(store.reader(), &thread.thread_id)?
        .filter(|arrival| arrival.state != "moving")
        .ok_or_else(|| not_waiting(thread))?;
    if let Some(shown) = shown {
        same_tip(thread, &arrival, shown)?;
    }
    give_back(
        store,
        &arrival,
        thread,
        "returned",
        &format!("the owner said no: {why}"),
        now,
    )?;
    Ok(arrival)
}

/// Refuses with exit code 4 if the arrival's tip is not the one the
/// person was shown.
fn same_tip(thread: &Thread, arrival: &Arrival, shown: &str) -> Result<(), Failure> {
    if arrival.tip == shown {
        return Ok(());
    }
    Err(Failure::new(
        4,
        "tip_changed",
        format!(
            "the tip of {} changed from {} to {} while you read it, so nothing was done",
            thread.slug,
            crate::chain::short(shown),
            crate::chain::short(&arrival.tip)
        ),
    ))
}

pub(crate) fn not_waiting(thread: &Thread) -> Failure {
    Failure::new(
        4,
        "not_waiting",
        format!("{} is not waiting for your approval", thread.slug),
    )
    .with_next(format!("kk status {}", thread.slug))
}

/// Makes a `proposed` thread `active` again.
fn back_to_active(tx: &Transaction<'_>, thread_id: &str, now: i64) -> Result<(), Failure> {
    tx.execute(
        "UPDATE threads SET lifecycle = 'active', touched_at = ?1
         WHERE thread_id = ?2 AND lifecycle = 'proposed'",
        params![now, thread_id],
    )
    .map_err(db("make the thread active again"))?;
    Ok(())
}

fn event(
    tx: &Transaction<'_>,
    thread: &Thread,
    actor: &str,
    kind: &str,
    level: &str,
    detail: Value,
    now: i64,
) -> Result<i64, Failure> {
    record_event(
        tx,
        &Event {
            at: now,
            repo_id: Some(&thread.repo_id),
            thread_id: Some(&thread.thread_id),
            actor,
            kind,
            level,
            detail,
        },
    )
}

pub(crate) fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
