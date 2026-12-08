//! Checks: starting them, running them, and collecting their results.
//! See `docs/reference/book/07-publishing.md#checks` and
//! `docs/reference/book/13-architecture/schema.md#arrival_checks`.
//!
//! A check is one of your commands, such as `cargo test`, run at the exact
//! tip that waits to arrive. Each run of one check is one row of
//! `arrival_checks`, keyed by arrival, tip, position in the list, and try.
//!
//! Nobody waits for a check. Like a dry cleaner's ticket, the row says
//! what was handed in, and whoever comes by next asks whether it is ready:
//!
//! 1. A starter writes a `waiting` row and starts a detached `kk run-check`
//!    ([`crate::outside::checker::start_runner`]). Catch-up holds no lock
//!    while the check runs.
//! 2. The runner claims the row (`waiting` to `running`, with its own
//!    process id), so two starters never run one check twice. It adds a jj
//!    workspace at the tip and runs `setup` and the check with `sh -c`.
//!    Then it puts the folder in the trash and writes a result file. The
//!    file is written under another name first, then renamed, so a reader
//!    never sees half of one.
//! 3. A later catch-up reads the result file ([`step`]). A runner that is
//!    gone with no result file makes a new try. After 3 such tries, that
//!    counts as one failed attempt.
//!
//! **In place.** With `in_place = true`, the check runs in the thread's
//! own folder instead of a new workspace. It starts only while the agent
//! is idle and `@` is an empty revision on the tip, and base updates to
//! the thread wait while it runs ([`running_in_place`]). The runner asks
//! jj to save the folder before and after the check. If a tracked file
//! changed, a turn started, or a hook ran meanwhile, the result does not
//! count: the try is thrown away and the check runs again. After 3 such
//! tries, that counts as one failed attempt, like a check that vanished.
//! The thread's own folder is never put in the trash.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

use super::{Arrival, db};
use crate::config::Gate;
use crate::failure::Failure;
use crate::operations::Context;
use crate::operations::locks::{COMMAND_WAIT, Held, Taken};
use crate::outside::{Liveness, Outside, ProcessId};
use crate::store::{Event, Store, record_event};

/// How many runs of one check may end with no result before they count
/// as one failed attempt.
pub const MAX_TRIES: i64 = 3;

/// How many lines of a failed check's output reach the agent.
pub const TAIL_LINES: usize = 200;

/// Where the checks of one arrival's tip stand.
#[derive(Debug, Clone)]
pub enum Step {
    /// Every check passed at this tip.
    Passed,
    /// A check is running, or waits to be started.
    Running,
    /// A check failed, ran too long, or left no result 3 times.
    Failed(Failed),
}

/// One check that did not pass.
#[derive(Debug, Clone)]
pub struct Failed {
    pub command: String,
    pub position: i64,
    pub code: Option<i32>,
    pub timed_out: bool,
    /// Its runs ended with no result, [`MAX_TRIES`] times.
    pub vanished: bool,
    /// Its in-place runs were thrown away, [`MAX_TRIES`] times, because
    /// the folder changed or a turn started while they ran.
    pub discarded: bool,
    /// The last [`TAIL_LINES`] lines of its output.
    pub tail: String,
}

/// One row of `arrival_checks`.
#[derive(Debug, Clone)]
struct Row {
    position: i64,
    attempt: i64,
    command: String,
    result_file: PathBuf,
    state: String,
    pid: Option<i64>,
    start_time: Option<i64>,
    workspace: Option<String>,
    exit_code: Option<i64>,
    output_tail: Option<String>,
}

