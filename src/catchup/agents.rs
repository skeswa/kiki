//! Catch-up's look at agents: launch attempts and harness processes. See
//! `docs/reference/book/13-architecture/op-log-watcher.md#what-catch-up-looks-at`.
//!
//! - A `planned` attempt past its deadline becomes `failed`. No launcher
//!   may claim it after that.
//! - A `claimed` or `running` row whose process is gone becomes `ended`.
//!   Kiki names a process by its number and its start time, because the
//!   system gives a dead program's number to a new one.
//!
//! First it asks whether the dedicated Rex server's process is gone
//! ([`crate::thread::rex_server`]). Agents that ended with their server
//! count as `stopped`, not as crashed.
//!
//! Every change is saved only if the row still holds what kiki read, like
//! a ticket that only the first person to show it can use. So ten callers
//! that notice one crash record one event.

use rusqlite::{Connection, Transaction, params};
use serde_json::json;

use crate::failure::Failure;
use crate::operations::{Context, Within};
use crate::outside::{Liveness, ProcessId};
use crate::store::{Event, Store, record_event};
use crate::thread::rex_server;

/// A live session row whose process is gone.
#[derive(Debug, Clone)]
pub(crate) struct Ended {
    pub session_id: String,
    pub thread_id: String,
    pub repo_id: String,
    pub process: ProcessId,
    /// The process started before the machine did, so a reboot ended it.
    pub reboot: bool,
    /// Its last hook was `SessionEnd`: the harness said it was ending, so
    /// this was no crash.
    pub said_goodbye: bool,
    /// An operation of its thread was running or being undone. Such an
    /// operation may be ending this very harness: it closes the terminal
    /// first and records the end after. Another caller that looks in
    /// between must not call that a crash.
    pub in_operation: bool,
}

/// Looks at the server, then at every launch attempt and harness process
/// within `within`, and saves what changed.
pub(crate) fn look(cx: &Context<'_>, store: &mut Store, within: &Within) -> Result<(), Failure> {
    rex_server::look(cx, store)?;

    let now = cx.now();
    let expired = planned_past_deadline(store.reader(), within, now)?;
    let ended = ended(cx, store.reader(), within)?;
    if expired.is_empty() && ended.is_empty() {
        return Ok(());
    }
    store.write(|tx| {
        for (session_id, thread_id, repo_id) in &expired {
            expire_attempt(tx, session_id, thread_id, repo_id, now)?;
        }
        for row in &ended {
            let reason = if row.said_goodbye || row.in_operation {
                "ended"
            } else if row.reboot {
                "reboot"
            } else {
                "crashed"
            };
            end_session(tx, row, reason, now)?;
        }
        Ok(())
    })
}

/// Ends a `planned` attempt whose deadline has passed. Returns false if a
/// launcher claimed it first: both are changes from `planned`, so the
/// database lets exactly one win.
pub(crate) fn expire_attempt(
    tx: &Transaction<'_>,
    session_id: &str,
    thread_id: &str,
    repo_id: &str,
    now: i64,
) -> Result<bool, Failure> {
    let changed = tx
        .execute(
            "UPDATE sessions SET state = 'failed', end_reason = 'failed', ended_at = ?1
             WHERE session_id = ?2 AND state = 'planned' AND deadline <= ?1",
            params![now, session_id],
        )
        .map_err(db("end a launch attempt"))?;
    if changed == 0 {
        return Ok(false);
    }
    record_event(
        tx,
        &Event {
            at: now,
            repo_id: Some(repo_id),
            thread_id: Some(thread_id),
            actor: "kiki",
            kind: "launch_failed",
            level: "silent",
            detail: json!({
                "session_id": session_id,
                "why": "no launcher claimed the attempt before its deadline",
            }),
        },
    )?;
    Ok(true)
}

