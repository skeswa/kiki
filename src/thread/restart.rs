//! Restarting an agent: `kk restart`. See
//! `docs/reference/book/03-threads.md#restarting-an-agent`.
//!
//! The steps, in the operations journal:
//!
//! 1. `end_old_agent`: end the old harness and its terminal, if it still
//!    runs. Other terminals of the thread stay open.
//! 2. `start_agent`: launch a new attempt that resumes the newest
//!    conversation, under the same account or the one named.
//! 3. `session_started`: wait until the agent reports in.
//!
//! If the agent does not report in, the operation is undone. An ended
//! agent stays ended, so the thread shows `stopped`, and the event names
//! why. Kiki never starts a new conversation in its place.
//!
//! Applying a waiting base update before the start comes with base
//! updates, in Stage 2 of `docs/reference/book/15-build-sequencing.md`.

use std::os::fd::RawFd;
use std::path::Path;

use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::{Value, json};

use super::create::{self, SessionStarted, StartAgent};
use super::{ending, rex_server, view, which};
use crate::config;
use crate::failure::Failure;
use crate::operations::locks::Held;
use crate::operations::{self, Context, Mode, OperationKind, OperationRow, Outcome, Point, Step};
use crate::store::{Event, Store, record_event};

/// The restart operation.
pub struct Restart;

pub static RESTART: Restart = Restart;

const STEPS: &[&str] = &["end_old_agent", "start_agent", "session_started"];

/// What one restart did.
#[derive(Debug, Clone)]
pub struct Restarted {
    pub thread_id: String,
    pub name: String,
    pub account: String,
    pub warnings: Vec<String>,
}

/// Restarts one thread's agent, as `kk restart <thread>` does.
pub fn restart(
    cx: &Context<'_>,
    store: &mut Store,
    cwd: &Path,
    word: Option<&str>,
    account: Option<&str>,
    over_limit: bool,
) -> Result<Restarted, Failure> {
    let thread_id = which::one(store, word, cwd, "kk restart")?;
    crate::caller::require_owner_flag(over_limit, "--over-limit")?;
    crate::caller::require_descendant(store, &thread_id, "kk restart")?;
    check(cx, store, &thread_id, over_limit)?;
    one(cx, store, &thread_id, account, over_limit, Why::Asked)
}

/// Why a restart runs.
#[derive(Debug, Clone, Copy)]
enum Why<'a> {
    /// Someone ran `kk restart`.
    Asked,
    /// A wake that its harness's own route could not deliver, or a
    /// handoff to another account after a usage limit. The new run
    /// resumes the conversation with the wake's message
    /// (`13-architecture/harness-adapter.md#the-fallback`).
    Wake {
        wake_id: &'a str,
        /// `wake` or `handoff`.
        reason: &'static str,
        /// The account the old run used.
        from: &'a str,
        idle: Idle,
    },
}

/// Restarts a thread's agent for a wake: ends the idle harness and resumes
/// the same conversation with the wake's message as its prompt. The
/// caller has checked that the agent is idle. A handoff names the new
/// `account`. Like any restart, the steps are in the journal, so a crash
/// cannot start two agents.
#[allow(clippy::too_many_arguments)]
pub fn for_wake(
    cx: &Context<'_>,
    store: &mut Store,
    thread_id: &str,
    wake_id: &str,
    reason: &'static str,
    account: Option<&str>,
    from: &str,
    idle: Idle,
) -> Result<Restarted, Failure> {
    one(
        cx,
        store,
        thread_id,
        account,
        false,
        Why::Wake {
            wake_id,
            reason,
            from,
            idle,
        },
    )
}

/// What a wake's restart may take for an idle agent, besides an agent
/// whose turn ended (`13-architecture/harness-adapter.md#the-fallback`).
#[derive(Debug, Clone, Copy, Default)]
pub struct Idle {
    /// A turn that a usage limit ended, for a handoff.
    pub after_limit: bool,
    /// A `working` mark that only the wake's own route set.
    pub woken: bool,
}