/// Moves the checks of `arrival` at its tip forward as far as they go
/// now: collects results, starts the next check if `spawn` allows, and
/// says where they stand.
pub fn step(
    cx: &Context<'_>,
    store: &mut Store,
    arrival: &Arrival,
    gate: &Gate,
    spawn: bool,
) -> Result<Step, Failure> {
    // An in-place check starts only at a quiet moment in the thread.
    let spawn = spawn && (!gate.in_place || ready_in_place(store, arrival)?);
    for (position, command) in gate.checks.iter().enumerate() {
        let position = position as i64;
        loop {
            let Some(row) = newest(store, arrival, position)? else {
                if !spawn {
                    return Ok(Step::Running);
                }
                add_try(cx, store, arrival, position, 1, command)?;
                start(cx, store, arrival, position, 1)?;
                return Ok(Step::Running);
            };
            match row.state.as_str() {
                "passed" => break,
                "failed" | "timed_out" if row.exit_code.is_some() || row.state == "timed_out" => {
                    return Ok(Step::Failed(Failed {
                        command: row.command,
                        position,
                        code: row.exit_code.map(|code| code as i32),
                        timed_out: row.state == "timed_out",
                        vanished: false,
                        discarded: false,
                        tail: row.output_tail.unwrap_or_default(),
                    }));
                }
                // A try that left no result. The newest row is always the
                // newest try, so this one was the last.
                "failed" => {
                    return Ok(Step::Failed(Failed {
                        command: row.command,
                        position,
                        code: None,
                        timed_out: false,
                        vanished: true,
                        discarded: row.output_tail.as_deref() == Some(DISCARDED),
                        tail: row.output_tail.unwrap_or_default(),
                    }));
                }
                _ => {}
            }
            match collect(cx, store, arrival, &row)? {
                Collected::Saved => continue,
                Collected::Discarded => {
                    if row.attempt >= MAX_TRIES {
                        continue;
                    }
                    add_try(cx, store, arrival, position, row.attempt + 1, command)?;
                    if spawn {
                        start(cx, store, arrival, position, row.attempt + 1)?;
                    }
                    return Ok(Step::Running);
                }
                Collected::Nothing => {}
            }
            let process = match (row.pid, row.start_time) {
                (Some(pid), Some(start_time)) => Some(ProcessId {
                    pid: pid as i32,
                    start_time,
                }),
                _ => None,
            };
            let gone = process
                .is_some_and(|process| cx.outside.processes.liveness(process) == Liveness::Gone);
            if !gone {
                // A row that no runner took yet, as after a starter that
                // died between writing it and starting the runner.
                if process.is_none() && spawn {
                    start(cx, store, arrival, position, row.attempt)?;
                }
                return Ok(Step::Running);
            }
            // The runner may have written its result just before it ended.
            if collect(cx, store, arrival, &row)? != Collected::Nothing {
                continue;
            }
            vanished(cx, store, arrival, &row)?;
            if row.attempt >= MAX_TRIES {
                continue;
            }
            add_try(cx, store, arrival, position, row.attempt + 1, command)?;
            if spawn {
                start(cx, store, arrival, position, row.attempt + 1)?;
            }
            return Ok(Step::Running);
        }
    }
    Ok(Step::Passed)
}

/// The newest try of one check at the arrival's tip.
fn newest(store: &Store, arrival: &Arrival, position: i64) -> Result<Option<Row>, Failure> {
    store
        .reader()
        .query_row(
            "SELECT position, try, command, result_file, state, pid, start_time, workspace,
                    exit_code, output_tail
             FROM arrival_checks WHERE arrival_id = ?1 AND tip = ?2 AND position = ?3
             ORDER BY try DESC LIMIT 1",
            params![arrival.arrival_id, arrival.tip, position],
            |row| {
                Ok(Row {
                    position: row.get(0)?,
                    attempt: row.get(1)?,
                    command: row.get(2)?,
                    result_file: PathBuf::from(row.get::<_, String>(3)?),
                    state: row.get(4)?,
                    pid: row.get(5)?,
                    start_time: row.get(6)?,
                    workspace: row.get(7)?,
                    exit_code: row.get(8)?,
                    output_tail: row.get(9)?,
                })
            },
        )
        .optional()
        .map_err(db("read a check"))
}

/// The result file of one try.
pub fn result_file(state_dir: &Path, arrival: &Arrival, position: i64, attempt: i64) -> PathBuf {
    state_dir.join("checks").join("results").join(format!(
        "{}-{}-{position}-{attempt}.json",
        arrival.arrival_id,
        crate::chain::short(&arrival.tip)
    ))
}

fn add_try(
    cx: &Context<'_>,
    store: &mut Store,
    arrival: &Arrival,
    position: i64,
    attempt: i64,
    command: &str,
) -> Result<(), Failure> {
    let file = result_file(&cx.state_dir, arrival, position, attempt);
    store.write(|tx| {
        tx.execute(
            "INSERT INTO arrival_checks (arrival_id, tip, position, try, command, result_file,
               state)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'waiting')
             ON CONFLICT DO NOTHING",
            params![
                arrival.arrival_id,
                arrival.tip,
                position,
                attempt,
                command,
                file.to_string_lossy()
            ],
        )
        .map_err(db("add a check"))?;
        Ok(())
    })
}

