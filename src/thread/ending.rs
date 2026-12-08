//! Ending a thread's terminals and its harness. Cleanup, restart, and a
//! failed launch all do this. See
//! `docs/reference/book/13-architecture/terminal-runtime.md#ending-a-terminal`.
//!
//! The steps:
//!
//! 1. Cancel a `planned` attempt, so a late `kk launch` cannot claim it.
//! 2. List first: the recorded harness process, the processes under it,
//!    and, when the whole session ends, the program of every terminal in
//!    it and the processes under those. Each with its start time.
//! 3. Ask Rex to close: `session.destroy`, or `block.close` for the agent
//!    terminal alone. Rex sends hang-up.
//! 4. Wait up to 5 seconds, then send `SIGTERM` to what remains. Wait 5
//!    more seconds, then send `SIGKILL`. Each signal first checks the start
//!    time again, so a reused process number is left alone.
//! 5. Look in the folder: report processes whose current folder is inside
//!    the workspace. Kiki ends nothing it did not list in step 2.
//!
//! The waits follow kiki's clock, so a test moves its fake clock instead
//! of sleeping (`docs/reference/book/14-testing.md#speed-rules`).
//!
//! A process whose start time cannot be read ([`Liveness::Unknown`]) is
//! never counted as gone and never signaled. If it is the harness, ending
//! fails, so cleanup does not move the folder under it.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

use super::rex_server;
use crate::failure::Failure;
use crate::operations::Context;
use crate::outside::processes::{Lookup, Signal};
use crate::outside::{Liveness, ProcessId};
use crate::store::{Event, Store, record_event};

/// How long kiki waits after asking Rex to close a terminal, and again
/// after `SIGTERM`.
pub const END_WAIT_MS: i64 = 5_000;

/// How long one call to Rex may take while ending.
const CALL_WAIT: Duration = Duration::from_secs(5);

/// How often the wait looks again.
const POLL: Duration = Duration::from_millis(5);

/// Which terminals to end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    /// The whole Rex session: the agent terminal and any you opened.
    /// Cleanup and a failed create do this.
    Session,
    /// Only the agent terminal. A restart does this, and keeps the others.
    AgentOnly,
}

/// What ending found.
#[derive(Debug, Clone, Default)]
pub struct Ended {
    /// Harness runs that were ended, by session row.
    pub sessions: Vec<String>,
    /// The strongest signal that had to be sent: `terminate`, `kill`, or
    /// none when Rex's hang-up was enough.
    pub forced: Option<&'static str>,
    /// Processes still working inside the folder, which kiki reports and
    /// leaves alone: `(pid, folder)`.
    pub left_in_folder: Vec<(i32, PathBuf)>,
}

/// Ends a thread's harness and terminals, and records each ended run with
/// `end_reason`: `ended` for cleanup and restart, or `failed` for a launch
/// that failed, whose run is then `failed` too. `why` goes in the events.
///
/// Fails if the harness is still alive after `SIGKILL`, or kiki cannot
/// tell whether it is. The caller then must not move the folder.
pub fn end_terminals(
    cx: &Context<'_>,
    thread_id: &str,
    which: Which,
    end_reason: &str,
    why: &str,
) -> Result<Ended, Failure> {
    end(cx, thread_id, which, end_reason, why, None)
}

/// Ends one harness run of a thread, by its session row, and its agent
/// terminal, and leaves the thread's other runs alone. `kk repair` does
/// this when a thread has two harnesses, or when one outlived its Rex
/// server. Its row ends with `end_reason` `ended`.
pub fn end_harness(
    cx: &Context<'_>,
    thread_id: &str,
    session_id: &str,
    why: &str,
) -> Result<Ended, Failure> {
    end(
        cx,
        thread_id,
        Which::AgentOnly,
        "ended",
        why,
        Some(session_id),
    )
}