/// The words a restart for a wake ends with when the agent started a turn
/// before its harness was ended. [`passing`] looks for them.
const STARTED_A_TURN: &str = "its agent started a turn, so the restart for a wake waits";

/// Whether a restart for a wake failed only for now: a lock or another
/// operation was busy, or the agent was not idle when kiki looked again.
/// Nothing was ended, so the wake may wait and try again.
pub fn passing(failure: &Failure) -> bool {
    matches!(
        failure.reason,
        "lock_busy" | "repo_lock_busy" | "operation_running" | "not_idle"
    ) || failure.message.contains(STARTED_A_TURN)
}

/// What `kk restart --all` did: those restarted, those left at the cap,
/// and those that failed, with why.
#[derive(Debug, Clone, Default)]
pub struct All {
    pub restarted: Vec<Restarted>,
    pub left: Vec<String>,
    pub failed: Vec<(String, String)>,
}

/// Restarts every thread whose agent is stopped or crashed, oldest first,
/// until the cap is reached.
pub fn restart_all(
    cx: &Context<'_>,
    store: &mut Store,
    account: Option<&str>,
    over_limit: bool,
) -> Result<All, Failure> {
    crate::caller::require_owner("kk restart --all")?;
    let candidates: Vec<(String, String)> = {
        let conn = store.reader();
        let mut statement = conn
            .prepare(
                "SELECT t.thread_id, t.slug FROM threads t
                 JOIN repos r ON r.repo_id = t.repo_id AND r.unregistered_at IS NULL
                 WHERE t.lifecycle IN ('active','proposed','arrived')
                   AND EXISTS (SELECT 1 FROM sessions s WHERE s.thread_id = t.thread_id
                     AND s.harness_session_id IS NOT NULL)
                   AND NOT EXISTS (SELECT 1 FROM sessions s WHERE s.thread_id = t.thread_id
                     AND s.state IN ('planned','claimed','running'))
                 ORDER BY t.created_at, t.thread_id",
            )
            .map_err(db("list stopped agents"))?;
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(db("list stopped agents"))?
            .collect::<Result<_, _>>()
            .map_err(db("list stopped agents"))?
    };
    let mut all = All::default();
    for (thread_id, name) in candidates {
        match check(cx, store, &thread_id, over_limit) {
            Ok(()) => {}
            Err(failure) if failure.reason == "agent_cap" => {
                all.left.push(name);
                continue;
            }
            Err(failure) => {
                all.failed.push((name, failure.message));
                continue;
            }
        }
        match one(cx, store, &thread_id, account, over_limit, Why::Asked) {
            Ok(done) => all.restarted.push(done),
            Err(failure) => all.failed.push((name, failure.message)),
        }
    }
    Ok(all)
}

/// The refusals of `docs/reference/book/09-commands.md#kk-restart`.
fn check(
    cx: &Context<'_>,
    store: &Store,
    thread_id: &str,
    over_limit: bool,
) -> Result<(), Failure> {
    let row = view::row(store.reader(), thread_id)?
        .ok_or_else(|| Failure::new(2, "no_thread", format!("there is no thread {thread_id}")))?;
    if !matches!(row.lifecycle.as_str(), "active" | "proposed" | "arrived") {
        return Err(Failure::new(
            4,
            "not_open",
            format!(
                "{} is {}; only an open thread's agent restarts",
                row.slug, row.lifecycle
            ),
        ));
    }
    // Checked before the turn: two harnesses need kk repair whether or not
    // one of them is working.
    if ending::live_runs(cx, store, thread_id)?.len() > 1 {
        return Err(Failure::new(
            4,
            "two_harnesses",
            format!("{} has two harness processes", row.slug),
        )
        .with_next(format!("kk repair {}", row.slug)));
    }
    let agent = view::agent(store.reader(), thread_id)?;
    if agent.live && agent.display == "working" {
        return Err(Failure::new(
            4,
            "agent_working",
            format!(
                "the agent of {} is working, and kiki will not cut off a turn. \
                 For a hung agent, end it in its terminal first",
                row.slug
            ),
        ));
    }
    let resumable: bool = store
        .reader()
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM sessions WHERE thread_id = ?1
               AND harness_session_id IS NOT NULL)",
            [thread_id],
            |found| found.get(0),
        )
        .map_err(db("look for a conversation"))?;
    if !resumable {
        return Err(Failure::new(
            4,
            "nothing_to_resume",
            format!("{} has no saved conversation to resume", row.slug),
        ));
    }
    // A live agent that is ended and started again does not add one.
    let repo = super::close::repo_of(store, &row.repo_id)?;
    let settings = config::Config::load()?.settings(Some(&repo.root_path));
    // A thread whose work waits for review takes no place, before or after.
    if over_limit || !super::launch::counts_toward_cap(&row.lifecycle) {
        return Ok(());
    }
    let live = view::live_agents(store.reader(), &row.repo_id)? - i64::from(agent.live);
    super::launch::refuse_at_cap(live, settings.limits.live_agents, &repo.root_path)
}