/// Starts the runner for one waiting try, and writes its process into the
/// row while the row still waits. The runner claims the row with the same
/// process, so the row names it either way.
fn start(
    cx: &Context<'_>,
    store: &mut Store,
    arrival: &Arrival,
    position: i64,
    attempt: i64,
) -> Result<(), Failure> {
    let args = vec![
        arrival.arrival_id.clone(),
        arrival.tip.clone(),
        position.to_string(),
        attempt.to_string(),
    ];
    let process = crate::outside::checker::start_runner(&args)
        .map_err(|error| error.into_failure("check_start"))?;
    cx.stop("check.start:after");
    store.write(|tx| {
        tx.execute(
            "UPDATE arrival_checks SET pid = ?1, start_time = ?2
             WHERE arrival_id = ?3 AND tip = ?4 AND position = ?5 AND try = ?6
               AND state = 'waiting'",
            params![
                process.pid,
                process.start_time,
                arrival.arrival_id,
                arrival.tip,
                position,
                attempt
            ],
        )
        .map_err(db("record a check's process"))?;
        Ok(())
    })
}

/// The `output_tail` of a try whose in-place result did not count.
const DISCARDED: &str =
    "the thread's folder changed, or a turn started, while the check ran in place";

/// What [`collect`] found.
#[derive(Debug, PartialEq, Eq)]
enum Collected {
    /// No result file yet.
    Nothing,
    /// A result, now saved in the row.
    Saved,
    /// An in-place result that does not count; the row is marked failed
    /// with no exit code.
    Discarded,
}

/// Reads a try's result file, if there is one, into its row.
fn collect(
    cx: &Context<'_>,
    store: &mut Store,
    arrival: &Arrival,
    row: &Row,
) -> Result<Collected, Failure> {
    let Some(result) = crate::update::read_json(&row.result_file) else {
        return Ok(Collected::Nothing);
    };
    if result["discarded"] == json!(true) {
        discard(
            cx,
            store,
            arrival,
            row,
            result["why"].as_str().unwrap_or(""),
        )?;
        return Ok(Collected::Discarded);
    }
    let timed_out = result["timed_out"] == json!(true);
    let code = result["exit_code"].as_i64();
    let state = if timed_out {
        "timed_out"
    } else if code == Some(0) {
        "passed"
    } else {
        "failed"
    };
    let now = cx.now();
    store.write(|tx| {
        let changed = tx
            .execute(
                "UPDATE arrival_checks SET state = ?1, exit_code = ?2, output_tail = ?3
                 WHERE arrival_id = ?4 AND tip = ?5 AND position = ?6 AND try = ?7
                   AND state IN ('waiting','running')",
                params![
                    state,
                    // A check stopped by a signal has no exit code; it failed.
                    code.or(Some(-1)),
                    result["output_tail"].as_str().unwrap_or_default(),
                    arrival.arrival_id,
                    arrival.tip,
                    row.position,
                    row.attempt
                ],
            )
            .map_err(db("save a check's result"))?;
        if changed > 0 {
            record_event(
                tx,
                &Event {
                    at: now,
                    repo_id: None,
                    thread_id: Some(&arrival.thread_id),
                    actor: "kiki",
                    kind: "check_ended",
                    level: "silent",
                    detail: json!({
                        "arrival_id": arrival.arrival_id,
                        "tip": arrival.tip,
                        "command": row.command,
                        "position": row.position,
                        "try": row.attempt,
                        "state": state,
                        "exit_code": code,
                    }),
                },
            )?;
        }
        Ok(())
    })?;
    Ok(Collected::Saved)
}

