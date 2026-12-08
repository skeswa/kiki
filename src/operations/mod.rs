//! The operations journal: runs each step of a many-step action, and
//! finishes or undoes it after a crash.
//!
//! Any `kk` may die between two lines, for example when the Mac loses
//! power. So an action with several steps, such as cleanup, first writes
//! its whole plan to the `operations` and `operation_steps` tables. Then,
//! for each step, it saves "started", does the step, and saves "done". Like
//! a recipe card with each line ticked off, the next cook can see where
//! the last one stopped. The rule is in
//! `docs/reference/book/02-invariants.md#one-recovery-path`, and the
//! details are in
//! `docs/reference/book/13-architecture/op-log-watcher.md#finishing-interrupted-work`.
//!
//! After a crash, a step marked "started" may or may not have happened. So
//! every step can answer one question by looking at the world: "did my
//! effect happen?" ([`Step::check`]).
//!
//! Each kind of operation has one point after which kiki only goes forward
//! ([`Point`]). [Catch-up](crate::catchup) undoes an interrupted operation
//! that has not reached it, and finishes one that has. No other code
//! finishes an interrupted action.
//!
//! Nobody owns an operation. Whoever holds its thread locks may run its
//! next step. Holding the lock also proves that nobody else is running it
//! right now, because a runner keeps the lock until it stops or waits.

use std::path::PathBuf;

use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::{Value, json};

use crate::failure::Failure;
use crate::outside::Outside;
use crate::store::{Event, Store, new_id, record_event};

pub mod locks;
pub mod steps;

use locks::{CATCH_UP_WAIT, Held, Locks, Taken};

/// A step that has begun this many times and still is not done makes its
/// operation `stuck`. Kiki then stops trying and asks for `kk repair`.
pub const MAX_TRIES: i64 = 3;

/// The reason of a step failure that means a harness may still run after
/// kiki tried to end it. It makes the operation `stuck` at once.
pub const HARNESS_ALIVE: &str = "harness_alive";

/// What every part of kiki needs to act: the outside programs, the state
/// folder, and the locks in it.
pub struct Context<'a> {
    pub outside: &'a Outside,
    pub state_dir: PathBuf,
    pub locks: Locks,
    /// The safe moment this caller stands at, if any: a hook at a batch or
    /// at `Stop`, or `kk sync`. Without one, an update's file steps wait
    /// until the records show an idle agent or no harness
    /// (`docs/reference/book/05-cascade.md#safe-moments`).
    moment: std::cell::Cell<Option<crate::update::moment::Moment>>,
}