/// Writes and runs one restart operation.
fn one(
    cx: &Context<'_>,
    store: &mut Store,
    thread_id: &str,
    account: Option<&str>,
    over_limit: bool,
    why: Why<'_>,
) -> Result<Restarted, Failure> {
    let row = view::row(store.reader(), thread_id)?
        .ok_or_else(|| Failure::new(2, "no_thread", format!("there is no thread {thread_id}")))?;
    let server = rex_server::ensure(cx, store)?;
    let warnings = server.warnings.clone();
    drop(server);
    let now = cx.now();
    let actor = match why {
        Why::Asked => create::caller_name(),
        Why::Wake { .. } => "kiki".to_string(),
    };
    // Hold the thread's lock while the operation is written, so it never
    // starts while another kk, such as a close, works on the thread. The
    // lock is let go before the wait for the agent: catch-up leaves the
    // operation alone until its deadline.
    let depth = operations::depth(store, thread_id)?;
    let mut begin_lock = Held::new(&cx.locks);
    super::close::lock_thread(&mut begin_lock, thread_id, depth)?;
    // A wake checks again, under the lock, that the agent is idle, so the
    // owner's prompt since the last look is never cut off (step 1 of
    // `harness-adapter.md#the-fallback`). The hook time it saw goes in the
    // plan, and the first step checks it once more.
    // With no harness running, as after a crash that ended it, there is
    // no turn to cut off.
    let mut idle_hook_at = None;
    if let Why::Wake { idle, .. } = why {
        let running: Option<Option<i64>> = store
            .reader()
            .query_row(
                "SELECT last_hook_at FROM sessions WHERE thread_id = ?1 AND state = 'running'",
                [thread_id],
                |found| found.get(0),
            )
            .optional()
            .map_err(db("read the agent's last hook"))?;
        if let Some(last_hook_at) = running {
            if let crate::update::moment::Verdict::Wait(reason) =
                crate::update::moment::wake_check(cx, store, thread_id, idle)?
            {
                return Err(Failure::new(
                    6,
                    "not_idle",
                    format!("{} is not idle any more: {reason}", row.slug),
                ));
            }
            idle_hook_at = last_hook_at;
        }
    }
    let operation_id = store.write(|tx| {
        let min_attempt: i64 = tx
            .query_row(
                "SELECT COALESCE(MAX(attempt), 0) + 1 FROM sessions WHERE thread_id = ?1",
                [thread_id],
                |found| found.get(0),
            )
            .map_err(db("read the attempts"))?;
        let mut plan = json!({
            "reason": "restart",
            "account": account,
            "over_limit": over_limit,
            "deadline": now + create::REPORT_DEADLINE_MS,
            "min_attempt": min_attempt,
        });
        if let Why::Wake {
            wake_id,
            reason,
            from,
            ..
        } = why
        {
            plan["reason"] = json!(reason);
            plan["wake_id"] = json!(wake_id);
            plan["from_account"] = json!(from);
            plan["idle_hook_at"] = json!(idle_hook_at);
        }
        let busy: bool = tx
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM operations WHERE thread_id = ?1
                   AND state IN ('running','undoing','stuck'))",
                [thread_id],
                |found| found.get(0),
            )
            .map_err(db("look for a running operation"))?;
        if busy {
            return Err(Failure::new(
                4,
                "operation_running",
                format!("another operation on {} has not ended", row.slug),
            )
            .with_next(format!("kk repair {}", row.slug)));
        }
        let id = operations::begin(tx, &RESTART, &row.repo_id, thread_id, &actor, &plan, now)?;
        tx.execute(
            "UPDATE operations SET deadline = ?1 WHERE operation_id = ?2",
            params![now + create::REPORT_DEADLINE_MS, id],
        )
        .map_err(db("set the operation's deadline"))?;
        Ok(id)
    })?;
    drop(begin_lock);
    let started = std::time::Instant::now();
    let outcome = loop {
        let mut held = Held::new(&cx.locks);
        match operations::drive(cx, store, &operation_id, &mut held, Mode::Live)? {
            Outcome::Busy if started.elapsed() < operations::locks::COMMAND_WAIT => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            outcome => break outcome,
        }
    };
    match outcome {
        Outcome::Done => {}
        Outcome::Failed(failure) => return Err(failure),
        Outcome::Waiting | Outcome::Busy => {
            return Err(Failure::new(
                6,
                "repo_lock_busy",
                "another kk kept the repo lock for too long; catch-up finishes this restart",
            ));
        }
        Outcome::Undone | Outcome::Stuck => {
            let error: Option<String> = store
                .reader()
                .query_row(
                    "SELECT error FROM operations WHERE operation_id = ?1",
                    [&operation_id],
                    |found| found.get(0),
                )
                .map_err(db("read the operation"))?;
            let failure = Failure::failed(
                "restart_failed",
                format!(
                    "the agent of {} did not start again, and is stopped: {}",
                    row.slug,
                    error.as_deref().unwrap_or("an unknown error")
                ),
            );
            return Err(super::launch::as_cap_refusal(failure, error.as_deref()));
        }
    }
    let account: String = store
        .reader()
        .query_row(
            "SELECT account FROM threads WHERE thread_id = ?1",
            [thread_id],
            |found| found.get(0),
        )
        .map_err(db("read the account"))?;
    Ok(Restarted {
        thread_id: thread_id.to_string(),
        name: row.slug,
        account,
        warnings,
    })
}