/// Marks an in-place try whose result does not count, with an event.
fn discard(
    cx: &Context<'_>,
    store: &mut Store,
    arrival: &Arrival,
    row: &Row,
    why: &str,
) -> Result<(), Failure> {
    let now = cx.now();
    store.write(|tx| {
        let changed = tx
            .execute(
                "UPDATE arrival_checks SET state = 'failed', output_tail = ?1
                 WHERE arrival_id = ?2 AND tip = ?3 AND position = ?4 AND try = ?5
                   AND state IN ('waiting','running')",
                params![
                    DISCARDED,
                    arrival.arrival_id,
                    arrival.tip,
                    row.position,
                    row.attempt
                ],
            )
            .map_err(db("throw away a check's result"))?;
        if changed > 0 {
            record_event(
                tx,
                &Event {
                    at: now,
                    repo_id: None,
                    thread_id: Some(&arrival.thread_id),
                    actor: "kiki",
                    kind: "check_discarded",
                    level: "silent",
                    detail: json!({
                        "arrival_id": arrival.arrival_id,
                        "command": row.command,
                        "try": row.attempt,
                        "why": why,
                    }),
                },
            )?;
        }
        Ok(())
    })
}

/// Whether an in-place check may start now: the agent is in no turn,
/// the thread's `@` is empty on the arrival's tip, and no update moves
/// its files (`docs/reference/book/07-publishing.md#checks`). The runner
/// asks jj again before it runs.
fn ready_in_place(store: &Store, arrival: &Arrival) -> Result<bool, Failure> {
    if crate::thread::view::in_a_turn(store.reader(), &arrival.thread_id)? {
        return Ok(false);
    }
    store
        .reader()
        .query_row(
            "SELECT t.unfinished = 0 AND t.unsaved = '[]' AND t.tip_commit = ?2
               AND NOT EXISTS (SELECT 1 FROM base_updates u WHERE u.thread_id = t.thread_id
                 AND u.state IN ('updating','recovery'))
             FROM threads t WHERE t.thread_id = ?1",
            params![arrival.thread_id, arrival.tip],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("read the thread"))
        .map(|ready| ready.unwrap_or(false))
}