fn end(
    cx: &Context<'_>,
    thread_id: &str,
    which: Which,
    end_reason: &str,
    why: &str,
    only: Option<&str>,
) -> Result<Ended, Failure> {
    let mut store = Store::open(&cx.state_dir, cx.outside.stops.as_ref())?;
    let now = cx.now();
    let (repo_id, workspace, rex_session): (String, PathBuf, Option<String>) = store
        .reader()
        .query_row(
            "SELECT repo_id, workspace_path, rex_session FROM threads WHERE thread_id = ?1",
            [thread_id],
            |row| {
                Ok((
                    row.get(0)?,
                    PathBuf::from(row.get::<_, String>(1)?),
                    row.get(2)?,
                ))
            },
        )
        .optional()
        .map_err(db("read the thread"))?
        .ok_or_else(|| Failure::new(2, "no_thread", format!("there is no thread {thread_id}")))?;

    // 1. Cancel a planned attempt. Ending one run leaves attempts alone.
    store.write(|tx| {
        if only.is_some() {
            return Ok(0);
        }
        tx.execute(
            "UPDATE sessions SET state = 'failed', end_reason = 'failed', ended_at = ?1
             WHERE thread_id = ?2 AND state = 'planned'",
            params![now, thread_id],
        )
        .map_err(db("cancel the attempt"))
    })?;

    // 2. List first.
    let runs: Vec<_> = live_runs(cx, &store, thread_id)?
        .into_iter()
        .filter(|(session, _, _)| only.is_none_or(|only| only == session))
        .collect();
    let mut listed: HashSet<ProcessId> = HashSet::new();
    for (_, process, _) in &runs {
        listed.insert(*process);
        descendants(cx, process.pid, &mut listed);
    }
    let socket = rex_server::spec(&cx.state_dir).socket;
    let mut connection = rex_session
        .as_ref()
        .and_then(|_| cx.outside.rex.connect(&socket, CALL_WAIT).ok());
    if which == Which::Session
        && let (Some(session), Some(connection)) = (&rex_session, connection.as_mut())
    {
        for pid in terminal_programs(connection.as_mut(), session) {
            if let Lookup::Found(info) = cx.outside.processes.lookup(pid) {
                listed.insert(info.id);
                descendants(cx, pid, &mut listed);
            }
        }
    }

    // 3. Ask Rex. Something already gone counts as closed.
    if let (Some(session), Some(connection)) = (&rex_session, connection.as_mut()) {
        match which {
            Which::Session => {
                let _ = connection.call("session.destroy", json!({ "session_id": session }));
            }
            Which::AgentOnly => {
                for (_, _, block) in &runs {
                    if let Some(block) = block {
                        let _ = connection.call(
                            "block.close",
                            json!({ "session_id": session, "block_id": block }),
                        );
                    }
                }
            }
        }
    }
    drop(connection);
    if which == Which::Session && rex_session.is_some() {
        store.write(|tx| {
            tx.execute(
                "UPDATE threads SET rex_session = NULL WHERE thread_id = ?1",
                [thread_id],
            )
            .map_err(db("forget the Rex session"))
        })?;
    }

    // 4. Wait, then signal what remains.
    let listed: Vec<ProcessId> = listed.into_iter().collect();
    let mut left = wait_gone(cx, &listed);
    let mut forced = None;
    for (signal, name) in [(Signal::Terminate, "terminate"), (Signal::Kill, "kill")] {
        if left.is_empty() {
            break;
        }
        // A process whose start time cannot be read is reported, never
        // signaled: its number may belong to another program by now.
        let running: Vec<ProcessId> = left
            .iter()
            .filter(|process| cx.outside.processes.liveness(**process) == Liveness::Running)
            .copied()
            .collect();
        if running.is_empty() {
            break;
        }
        forced = Some(name);
        for process in &running {
            cx.outside.processes.signal(*process, signal);
        }
        left = wait_gone(cx, &left);
    }
    let harness_alive = runs
        .iter()
        .find(|(_, process, _)| left.contains(process))
        .map(|(_, process, _)| process.pid);

    // 5. Look in the folder.
    let me = std::process::id() as i32;
    let left_in_folder: Vec<(i32, PathBuf)> = cx
        .outside
        .processes
        .all_pids()
        .into_iter()
        .filter(|pid| *pid != me)
        .filter_map(|pid| {
            let cwd = cx.outside.processes.cwd(pid)?;
            inside(&cwd, &workspace).then_some((pid, cwd))
        })
        .collect();

    let now = cx.now();
    // A launch that failed leaves a `failed` run; any other an `ended` one.
    let state = if end_reason == "failed" {
        "failed"
    } else {
        "ended"
    };
    let ended: Vec<String> = runs
        .iter()
        .filter(|(_, process, _)| !left.contains(process))
        .map(|(session, _, _)| session.clone())
        .collect();
    store.write(|tx| {
        for (session_id, process, _) in &runs {
            if left.contains(process) {
                continue;
            }
            // The harness's own `SessionEnd` hook may have recorded the end
            // first; then this changes nothing.
            tx.execute(
                "UPDATE sessions SET state = ?1, end_reason = ?2, ended_at = ?3
                 WHERE session_id = ?4 AND state IN ('claimed','running')",
                params![state, end_reason, now, session_id],
            )
            .map_err(db("end the session"))?;
        }
        record_event(
            tx,
            &Event {
                at: now,
                repo_id: Some(&repo_id),
                thread_id: Some(thread_id),
                actor: "kiki",
                kind: "terminals_ended",
                level: "silent",
                detail: json!({
                    "which": match which {
                        Which::Session => "session",
                        Which::AgentOnly => "agent",
                    },
                    "sessions": ended,
                    "forced": forced,
                    "why": why,
                    "left_in_folder": left_in_folder.iter().map(|(pid, _)| pid).collect::<Vec<_>>(),
                    "folder": workspace,
                }),
            },
        )?;
        Ok(())
    })?;
    if let Some(pid) = harness_alive {
        return Err(Failure::failed(
            crate::operations::HARNESS_ALIVE,
            format!(
                "the harness, process {pid}, may still be running after SIGKILL; kiki moved nothing"
            ),
        ));
    }
    Ok(Ended {
        sessions: ended,
        forced,
        left_in_folder,
    })
}