/// Ends a live session row whose process is gone, with `end_reason`.
/// Returns false if the row changed since it was read.
pub(crate) fn end_session(
    tx: &Transaction<'_>,
    row: &Ended,
    end_reason: &str,
    now: i64,
) -> Result<bool, Failure> {
    let changed = tx
        .execute(
            "UPDATE sessions SET state = 'ended', end_reason = ?1, ended_at = ?2
             WHERE session_id = ?3 AND state IN ('claimed','running')
               AND pid = ?4 AND start_time = ?5",
            params![
                end_reason,
                now,
                row.session_id,
                row.process.pid,
                row.process.start_time
            ],
        )
        .map_err(db("end a session"))?;
    if changed == 0 {
        return Ok(false);
    }
    // Only a crash needs you. After a reboot or a server restart the agent
    // shows `stopped`, and one event elsewhere names them all.
    let (kind, level) = if end_reason == "crashed" {
        ("agent_crashed", "loud")
    } else {
        ("agent_ended", "silent")
    };
    record_event(
        tx,
        &Event {
            at: now,
            repo_id: Some(&row.repo_id),
            thread_id: Some(&row.thread_id),
            actor: "kiki",
            kind,
            level,
            detail: json!({
                "session_id": row.session_id,
                "pid": row.process.pid,
                "end_reason": end_reason,
            }),
        },
    )?;
    Ok(true)
}

/// Live session rows, within `within`, whose recorded process is gone. A
/// process kiki cannot read is never reported gone.
pub(crate) fn ended(
    cx: &Context<'_>,
    conn: &Connection,
    within: &Within,
) -> Result<Vec<Ended>, Failure> {
    let boot = cx.outside.processes.boot_time();
    let rows = live_rows(conn, within)?;
    Ok(rows
        .into_iter()
        .filter(|row| cx.outside.processes.liveness(row.process) == Liveness::Gone)
        .map(|mut row| {
            row.reboot = boot.is_some_and(|boot| row.process.start_time < boot);
            row
        })
        .collect())
}

fn live_rows(conn: &Connection, within: &Within) -> Result<Vec<Ended>, Failure> {
    let (filter, value) = scope(within);
    let sql = format!(
        "SELECT s.session_id, s.thread_id, t.repo_id, s.pid, s.start_time,
                s.last_hook IS 'SessionEnd',
                EXISTS (SELECT 1 FROM operations o WHERE o.thread_id = s.thread_id
                        AND o.state IN ('running','undoing'))
         FROM sessions s JOIN threads t ON t.thread_id = s.thread_id
         WHERE s.state IN ('claimed','running') AND {filter}"
    );
    let mut statement = conn.prepare(&sql).map_err(db("list live sessions"))?;
    statement
        .query_map([value], |row| {
            Ok(Ended {
                session_id: row.get(0)?,
                thread_id: row.get(1)?,
                repo_id: row.get(2)?,
                process: ProcessId {
                    pid: row.get(3)?,
                    start_time: row.get(4)?,
                },
                reboot: false,
                said_goodbye: row.get(5)?,
                in_operation: row.get(6)?,
            })
        })
        .map_err(db("list live sessions"))?
        .collect::<Result<_, _>>()
        .map_err(db("list live sessions"))
}

/// `planned` attempts past their deadline, as `(session, thread, repo)`.
fn planned_past_deadline(
    conn: &Connection,
    within: &Within,
    now: i64,
) -> Result<Vec<(String, String, String)>, Failure> {
    let (filter, value) = scope(within);
    let sql = format!(
        "SELECT s.session_id, s.thread_id, t.repo_id
         FROM sessions s JOIN threads t ON t.thread_id = s.thread_id
         WHERE s.state = 'planned' AND s.deadline <= ?2 AND {filter}"
    );
    let mut statement = conn.prepare(&sql).map_err(db("list launch attempts"))?;
    statement
        .query_map(params![value, now], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .map_err(db("list launch attempts"))?
        .collect::<Result<_, _>>()
        .map_err(db("list launch attempts"))
}

/// The SQL condition for `within`, with its one parameter as `?1`.
fn scope(within: &Within) -> (&'static str, String) {
    match within {
        Within::Thread(thread_id) => ("t.thread_id = ?1", thread_id.clone()),
        Within::Repos(ids) => (
            "t.repo_id IN (SELECT value FROM json_each(?1))",
            json!(ids).to_string(),
        ),
        Within::Everywhere => ("?1 IS NOT NULL", String::new()),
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