/// Why base updates to the thread wait now, if an in-place check runs in
/// its folder (`docs/reference/book/07-publishing.md#checks`).
pub fn running_in_place(store: &Store, thread_id: &str) -> Result<Option<String>, Failure> {
    let command: Option<String> = store
        .reader()
        .query_row(
            "SELECT c.command FROM arrival_checks c JOIN arrivals a USING (arrival_id)
             JOIN threads t ON t.thread_id = a.thread_id
             WHERE a.thread_id = ?1 AND c.state = 'running'
               AND c.workspace = t.workspace_path
             LIMIT 1",
            [thread_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("look for an in-place check"))?;
    Ok(command.map(|command| format!("the check `{command}` runs in its folder")))
}

/// Marks a try whose runner is gone with no result, and puts away the
/// folder it may have left.
fn vanished(
    cx: &Context<'_>,
    store: &mut Store,
    arrival: &Arrival,
    row: &Row,
) -> Result<(), Failure> {
    if let Some(folder) = &row.workspace {
        let folder = PathBuf::from(folder);
        if folder.exists() && !own_folder(store, arrival, &folder)? {
            let _ = put_away(cx, store, arrival, &folder);
        }
    }
    let now = cx.now();
    store.write(|tx| {
        tx.execute(
            "UPDATE arrival_checks SET state = 'failed', output_tail = ?1
             WHERE arrival_id = ?2 AND tip = ?3 AND position = ?4 AND try = ?5
               AND state IN ('waiting','running')",
            params![
                "the check's process ended and left no result",
                arrival.arrival_id,
                arrival.tip,
                row.position,
                row.attempt
            ],
        )
        .map_err(db("mark a lost check"))?;
        record_event(
            tx,
            &Event {
                at: now,
                repo_id: None,
                thread_id: Some(&arrival.thread_id),
                actor: "kiki",
                kind: "check_lost",
                level: "silent",
                detail: json!({
                    "arrival_id": arrival.arrival_id,
                    "command": row.command,
                    "try": row.attempt,
                }),
            },
        )?;
        Ok(())
    })
}

/// Whether `folder` is the thread's own folder, as for an in-place check.
/// That folder is never put in the trash.
fn own_folder(store: &Store, arrival: &Arrival, folder: &Path) -> Result<bool, Failure> {
    let own: Option<String> = store
        .reader()
        .query_row(
            "SELECT workspace_path FROM threads WHERE thread_id = ?1",
            [&arrival.thread_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("read the thread's folder"))?;
    Ok(own.is_some_and(|own| Path::new(&own) == folder))
}

/// What the runner needs, read from the rows.
struct Job {
    thread_id: String,
    repo_id: String,
    root: PathBuf,
    command: String,
    result_file: PathBuf,
    setup: String,
    timeout: Duration,
    in_place: bool,
    /// The thread's own folder, where an in-place check runs.
    workspace: PathBuf,
}

/// What an in-place runner sees of the thread, before and after the
/// check. Any difference means the result does not count.
#[derive(Debug, PartialEq, Eq)]
struct Look {
    /// `@`'s commit after jj saved the folder. A changed tracked file
    /// makes a new one.
    head: String,
    /// Whether `@` is empty and sits on the tip.
    empty_on_tip: bool,
    /// The newest harness run's attempt, turn, and last hook time.
    agent: Option<(i64, Option<String>, Option<i64>)>,
    in_a_turn: bool,
    /// An update moves the thread's files.
    updating: bool,
}

/// Saves the thread's folder with jj, under the repo lock, and reads what
/// [`Look`] holds.
fn look(cx: &Context<'_>, store: &Store, job: &Job, tip: &str) -> Result<Look, Failure> {
    let out = {
        let mut held = Held::new(&cx.locks);
        match held.repo(&job.repo_id, COMMAND_WAIT) {
            Ok(()) => {}
            Err(Taken::Busy) => {
                return Err(Failure::new(
                    6,
                    "repo_lock_busy",
                    "the repo lock stayed busy",
                ));
            }
            Err(Taken::Failed(failure)) => return Err(failure),
        }
        cx.outside
            .jj
            .run(
                &job.workspace,
                &[
                    "log",
                    "--no-graph",
                    "-r",
                    "@",
                    "-T",
                    r#"commit_id ++ " " ++ empty ++ " " ++ parents.map(|c| c.commit_id()).join(",")"#,
                ],
                &held.fds(),
            )
            .map_err(|error| error.into_failure("jj_failed"))?
            .stdout_text()
    };
    let fields: Vec<&str> = out.split_whitespace().collect();
    let [head, empty, parents] = fields[..] else {
        return Err(Failure::outside(
            "jj_unreadable",
            format!("could not read the thread's working revision: {out:?}"),
        ));
    };
    let conn = store.reader();
    let agent = conn
        .query_row(
            "SELECT attempt, turn, last_hook_at FROM sessions WHERE thread_id = ?1
             ORDER BY attempt DESC LIMIT 1",
            [&job.thread_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(db("read the thread's agent"))?;
    let updating: bool = conn
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM base_updates WHERE thread_id = ?1
               AND state IN ('updating','recovery'))",
            [&job.thread_id],
            |row| row.get(0),
        )
        .map_err(db("read the thread's updates"))?;
    Ok(Look {
        head: head.to_string(),
        empty_on_tip: empty == "true" && parents == tip,
        agent,
        in_a_turn: crate::thread::view::in_a_turn(conn, &job.thread_id)?,
        updating,
    })
}

/// `kk run-check <arrival> <tip> <position> <try>`: runs one try of one
/// check, as the detached runner. It writes its result file and ends.
pub fn run(
    outside: &Outside,
    arrival_id: &str,
    tip: &str,
    position: i64,
    attempt: i64,
) -> ExitCode {
    match run_inner(outside, arrival_id, tip, position, attempt) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            eprintln!("kk run-check: {}", failure.message);
            ExitCode::from(failure.code)
        }
    }
}