impl OperationKind for Restart {
    fn name(&self) -> &'static str {
        "restart"
    }

    fn steps(&self) -> &'static [&'static str] {
        STEPS
    }

    fn point(&self) -> Point {
        Point::StepDone("session_started")
    }

    fn step(&self, name: &str) -> Option<&'static dyn Step> {
        match name {
            "end_old_agent" => Some(&EndOldAgent),
            "start_agent" => Some(&StartNew),
            "session_started" => Some(&SessionStarted),
            _ => None,
        }
    }

    fn finish(&self, tx: &Transaction<'_>, op: &OperationRow, now: i64) -> Result<(), Failure> {
        record_event(
            tx,
            &Event {
                at: now,
                repo_id: Some(&op.repo_id),
                thread_id: Some(&op.thread_id),
                actor: &op.actor,
                kind: "agent_restarted",
                level: "silent",
                detail: json!({
                    "operation_id": op.operation_id,
                    "account": op.plan["account"],
                    "reason": op.plan["reason"],
                    "wake_id": op.plan["wake_id"],
                }),
            },
        )?;
        // A handoff is soft news: kiki moved the thread to another account
        // after a usage limit (`12-observability.md#attention-events`).
        if op.plan["reason"] == "handoff" {
            record_event(
                tx,
                &Event {
                    at: now,
                    repo_id: Some(&op.repo_id),
                    thread_id: Some(&op.thread_id),
                    actor: "kiki",
                    kind: "handed_off",
                    level: "soft",
                    detail: json!({
                        "from": op.plan["from_account"],
                        "to": op.plan["account"],
                        "wake_id": op.plan["wake_id"],
                    }),
                },
            )?;
        }
        Ok(())
    }

    fn undone(&self, tx: &Transaction<'_>, op: &OperationRow, now: i64) -> Result<(), Failure> {
        let error: Option<String> = tx
            .query_row(
                "SELECT error FROM operations WHERE operation_id = ?1",
                [&op.operation_id],
                |found| found.get(0),
            )
            .map_err(db("read the operation's error"))?;
        record_event(
            tx,
            &Event {
                at: now,
                repo_id: Some(&op.repo_id),
                thread_id: Some(&op.thread_id),
                actor: "kiki",
                kind: "restart_failed",
                level: "silent",
                detail: json!({ "operation_id": op.operation_id, "error": error }),
            },
        )?;
        if let Some(wake_id) = op.plan["wake_id"].as_str() {
            if error
                .as_deref()
                .is_some_and(|error| error.contains(STARTED_A_TURN))
            {
                crate::note::wake::restart_waits(tx, wake_id)?;
            } else {
                crate::note::wake::restart_undone(tx, wake_id, now)?;
            }
        }
        Ok(())
    }
}