impl<'a> Context<'a> {
    pub fn new(outside: &'a Outside, state_dir: PathBuf) -> Context<'a> {
        let locks = Locks::new(&state_dir);
        Context {
            outside,
            state_dir,
            locks,
            moment: std::cell::Cell::new(None),
        }
    }

    /// The safe moment this caller stands at, if any.
    pub fn moment(&self) -> Option<crate::update::moment::Moment> {
        self.moment.get()
    }

    /// Says which safe moment this caller stands at.
    pub fn set_moment(&self, moment: Option<crate::update::moment::Moment>) {
        self.moment.set(moment);
    }

    /// The time, from the clock that tests control.
    pub fn now(&self) -> i64 {
        self.outside.clock.now_ms()
    }

    /// A place where the test program may be told to die.
    pub fn stop(&self, point: &str) {
        self.outside.stops.reached(point);
    }
}

/// When an operation passes the point after which kiki only goes forward.
#[derive(Debug, Clone, Copy)]
pub enum Point {
    /// Once this step has begun. Cleanup works this way: once the rename
    /// into the trash begins, kiki finishes the cleanup.
    StepStarted(&'static str),
    /// Once this step is done. Create works this way: it is undone until
    /// the agent's session-start hook has reported in.
    StepDone(&'static str),
}

/// One kind of operation, such as `cleanup`. The module that owns the
/// action defines it, and [`kind`] lists them all.
pub trait OperationKind: Sync {
    /// The name saved in `operations.kind`.
    fn name(&self) -> &'static str;
    /// Every step, in order.
    fn steps(&self) -> &'static [&'static str];
    /// When kiki stops undoing and only goes forward.
    fn point(&self) -> Point;
    /// The code for one step, by name.
    fn step(&self, name: &str) -> Option<&'static dyn Step>;
    /// The threads whose locks the operation needs. Most need only their
    /// own; a fold also needs the parent's.
    fn threads(&self, op: &OperationRow) -> Vec<String> {
        vec![op.thread_id.clone()]
    }
    /// Saves what the finished operation means, such as a thread that is
    /// now `closed`, in the transaction that marks it done.
    fn finish(&self, tx: &Transaction<'_>, op: &OperationRow, now: i64) -> Result<(), Failure>;
    /// The same, for an operation that was undone.
    fn undone(&self, tx: &Transaction<'_>, op: &OperationRow, now: i64) -> Result<(), Failure>;
    /// Inside the transaction that would mark `step` as started: a reason
    /// not to start it, which undoes the operation if it is still before
    /// its point. One write then settles a race, such as an update and a
    /// prompt that both want the folder.
    fn may_start(
        &self,
        _tx: &Transaction<'_>,
        _op: &OperationRow,
        _step: &str,
        _now: i64,
    ) -> Result<Option<String>, Failure> {
        Ok(None)
    }
    /// After a crash, past the point: a reason for catch-up to leave the
    /// rest for later, such as an update whose next steps change files
    /// and must wait for a safe moment.
    fn holds_back(
        &self,
        _cx: &Context<'_>,
        _store: &mut Store,
        _op: &OperationRow,
    ) -> Result<Option<String>, Failure> {
        Ok(None)
    }
}

/// One kind of step, such as "forget a workspace".
///
/// Every method must be safe to repeat, because a crash can happen
/// anywhere: before the step, during it, or after it but before its
/// result is saved.
pub trait Step: Sync {
    /// Whether the step runs jj commands that change the repo, and so
    /// needs the repo lock.
    fn needs_repo_lock(&self) -> bool {
        true
    }
    /// What is true before the step runs, saved with "started". The
    /// check after a crash compares the world with it.
    fn before(&self, _cx: &Context<'_>, _op: &OperationRow) -> Result<Value, Failure> {
        Ok(json!({}))
    }
    /// Does the step, and returns its result.
    ///
    /// `locks` are the held lock files, for a jj command that changes
    /// something ([`crate::outside::Jj::run`]).
    fn run(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        before: &Value,
        locks: &[std::os::fd::RawFd],
    ) -> Result<Value, Failure>;
    /// After a crash: if the step's effect already happened, returns its
    /// result. Returns `None` if the step must run again.
    fn check(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        before: &Value,
    ) -> Result<Option<Value>, Failure>;
    /// Reverses the step, whether or not it fully happened.
    fn undo(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        before: &Value,
        locks: &[std::os::fd::RawFd],
    ) -> Result<(), Failure>;
}

/// Every kind of operation this build knows.
pub fn kind(name: &str) -> Option<&'static dyn OperationKind> {
    match name {
        "arrive" => Some(&crate::arrive::fold::FOLD),
        // Saved as `check` because the book's list has no landing kind
        // (`crate::arrive::landing::LandingTest`).
        "check" => Some(&crate::arrive::landing::LANDING_TEST),
        "cleanup" => Some(&crate::cleanup::CLEANUP),
        "create" => Some(&crate::thread::create::CREATE),
        "trash_restore" => Some(&crate::cleanup::restore::RESTORE),
        "reopen" => Some(&crate::thread::reopen::REOPEN),
        "restart" => Some(&crate::thread::restart::RESTART),
        "repair" => Some(&crate::thread::repair::REPAIR),
        "update" => Some(&crate::update::UPDATE),
        _ => None,
    }
}

/// The kind of one saved operation. Two kinds share a name the book gives
/// them, and the plan's `what` tells them apart: a landing test is saved
/// as `check`, and the push for a pull request as `arrive`, like a fold.
pub fn kind_of(op: &OperationRow) -> Option<&'static dyn OperationKind> {
    if op.kind == "arrive" && op.plan["what"] == crate::arrive::pull_request::WHAT {
        return Some(&crate::arrive::pull_request::PUSH_FOR_PR);
    }
    kind(&op.kind)
}

/// The stop points that a crash test can name for one kind of operation.
/// The testing chapter asks for this list: "The test reads kiki's own list of steps,
/// so none is left out" (`docs/reference/book/14-testing.md#crash-tests`).
///
/// Going forward, each step has `<kind>.<step>:before` (saved as started,
/// not yet run) and `<kind>.<step>:after` (ran, result not saved), and the
/// operation has `<kind>.finish:before`.
pub fn forward_stop_points(kind: &dyn OperationKind) -> Vec<String> {
    let mut points: Vec<String> = kind
        .steps()
        .iter()
        .flat_map(|step| {
            [
                format!("{}.{step}:before", kind.name()),
                format!("{}.{step}:after", kind.name()),
            ]
        })
        .collect();
    points.push(format!("{}.finish:before", kind.name()));
    points
}

/// The stop points while undoing: `<kind>.<step>.undo:before` and
/// `<kind>.<step>.undo:after` for each step, and `<kind>.undone:before`.
pub fn undo_stop_points(kind: &dyn OperationKind) -> Vec<String> {
    let mut points: Vec<String> = kind
        .steps()
        .iter()
        .flat_map(|step| {
            [
                format!("{}.{step}.undo:before", kind.name()),
                format!("{}.{step}.undo:after", kind.name()),
            ]
        })
        .collect();
    points.push(format!("{}.undone:before", kind.name()));
    points
}

/// One row of `operations`, with its repo's main folder.
#[derive(Debug, Clone)]
pub struct OperationRow {
    pub operation_id: String,
    pub repo_id: String,
    /// The repo's main folder, where jj commands that need no workspace run.
    pub root_path: PathBuf,
    pub thread_id: String,
    pub kind: String,
    pub state: String,
    pub actor: String,
    /// Everything the steps need, so any caller can continue.
    pub plan: Value,
    pub deadline: Option<i64>,
}

/// One row of `operation_steps`.
#[derive(Debug, Clone)]
pub struct StepRow {
    pub position: i64,
    pub kind: String,
    pub state: String,
    pub tries: i64,
    pub before: Option<Value>,
}

/// Writes a new operation and its planned steps, in the caller's
/// transaction, and returns its id. Nothing has happened yet; run it with
/// [`drive`].
pub fn begin(
    tx: &Transaction<'_>,
    kind: &dyn OperationKind,
    repo_id: &str,
    thread_id: &str,
    actor: &str,
    plan: &Value,
    now: i64,
) -> Result<String, Failure> {
    let operation_id = new_id();
    tx.execute(
        "INSERT INTO operations
           (operation_id, repo_id, thread_id, kind, state, actor, plan, created_at)
         VALUES (?1, ?2, ?3, ?4, 'running', ?5, ?6, ?7)",
        params![
            operation_id,
            repo_id,
            thread_id,
            kind.name(),
            actor,
            plan.to_string(),
            now
        ],
    )
    .map_err(db("start an operation"))?;
    for (position, step) in kind.steps().iter().enumerate() {
        tx.execute(
            "INSERT INTO operation_steps (operation_id, position, kind, state)
             VALUES (?1, ?2, ?3, 'planned')",
            params![operation_id, position as i64, step],
        )
        .map_err(db("plan a step"))?;
    }
    record_event(
        tx,
        &Event {
            at: now,
            repo_id: Some(repo_id),
            thread_id: Some(thread_id),
            actor,
            kind: "operation_started",
            level: "silent",
            detail: json!({ "operation_id": operation_id, "kind": kind.name() }),
        },
    )?;
    Ok(operation_id)
}

/// Who is running an operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The command that began it, going step by step.
    Live,
    /// Catch-up, which found it interrupted.
    Recover,
}

/// Where an operation stands after [`drive`] returns.
#[derive(Debug)]
pub enum Outcome {
    Done,
    Undone,
    /// It failed in a way kiki will not retry. `kk repair` lists it.
    Stuck,
    /// It waits for a deadline, and holds no lock meanwhile.
    Waiting,
    /// The repo lock was busy. The next caller goes on.
    Busy,
    /// A step failed. The next catch-up tries again.
    Failed(Failure),
}

/// Runs an operation forward, or undoes it, until it ends, waits, or a
/// step fails. The caller holds the operation's thread locks in `held`.
pub fn drive(
    cx: &Context<'_>,
    store: &mut Store,
    operation_id: &str,
    held: &mut Held,
    mode: Mode,
) -> Result<Outcome, Failure> {
    let mut asked = false;
    loop {
        let Some((op, steps)) = load(store, operation_id)? else {
            return Err(Failure::failed(
                "operation_missing",
                format!("operation {operation_id} is not in the journal"),
            ));
        };
        match op.state.as_str() {
            "done" => return Ok(Outcome::Done),
            "undone" => return Ok(Outcome::Undone),
            "stuck" => return Ok(Outcome::Stuck),
            _ => {}
        }
        // A deadline still to come means someone is waiting on this
        // operation, such as `kk new` waiting for its agent to report in.
        // Catch-up leaves it to them until then. The command that began it
        // goes on.
        if mode == Mode::Recover && op.deadline.is_some_and(|deadline| deadline > cx.now()) {
            return Ok(Outcome::Waiting);
        }
        let Some(kind) = kind_of(&op) else {
            stick(
                cx,
                store,
                &op,
                None,
                &format!("this kk does not know operations of kind {:?}", op.kind),
            )?;
            continue;
        };
        if op.state == "undoing" {
            if let Some(outcome) = undo_next(cx, store, kind, &op, &steps, held)? {
                return Ok(outcome);
            }
            continue;
        }

        if mode == Mode::Recover && !past_point(kind, &steps) {
            // The point itself may have begun before the crash, and may
            // have happened. Ask the world first, so an agent that did
            // report in is not undone.
            if confirm_point(cx, store, kind, &op, &steps)? {
                continue;
            }
            // Interrupted before the point: undo, as the book's
            // "Forward or back" table says.
            set_state(cx, store, &op, "running", "undoing", None)?;
            continue;
        }
        // Asked once: the steps that follow change the very things the
        // question looks at, such as the files of an update.
        if mode == Mode::Recover && !asked {
            asked = true;
            if kind.holds_back(cx, store, &op)?.is_some() {
                return Ok(Outcome::Waiting);
            }
        }

        let next = steps
            .iter()
            .find(|step| step.state == "started")
            .or_else(|| steps.iter().find(|step| step.state == "planned"));
        let Some(step_row) = next else {
            finish(cx, store, kind, &op)?;
            continue;
        };
        if let Some(outcome) = run_step(cx, store, kind, &op, &steps, step_row, held)? {
            return Ok(outcome);
        }
    }
}

/// Whether the operation has reached the point after which it only goes
/// forward.
fn past_point(kind: &dyn OperationKind, steps: &[StepRow]) -> bool {
    let (name, states): (&str, &[&str]) = match kind.point() {
        Point::StepStarted(name) => (name, &["started", "done"]),
        Point::StepDone(name) => (name, &["done"]),
    };
    steps
        .iter()
        .any(|step| step.kind == name && states.contains(&step.state.as_str()))
}

/// For an operation whose point is a step being done
/// ([`Point::StepDone`]): if that step began and its effect happened,
/// marks it done and returns true. Then the operation is past its point
/// and goes forward.
fn confirm_point(
    cx: &Context<'_>,
    store: &mut Store,
    kind: &dyn OperationKind,
    op: &OperationRow,
    steps: &[StepRow],
) -> Result<bool, Failure> {
    let Point::StepDone(name) = kind.point() else {
        return Ok(false);
    };
    let Some(row) = steps
        .iter()
        .find(|step| step.kind == name && step.state == "started")
    else {
        return Ok(false);
    };
    let Some(step) = kind.step(&row.kind) else {
        return Ok(false);
    };
    let before = row.before.clone().unwrap_or_else(|| json!({}));
    match step.check(cx, op, &before) {
        Ok(Some(result)) => {
            mark_done(store, op, row, &result)?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// Runs one step forward: saves "started", does it, saves "done". A step
/// already marked "started" was interrupted, so it first asks the world
/// whether its effect happened. Returns `None` to go on to the next step.
fn run_step(
    cx: &Context<'_>,
    store: &mut Store,
    kind: &dyn OperationKind,
    op: &OperationRow,
    steps: &[StepRow],
    row: &StepRow,
    held: &mut Held,
) -> Result<Option<Outcome>, Failure> {
    let Some(step) = kind.step(&row.kind) else {
        stick(
            cx,
            store,
            op,
            Some(row),
            &format!("this kk does not know the step {:?}", row.kind),
        )?;
        return Ok(None);
    };
    if step.needs_repo_lock() {
        match held.repo(&op.repo_id, CATCH_UP_WAIT) {
            Ok(()) => {}
            Err(Taken::Busy) => return Ok(Some(Outcome::Busy)),
            Err(Taken::Failed(failure)) => return Err(failure),
        }
    }
    let outcome = run_step_locked(cx, store, kind, step, op, steps, row, held);
    held.release_repo();
    outcome
}

#[allow(clippy::too_many_arguments)]
fn run_step_locked(
    cx: &Context<'_>,
    store: &mut Store,
    kind: &dyn OperationKind,
    step: &dyn Step,
    op: &OperationRow,
    steps: &[StepRow],
    row: &StepRow,
    held: &Held,
) -> Result<Option<Outcome>, Failure> {
    if row.state == "started" {
        let before = row.before.clone().unwrap_or_else(|| json!({}));
        match step.check(cx, op, &before) {
            Ok(Some(result)) => {
                mark_done(store, op, row, &result)?;
                return Ok(None);
            }
            Ok(None) => {}
            Err(failure) => {
                return step_failed(cx, store, kind, op, steps, row, row.tries, failure);
            }
        }
    }
    if row.tries >= MAX_TRIES {
        let message = format!(
            "the step {} began {} times and never finished",
            row.kind, row.tries
        );
        stick(cx, store, op, Some(row), &message)?;
        return Ok(None);
    }

    let before = match &row.before {
        Some(before) => before.clone(),
        None => match step.before(cx, op) {
            Ok(before) => before,
            Err(failure) => {
                return step_failed(cx, store, kind, op, steps, row, row.tries, failure);
            }
        },
    };
    let now = cx.now();
    let started = store.write(|tx| {
        if let Some(why) = kind.may_start(tx, op, &row.kind, now)? {
            return Ok(Err(why));
        }
        tx.execute(
            "UPDATE operation_steps SET state = 'started', tries = tries + 1, before = ?1
             WHERE operation_id = ?2 AND position = ?3 AND state = ?4",
            params![before.to_string(), op.operation_id, row.position, row.state],
        )
        .map(Ok)
        .map_err(db("start a step"))
    })?;
    let started = match started {
        Ok(count) => count,
        Err(why) => {
            let failure = Failure::new(4, "not_started", why);
            return step_failed(cx, store, kind, op, steps, row, row.tries, failure);
        }
    };
    if started == 0 {
        // Someone else moved this step first. Read again.
        return Ok(None);
    }
    let point = format!("{}.{}", op.kind, row.kind);
    cx.stop(&format!("{point}:before"));
    match step.run(cx, op, &before, &held.fds()) {
        Ok(result) => {
            cx.stop(&format!("{point}:after"));
            mark_done(store, op, row, &result)?;
            Ok(None)
        }
        Err(failure) => step_failed(cx, store, kind, op, steps, row, row.tries + 1, failure),
    }
}

/// Records a failed step. Before the point, an error undoes the operation.
/// After it, the next catch-up tries again, until the step has begun
/// [`MAX_TRIES`] times.
#[allow(clippy::too_many_arguments)]
fn step_failed(
    cx: &Context<'_>,
    store: &mut Store,
    kind: &dyn OperationKind,
    op: &OperationRow,
    steps: &[StepRow],
    row: &StepRow,
    tries: i64,
    failure: Failure,
) -> Result<Option<Outcome>, Failure> {
    let message = format!("step {} failed: {}", row.kind, failure.message);
    // A harness that may still run makes the operation stuck at once,
    // whatever its point: undoing could move files under it, and trying
    // again would signal a process kiki cannot name
    // (`docs/reference/book/13-architecture/terminal-runtime.md#ending-a-terminal`).
    if failure.reason == HARNESS_ALIVE {
        stick(cx, store, op, Some(row), &message)?;
        return Ok(Some(Outcome::Stuck));
    }
    // The point counts as reached if this step is the point and has begun.
    let reached = past_point(kind, steps)
        || matches!(kind.point(), Point::StepStarted(name) if name == row.kind && tries > 0);
    if !reached {
        set_state(cx, store, op, "running", "undoing", Some(&message))?;
        return Ok(None);
    }
    if tries >= MAX_TRIES {
        stick(cx, store, op, Some(row), &message)?;
        return Ok(Some(Outcome::Stuck));
    }
    store.write(|tx| {
        tx.execute(
            "UPDATE operations SET error = ?1 WHERE operation_id = ?2",
            params![message, op.operation_id],
        )
        .map_err(db("record an error"))
    })?;
    Ok(Some(Outcome::Failed(failure)))
}

/// Undoes the newest step that began. When none is left, marks the
/// operation undone. Returns `None` to go on.
fn undo_next(
    cx: &Context<'_>,
    store: &mut Store,
    kind: &dyn OperationKind,
    op: &OperationRow,
    steps: &[StepRow],
    held: &mut Held,
) -> Result<Option<Outcome>, Failure> {
    let Some(row) = steps
        .iter()
        .rev()
        .find(|step| step.state == "started" || step.state == "done")
    else {
        cx.stop(&format!("{}.undone:before", op.kind));
        let now = cx.now();
        store.write(|tx| {
            let changed = tx
                .execute(
                    "UPDATE operations SET state = 'undone', ended_at = ?1
                     WHERE operation_id = ?2 AND state = 'undoing'",
                    params![now, op.operation_id],
                )
                .map_err(db("mark an operation undone"))?;
            if changed == 1 {
                kind.undone(tx, op, now)?;
                event(tx, op, now, "operation_undone", "silent", json!({}))?;
            }
            Ok(())
        })?;
        return Ok(None);
    };
    let Some(step) = kind.step(&row.kind) else {
        stick(
            cx,
            store,
            op,
            Some(row),
            &format!("this kk does not know the step {:?}", row.kind),
        )?;
        return Ok(None);
    };
    if row.tries >= MAX_TRIES {
        let message = format!(
            "undoing the step {} began {} times and never finished",
            row.kind, row.tries
        );
        stick(cx, store, op, Some(row), &message)?;
        return Ok(None);
    }
    if step.needs_repo_lock() {
        match held.repo(&op.repo_id, CATCH_UP_WAIT) {
            Ok(()) => {}
            Err(Taken::Busy) => return Ok(Some(Outcome::Busy)),
            Err(Taken::Failed(failure)) => return Err(failure),
        }
    }
    let outcome = (|| {
        let counted = store.write(|tx| {
            tx.execute(
                "UPDATE operation_steps SET tries = tries + 1
                 WHERE operation_id = ?1 AND position = ?2 AND state = ?3",
                params![op.operation_id, row.position, row.state],
            )
            .map_err(db("count an undo"))
        })?;
        if counted == 0 {
            return Ok(None);
        }
        let point = format!("{}.{}.undo", op.kind, row.kind);
        cx.stop(&format!("{point}:before"));
        let before = row.before.clone().unwrap_or_else(|| json!({}));
        if let Err(failure) = step.undo(cx, op, &before, &held.fds()) {
            let message = format!("undoing step {} failed: {}", row.kind, failure.message);
            if row.tries + 1 >= MAX_TRIES || failure.reason == HARNESS_ALIVE {
                stick(cx, store, op, Some(row), &message)?;
                return Ok(Some(Outcome::Stuck));
            }
            store.write(|tx| {
                tx.execute(
                    "UPDATE operations SET error = ?1 WHERE operation_id = ?2",
                    params![message, op.operation_id],
                )
                .map_err(db("record an error"))
            })?;
            return Ok(Some(Outcome::Failed(failure)));
        }
        cx.stop(&format!("{point}:after"));
        store.write(|tx| {
            tx.execute(
                "UPDATE operation_steps SET state = 'undone'
                 WHERE operation_id = ?1 AND position = ?2 AND state = ?3",
                params![op.operation_id, row.position, row.state],
            )
            .map_err(db("mark a step undone"))
        })?;
        Ok(None)
    })();
    held.release_repo();
    outcome
}

fn mark_done(
    store: &mut Store,
    op: &OperationRow,
    row: &StepRow,
    result: &Value,
) -> Result<(), Failure> {
    store.write(|tx| {
        tx.execute(
            "UPDATE operation_steps SET state = 'done', result = ?1
             WHERE operation_id = ?2 AND position = ?3 AND state = 'started'",
            params![result.to_string(), op.operation_id, row.position],
        )
        .map_err(db("finish a step"))
    })?;
    Ok(())
}

/// Marks the operation done, with what it means, in one transaction.
fn finish(
    cx: &Context<'_>,
    store: &mut Store,
    kind: &dyn OperationKind,
    op: &OperationRow,
) -> Result<(), Failure> {
    cx.stop(&format!("{}.finish:before", op.kind));
    let now = cx.now();
    store.write(|tx| {
        let changed = tx
            .execute(
                "UPDATE operations SET state = 'done', ended_at = ?1, error = NULL
                 WHERE operation_id = ?2 AND state = 'running'",
                params![now, op.operation_id],
            )
            .map_err(db("finish an operation"))?;
        if changed == 1 {
            kind.finish(tx, op, now)?;
            event(tx, op, now, "operation_done", "silent", json!({}))?;
        }
        Ok(())
    })
}

/// Moves the operation from one state to another, if no one else did
/// first.
fn set_state(
    cx: &Context<'_>,
    store: &mut Store,
    op: &OperationRow,
    from: &str,
    to: &str,
    error: Option<&str>,
) -> Result<(), Failure> {
    let now = cx.now();
    store.write(|tx| {
        let changed = tx
            .execute(
                "UPDATE operations SET state = ?1, error = coalesce(?2, error)
                 WHERE operation_id = ?3 AND state = ?4",
                params![to, error, op.operation_id, from],
            )
            .map_err(db("change an operation's state"))?;
        if changed == 1 && to == "undoing" {
            // Undoing a step gets its own MAX_TRIES. Without this, a step
            // that went forward once and then had one undo cut short by a
            // crash would count 3 tries and make the operation stuck.
            tx.execute(
                "UPDATE operation_steps SET tries = 0 WHERE operation_id = ?1",
                [&op.operation_id],
            )
            .map_err(db("start counting undo tries"))?;
            event(
                tx,
                op,
                now,
                "operation_undoing",
                "silent",
                json!({ "error": error }),
            )?;
        }
        Ok(())
    })
}

/// Marks the operation `stuck`, and raises the `operation_stuck` attention
/// event (`docs/reference/book/12-observability.md#attention-events`).
fn stick(
    cx: &Context<'_>,
    store: &mut Store,
    op: &OperationRow,
    row: Option<&StepRow>,
    message: &str,
) -> Result<(), Failure> {
    let now = cx.now();
    store.write(|tx| {
        let changed = tx
            .execute(
                "UPDATE operations SET state = 'stuck', error = ?1
                 WHERE operation_id = ?2 AND state IN ('running','undoing')",
                params![message, op.operation_id],
            )
            .map_err(db("mark an operation stuck"))?;
        if changed == 1 {
            event(
                tx,
                op,
                now,
                "operation_stuck",
                "loud",
                json!({ "step": row.map(|row| &row.kind), "error": message }),
            )?;
        }
        Ok(())
    })
}

fn event(
    tx: &Transaction<'_>,
    op: &OperationRow,
    now: i64,
    kind: &str,
    level: &str,
    mut detail: Value,
) -> Result<i64, Failure> {
    detail["operation_id"] = json!(op.operation_id);
    detail["kind"] = json!(op.kind);
    record_event(
        tx,
        &Event {
            at: now,
            repo_id: Some(&op.repo_id),
            thread_id: Some(&op.thread_id),
            actor: "kiki",
            kind,
            level,
            detail,
        },
    )
}

/// Reads an operation and its steps, in order.
pub fn load(
    store: &Store,
    operation_id: &str,
) -> Result<Option<(OperationRow, Vec<StepRow>)>, Failure> {
    let conn = store.reader();
    let op = conn
        .query_row(
            "SELECT o.operation_id, o.repo_id, r.root_path, o.thread_id, o.kind, o.state,
                    o.actor, o.plan, o.deadline
             FROM operations o JOIN repos r USING (repo_id)
             WHERE o.operation_id = ?1",
            [operation_id],
            |row| {
                Ok(OperationRow {
                    operation_id: row.get(0)?,
                    repo_id: row.get(1)?,
                    root_path: PathBuf::from(row.get::<_, String>(2)?),
                    thread_id: row.get(3)?,
                    kind: row.get(4)?,
                    state: row.get(5)?,
                    actor: row.get(6)?,
                    plan: serde_json::from_str(&row.get::<_, String>(7)?).unwrap_or(Value::Null),
                    deadline: row.get(8)?,
                })
            },
        )
        .optional()
        .map_err(db("read an operation"))?;
    let Some(op) = op else {
        return Ok(None);
    };
    let mut statement = conn
        .prepare(
            "SELECT position, kind, state, tries, before FROM operation_steps
             WHERE operation_id = ?1 ORDER BY position",
        )
        .map_err(db("read the steps"))?;
    let steps = statement
        .query_map([operation_id], |row| {
            Ok(StepRow {
                position: row.get(0)?,
                kind: row.get(1)?,
                state: row.get(2)?,
                tries: row.get(3)?,
                before: row
                    .get::<_, Option<String>>(4)?
                    .and_then(|text| serde_json::from_str(&text).ok()),
            })
        })
        .map_err(db("read the steps"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(db("read the steps"))?;
    Ok(Some((op, steps)))
}

/// Which interrupted operations a caller of catch-up may take on.
#[derive(Debug, Clone)]
pub enum Within {
    /// A hook: its own thread's.
    Thread(String),
    /// A command: every thread's in these repos.
    Repos(Vec<String>),
    /// The watcher: every thread's.
    Everywhere,
}

/// What [`recover`] could not do. Neither stops the rest.
#[derive(Debug, Default)]
pub struct Recovered {
    /// Threads skipped because another program held a lock.
    pub busy: Vec<String>,
    /// Operations whose step failed, with the reason. The next catch-up
    /// tries again.
    pub failed: Vec<(String, String)>,
    /// Operations that became `stuck` just now, with the reason.
    pub stuck: Vec<(String, String)>,
}

/// Finishes or undoes every interrupted operation `within` reach.
///
/// An operation that waits for a deadline still to come is not
/// interrupted. A `stuck` one waits for `kk repair`. For the rest, kiki
/// tries each thread lock for 200 ms. If one is busy, someone is running
/// the operation now, or it is in their way; kiki skips that thread.
pub fn recover(cx: &Context<'_>, store: &mut Store, within: &Within) -> Result<Recovered, Failure> {
    let now = cx.now();
    let mut found: Vec<String> = Vec::new();
    {
        let conn = store.reader();
        let mut statement = conn
            .prepare(
                "SELECT operation_id, thread_id, repo_id FROM operations
                 WHERE state IN ('running','undoing') AND (deadline IS NULL OR deadline <= ?1)
                 ORDER BY operation_id",
            )
            .map_err(db("find interrupted operations"))?;
        let rows = statement
            .query_map([now], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(db("find interrupted operations"))?;
        for row in rows {
            let (operation_id, thread_id, repo_id) =
                row.map_err(db("find interrupted operations"))?;
            let wanted = match within {
                Within::Thread(id) => *id == thread_id,
                Within::Repos(ids) => ids.contains(&repo_id),
                Within::Everywhere => true,
            };
            if wanted {
                found.push(operation_id);
            }
        }
    }

    let mut report = Recovered::default();
    for operation_id in found {
        let Some((op, _)) = load(store, &operation_id)? else {
            continue;
        };
        let threads = match kind_of(&op) {
            Some(kind) => kind.threads(&op),
            None => vec![op.thread_id.clone()],
        };
        let mut ordered: Vec<(usize, String)> = threads
            .into_iter()
            .map(|id| Ok((depth(store, &id)?, id)))
            .collect::<Result<_, Failure>>()?;
        ordered.sort();
        let mut held = Held::new(&cx.locks);
        let mut busy = None;
        for (depth, id) in &ordered {
            match held.thread(id, *depth, CATCH_UP_WAIT) {
                Ok(()) => {}
                Err(Taken::Busy) => {
                    busy = Some(id.clone());
                    break;
                }
                Err(Taken::Failed(failure)) => return Err(failure),
            }
        }
        if let Some(id) = busy {
            report.busy.push(id);
            continue;
        }
        match drive(cx, store, &operation_id, &mut held, Mode::Recover)? {
            Outcome::Busy => report.busy.push(op.thread_id.clone()),
            Outcome::Failed(failure) => report.failed.push((operation_id.clone(), failure.message)),
            Outcome::Stuck => {
                let error: Option<String> = store
                    .reader()
                    .query_row(
                        "SELECT error FROM operations WHERE operation_id = ?1",
                        [&operation_id],
                        |row| row.get(0),
                    )
                    .map_err(db("read an operation's error"))?;
                report
                    .stuck
                    .push((operation_id.clone(), error.unwrap_or_default()));
            }
            Outcome::Done | Outcome::Undone | Outcome::Waiting => {}
        }
    }
    Ok(report)
}

/// How many ancestors a thread has: 0 for a root thread. Thread locks are
/// taken from the smallest depth up.
pub fn depth(store: &Store, thread_id: &str) -> Result<usize, Failure> {
    let conn = store.reader();
    let mut depth = 0;
    let mut current = thread_id.to_string();
    loop {
        let parent: Option<String> = conn
            .query_row(
                "SELECT parent_id FROM threads WHERE thread_id = ?1",
                [&current],
                |row| row.get(0),
            )
            .optional()
            .map_err(db("read a thread's parent"))?
            .flatten();
        match parent {
            // The schema allows no thread to be its own parent, but a
            // longer loop is only prevented by kiki's code, so stop at a
            // depth no real tree reaches.
            Some(parent) if depth < 1000 => {
                depth += 1;
                current = parent;
            }
            _ => return Ok(depth),
        }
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