fn run_inner(
    outside: &Outside,
    arrival_id: &str,
    tip: &str,
    position: i64,
    attempt: i64,
) -> Result<(), Failure> {
    let state_dir = crate::config::state_dir()?;
    let mut store = Store::open(&state_dir, outside.stops.as_ref())?;
    let cx = Context::new(outside, state_dir.clone());
    let job = read_job(&store, arrival_id, tip, position, attempt)?;
    let me = outside.processes.this_process().ok_or_else(|| {
        Failure::outside("no_process", "the check runner cannot read its own process")
    })?;
    // The tip is in the name because the gates restart when the tip
    // changes, and the check at the old tip may still run in its folder.
    let name = format!(
        "kiki-check-{}-{}-{position}-{attempt}",
        &arrival_id[arrival_id.len().saturating_sub(8)..],
        crate::chain::short(tip)
    );
    let folder = if job.in_place {
        job.workspace.clone()
    } else {
        state_dir.join("checks").join(&name)
    };
    let deadline = cx.now() + job.timeout.as_millis() as i64;
    let claimed = store.write(|tx| {
        tx.execute(
            "UPDATE arrival_checks SET state = 'running', pid = ?1, start_time = ?2,
               workspace = ?3, deadline = ?4
             WHERE arrival_id = ?5 AND tip = ?6 AND position = ?7 AND try = ?8
               AND state = 'waiting'",
            params![
                me.pid,
                me.start_time,
                folder.to_string_lossy(),
                deadline,
                arrival_id,
                tip,
                position,
                attempt
            ],
        )
        .map_err(db("claim a check"))
    })?;
    if claimed == 0 {
        // Another runner has it, or it ended.
        return Ok(());
    }
    cx.stop("check.claimed");

    let arrival = super::load(&store, arrival_id)?
        .ok_or_else(|| Failure::new(2, "no_arrival", "the arrival is gone"))?;
    let result = (|| -> Result<Value, Failure> {
        let before = if job.in_place {
            let before = look(&cx, &store, &job, tip)?;
            if !before.empty_on_tip || before.in_a_turn || before.updating {
                return Ok(json!({
                    "discarded": true,
                    "why": "the agent was not idle, or @ was not an empty revision on the tip",
                }));
            }
            Some(before)
        } else {
            add_workspace(&cx, &job, &name, &folder, tip)?;
            None
        };
        let env = vec![("KIKI_THREAD".to_string(), job.thread_id.clone())];
        let every = outside
            .clock
            .recheck_every()
            .unwrap_or(Duration::from_millis(100));
        outside.clock.waiting("check", Some(deadline));
        // A test removes its home folder when it ends. The check then has
        // nobody to report to, so it stops too.
        let stop = || cx.now() >= deadline || !state_dir.exists();
        let mut output = Vec::new();
        let mut last = None;
        for command in [job.setup.as_str(), job.command.as_str()] {
            if command.trim().is_empty() {
                continue;
            }
            let ran =
                crate::outside::checker::run_check_command(command, &folder, &env, every, &stop)
                    .map_err(|error| error.into_failure("check_failed"))?;
            output.extend_from_slice(&ran.output);
            let failed = ran.stopped || ran.code != Some(0);
            last = Some(ran);
            if failed {
                break;
            }
        }
        outside.clock.waiting("check", None);
        let last = last.unwrap_or(crate::outside::checker::CheckRun {
            code: Some(0),
            output: Vec::new(),
            stopped: false,
        });
        if let Some(before) = before {
            let after = look(&cx, &store, &job, tip)?;
            if after != before {
                let why = if after.head != before.head {
                    "a file that jj tracks changed while the check ran"
                } else {
                    "a turn started, or a hook ran, while the check ran"
                };
                return Ok(json!({ "discarded": true, "why": why }));
            }
        }
        Ok(json!({
            "exit_code": if last.stopped { None } else { last.code },
            "timed_out": last.stopped,
            "output_tail": tail(&output),
        }))
    })();
    let result = match result {
        Ok(result) => result,
        Err(failure) => json!({
            "exit_code": 1,
            "timed_out": false,
            "output_tail": format!("kiki could not run the check: {}", failure.message),
        }),
    };
    if !job.in_place && folder.exists() {
        put_away(&cx, &mut store, &arrival, &folder)?;
    }
    cx.stop("check.result:before");
    if let Some(dir) = job.result_file.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|error| Failure::failed("check_result", error.to_string()))?;
    }
    crate::update::write_json(&job.result_file, &result)
}

fn read_job(
    store: &Store,
    arrival_id: &str,
    tip: &str,
    position: i64,
    attempt: i64,
) -> Result<Job, Failure> {
    let (thread_id, repo_id, root, target, command, result_file, workspace): (
        String,
        String,
        String,
        Option<String>,
        String,
        String,
        String,
    ) = store
        .reader()
        .query_row(
            "SELECT a.thread_id, t.repo_id, r.root_path, a.target_id, c.command, c.result_file,
                    t.workspace_path
             FROM arrival_checks c JOIN arrivals a USING (arrival_id)
             JOIN threads t ON t.thread_id = a.thread_id JOIN repos r ON r.repo_id = t.repo_id
             WHERE c.arrival_id = ?1 AND c.tip = ?2 AND c.position = ?3 AND c.try = ?4",
            params![arrival_id, tip, position, attempt],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                ))
            },
        )
        .optional()
        .map_err(db("read a check"))?
        .ok_or_else(|| Failure::new(2, "no_check", "there is no such check"))?;
    let root = PathBuf::from(root);
    let gate = super::gate(&root, target.is_some());
    Ok(Job {
        thread_id,
        repo_id,
        root,
        command,
        result_file: PathBuf::from(result_file),
        setup: gate.setup,
        timeout: gate.check_timeout,
        in_place: gate.in_place,
        workspace: PathBuf::from(workspace),
    })
}