/// Step 1: ends the old harness and only its terminal.
struct EndOldAgent;

impl Step for EndOldAgent {
    fn needs_repo_lock(&self) -> bool {
        false
    }

    fn run(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
        _locks: &[RawFd],
    ) -> Result<Value, Failure> {
        if op.plan["wake_id"].is_string() {
            still_idle(cx, op)?;
        }
        let ended = ending::end_terminals(
            cx,
            &op.thread_id,
            ending::Which::AgentOnly,
            "ended",
            "the agent is restarting",
        )?;
        Ok(json!({ "sessions": ended.sessions, "forced": ended.forced }))
    }

    fn check(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
    ) -> Result<Option<Value>, Failure> {
        let store = Store::open(&cx.state_dir, cx.outside.stops.as_ref())?;
        let live = ending::live_runs(cx, &store, &op.thread_id)?;
        Ok(live.is_empty().then(|| json!({ "sessions": [] })))
    }

    fn undo(
        &self,
        _cx: &Context<'_>,
        _op: &OperationRow,
        _before: &Value,
        _locks: &[RawFd],
    ) -> Result<(), Failure> {
        Ok(())
    }
}

/// For a wake: refuses if a hook came since the restart looked, or a
/// prompt waits to go in. The lock does not keep the owner from typing in
/// the terminal, so this last look shrinks that gap to almost nothing.
fn still_idle(cx: &Context<'_>, op: &OperationRow) -> Result<(), Failure> {
    let store = Store::open(&cx.state_dir, cx.outside.stops.as_ref())?;
    let found: Option<(Option<i64>, Option<i64>)> = store
        .reader()
        .query_row(
            "SELECT last_hook_at, prompt_waiting FROM sessions
             WHERE thread_id = ?1 AND state = 'running'",
            [&op.thread_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(db("read the agent's last hook"))?;
    let Some((last_hook_at, prompt_waiting)) = found else {
        return Ok(());
    };
    if last_hook_at != op.plan["idle_hook_at"].as_i64() || prompt_waiting.is_some() {
        return Err(Failure::new(6, "not_idle", STARTED_A_TURN));
    }
    Ok(())
}

/// Step 2: [`StartAgent`], except that an undo ends only the new agent's
/// terminal and leaves the others open.
struct StartNew;

impl Step for StartNew {
    fn needs_repo_lock(&self) -> bool {
        false
    }

    fn run(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        before: &Value,
        locks: &[RawFd],
    ) -> Result<Value, Failure> {
        StartAgent.run(cx, op, before, locks)
    }

    fn check(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        before: &Value,
    ) -> Result<Option<Value>, Failure> {
        StartAgent.check(cx, op, before)
    }

    fn undo(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
        _locks: &[RawFd],
    ) -> Result<(), Failure> {
        ending::end_terminals(
            cx,
            &op.thread_id,
            ending::Which::AgentOnly,
            "failed",
            "the restart was undone",
        )?;
        Ok(())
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