/// The thread's harness runs that may still be going: session row,
/// process, and terminal.
///
/// A row marked `claimed` or `running` counts. So does an ended or failed
/// row whose recorded process still runs, comparing its number and start
/// time: kiki was wrong that it ended, so a second harness may run for the
/// thread (`docs/reference/book/03-threads.md#repair`).
pub fn live_runs(
    cx: &Context<'_>,
    store: &Store,
    thread_id: &str,
) -> Result<Vec<(String, ProcessId, Option<String>)>, Failure> {
    let conn = store.reader();
    let mut statement = conn
        .prepare(
            "SELECT session_id, pid, start_time, rex_block, state FROM sessions
             WHERE thread_id = ?1 AND pid IS NOT NULL AND start_time IS NOT NULL
             ORDER BY attempt",
        )
        .map_err(db("list the thread's harnesses"))?;
    let rows: Vec<(String, ProcessId, Option<String>, String)> = statement
        .query_map([thread_id], |row| {
            Ok((
                row.get(0)?,
                ProcessId {
                    pid: row.get::<_, i64>(1)? as i32,
                    start_time: row.get(2)?,
                },
                row.get(3)?,
                row.get(4)?,
            ))
        })
        .map_err(db("list the thread's harnesses"))?
        .collect::<Result<_, _>>()
        .map_err(db("list the thread's harnesses"))?;
    Ok(rows
        .into_iter()
        .filter(|(_, process, _, state)| {
            matches!(state.as_str(), "claimed" | "running")
                || cx.outside.processes.liveness(*process) == Liveness::Running
        })
        .map(|(session, process, block, _)| (session, process, block))
        .collect())
}

/// Whether `path` is `folder` or inside it.
fn inside(path: &Path, folder: &Path) -> bool {
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    path.starts_with(folder)
}

/// Adds every process under `pid` to `found`.
fn descendants(cx: &Context<'_>, pid: i32, found: &mut HashSet<ProcessId>) {
    let mut queue = vec![pid];
    while let Some(parent) = queue.pop() {
        for child in cx.outside.processes.children(parent) {
            if found.insert(child) {
                queue.push(child.pid);
            }
        }
    }
}

/// How many terminals the Rex session `session` has, or 0 if Rex cannot
/// be asked.
pub fn count_terminals(cx: &Context<'_>, session: &str) -> usize {
    let socket = rex_server::spec(&cx.state_dir).socket;
    let Ok(mut connection) = cx.outside.rex.connect(&socket, CALL_WAIT) else {
        return 0;
    };
    connection
        .call("session.list_blocks", json!({ "session_id": session }))
        .ok()
        .and_then(|blocks| blocks["blocks"].as_array().map(Vec::len))
        .unwrap_or(0)
}

/// The program of each terminal in a Rex session, by process number.
fn terminal_programs(
    connection: &mut dyn crate::outside::rex::RexConnection,
    session: &str,
) -> Vec<i32> {
    let Ok(blocks) = connection.call("session.list_blocks", json!({ "session_id": session }))
    else {
        return Vec::new();
    };
    let ids: Vec<String> = blocks["blocks"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|block| block["block_id"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    ids.iter()
        .filter_map(|block| {
            let reply: Value = connection
                .call(
                    "com.superlogical.terminal.process",
                    json!({ "block_id": block }),
                )
                .ok()?;
            reply["child"]["pid"].as_i64().map(|pid| pid as i32)
        })
        .collect()
}

/// Waits until every listed process is gone, or [`END_WAIT_MS`] passes on
/// kiki's clock. Returns those not known to be gone: still running, or
/// [`Liveness::Unknown`]. Kiki never reports an unknown process gone
/// (`docs/reference/book/13-architecture/op-log-watcher.md#what-catch-up-looks-at`).
///
/// It tells the clock what it waits for, as `end_wait`, so a test moves
/// its fake clock only once kiki has started to wait. Moving it earlier
/// would be lost, like starting a stopwatch before the runner is on the
/// line.
fn wait_gone(cx: &Context<'_>, list: &[ProcessId]) -> Vec<ProcessId> {
    let until = cx.now() + END_WAIT_MS;
    let started = Instant::now();
    let mut told = false;
    let left = loop {
        let left: Vec<ProcessId> = list
            .iter()
            .filter(|process| cx.outside.processes.liveness(**process) != Liveness::Gone)
            .copied()
            .collect();
        // The real clock is a safety net for a test that never moves its
        // fake clock: it then fails slowly instead of hanging. With the
        // system clock both are the same.
        if left.is_empty() || cx.now() >= until || started.elapsed() >= SAFETY_NET {
            break left;
        }
        if !told {
            cx.outside.clock.waiting("end_wait", Some(until));
            told = true;
        }
        std::thread::sleep(cx.outside.clock.recheck_every().unwrap_or(POLL).min(POLL));
    };
    if told {
        cx.outside.clock.waiting("end_wait", None);
    }
    left
}

/// How long [`wait_gone`] waits by the real clock at most. See there.
const SAFETY_NET: Duration = Duration::from_secs(30);

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