/// Adds the check's own jj workspace at the tip, under the repo lock.
fn add_workspace(
    cx: &Context<'_>,
    job: &Job,
    name: &str,
    folder: &Path,
    tip: &str,
) -> Result<(), Failure> {
    std::fs::create_dir_all(folder.parent().unwrap_or(folder))
        .map_err(|error| Failure::failed("check_folder", error.to_string()))?;
    let mut held = Held::new(&cx.locks);
    match held.repo(&job.repo_id, COMMAND_WAIT) {
        Ok(()) => {}
        Err(Taken::Busy) => {
            return Err(Failure::new(
                6,
                "repo_lock_busy",
                "the repo lock stayed busy",
            ));
        }
        Err(Taken::Failed(failure)) => return Err(failure),
    }
    cx.outside
        .jj
        .run(
            &job.root,
            &[
                "workspace",
                "add",
                "--name",
                name,
                "-r",
                tip,
                &folder.to_string_lossy(),
            ],
            &held.fds(),
        )
        .map_err(|error| error.into_failure("jj_failed"))?;
    Ok(())
}

/// Forgets a check's workspace, then moves its folder into the trash as a
/// `check` entry. The forget comes first, while the folder is still in
/// place, so a colocated repo drops its Git record too.
fn put_away(
    cx: &Context<'_>,
    store: &mut Store,
    arrival: &Arrival,
    folder: &Path,
) -> Result<(), Failure> {
    let (repo_id, root): (String, String) = store
        .reader()
        .query_row(
            "SELECT t.repo_id, r.root_path FROM threads t JOIN repos r USING (repo_id)
             WHERE t.thread_id = ?1",
            [&arrival.thread_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(db("read a thread's repo"))?;
    let name = folder
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    {
        let mut held = Held::new(&cx.locks);
        if held.repo(&repo_id, COMMAND_WAIT).is_ok() {
            let _ = cx.outside.jj.run(
                Path::new(&root),
                &["--ignore-working-copy", "workspace", "forget", &name],
                &held.fds(),
            );
        }
    }
    let settings = crate::config::Config::read()
        .map(|config| config.settings(Some(Path::new(&root))))
        .ok();
    let (trash_dir, days) = match &settings {
        Some(settings) => (
            settings.paths.trash_dir.clone(),
            settings.cleanup.trash_days,
        ),
        None => (cx.state_dir.join("trash"), 7),
    };
    match crate::cleanup::trash::move_in(
        cx,
        &repo_id,
        &arrival.thread_id,
        folder,
        &trash_dir,
        days,
        None,
    ) {
        Ok(target) => {
            store.write(|tx| {
                tx.execute(
                    "UPDATE trash SET kind = 'check' WHERE trash_path = ?1",
                    [target.to_string_lossy()],
                )
                .map_err(db("mark a check's folder"))?;
                Ok(())
            })?;
        }
        // A trash on another disk cannot take it in one rename. Kiki never
        // deletes a folder outright, so the folder stays where it is, and
        // an event says where.
        Err(failure) => {
            let now = cx.now();
            store.write(|tx| {
                record_event(
                    tx,
                    &Event {
                        at: now,
                        repo_id: Some(&repo_id),
                        thread_id: Some(&arrival.thread_id),
                        actor: "kiki",
                        kind: "check_folder_kept",
                        level: "silent",
                        detail: json!({
                            "folder": folder.to_string_lossy(),
                            "why": failure.message,
                        }),
                    },
                )?;
                Ok(())
            })?;
        }
    }
    Ok(())
}

/// The last [`TAIL_LINES`] lines of some output, as text.
fn tail(output: &[u8]) -> String {
    let text = String::from_utf8_lossy(output);
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(TAIL_LINES);
    lines[start..].join("\n")
}
