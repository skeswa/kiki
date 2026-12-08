//! Counting a Claude Code agent's [subagents], and noticing ones that are
//! gone without saying so. See
//! `docs/reference/book/05-cascade.md#background-tasks-and-subagents`.
//!
//! Kiki counts a subagent from its `SubagentStart` hook to its
//! `SubagentStop` hook, as events in the `events` table. While one runs,
//! kiki does not move the thread's files, because the subagent may be
//! using them.
//!
//! A lost `SubagentStop` would leave the count stuck, like a library card
//! that shows a book still out after it came back. Then the thread would
//! never update again. So kiki also notes the last time each subagent's
//! own hooks came (each carries its `agent_id`). Once the main agent is at
//! `Stop`, a subagent with no hook for [`ASSUME_ENDED_AFTER_MS`] counts as
//! gone (D-0034). Kiki records a soft `subagent_assumed_ended` event, and
//! the update goes ahead.
//!
//! This is safe enough because a subagent that really works fires tool
//! hooks. If kiki is wrong and moves files under a quiet subagent, the
//! swap and the proof still lose no edit. The worst case is a subagent
//! that reads old code.
//!
//! No subagent outlives its session, so `SessionStart` (a resume,
//! `/clear`, or a compaction) and `SessionEnd` clear the count
//! ([`clear`]).
//!
//! [subagents]: https://code.claude.com/docs/en/sub-agents

use rusqlite::{Connection, Transaction, params};
use serde_json::json;

use crate::failure::Failure;
use crate::store::{Event, record_event, set_meta};

/// How long a subagent may go with no hook of its own before kiki takes it
/// for gone, once the main agent is at `Stop`: 30 minutes.
pub const ASSUME_ENDED_AFTER_MS: i64 = 30 * 60 * 1000;

/// One subagent that started and has not stopped.
struct Open {
    agent_id: Option<String>,
    /// The last hook that carried its `agent_id`, in milliseconds.
    last_seen: i64,
}

/// The `meta` key that holds when a subagent's last hook came.
fn seen_key(session_id: &str, agent_id: &str) -> String {
    format!("subagent.{session_id}.{agent_id}")
}

/// Notes that a hook carrying `agent_id` came now. Runs in the hook's own
/// transaction.
pub fn seen(
    tx: &Transaction<'_>,
    session_id: &str,
    agent_id: &str,
    now: i64,
) -> Result<(), Failure> {
    set_meta(tx, &seen_key(session_id, agent_id), &now.to_string())
}

/// Forgets a subagent's last hook, once it stopped or counts as gone.
pub fn forget(tx: &Transaction<'_>, session_id: &str, agent_id: &str) -> Result<(), Failure> {
    tx.execute(
        "DELETE FROM meta WHERE key = ?1",
        [seen_key(session_id, agent_id)],
    )
    .map_err(db("forget a subagent"))?;
    Ok(())
}

/// The subagents of this session that started and have not stopped, been
/// taken for gone, or been cleared.
fn open(conn: &Connection, thread_id: &str, session_id: &str) -> Result<Vec<Open>, Failure> {
    let mut statement = conn
        .prepare(
            "SELECT json_extract(detail, '$.agent_id') AS agent,
                    SUM(CASE kind WHEN 'subagent_started' THEN 1 ELSE -1 END),
                    MAX(at)
             FROM events
             WHERE thread_id = ?1
               AND kind IN ('subagent_started','subagent_stopped','subagent_assumed_ended')
               AND json_extract(detail, '$.session_id') = ?2
               AND seq > COALESCE((SELECT MAX(seq) FROM events
                   WHERE thread_id = ?1 AND kind = 'subagents_cleared'
                     AND json_extract(detail, '$.session_id') = ?2), 0)
             GROUP BY agent",
        )
        .map_err(db("count running subagents"))?;
    let rows: Vec<(Option<String>, i64, i64)> = statement
        .query_map(params![thread_id, session_id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .map_err(db("count running subagents"))?
        .collect::<Result<_, _>>()
        .map_err(db("count running subagents"))?;
    let mut found = Vec::new();
    for (agent_id, count, at) in rows {
        if count <= 0 {
            continue;
        }
        let hook: Option<i64> = match &agent_id {
            Some(agent_id) => crate::store::meta(conn, &seen_key(session_id, agent_id))?
                .and_then(|text| text.parse().ok()),
            None => None,
        };
        found.push(Open {
            agent_id,
            last_seen: hook.map_or(at, |hook| hook.max(at)),
        });
    }
    Ok(found)
}

/// How many subagents of this session are still running, as far as kiki
/// knows.
pub fn count(conn: &Connection, thread_id: &str, session_id: &str) -> Result<i64, Failure> {
    Ok(open(conn, thread_id, session_id)?.len() as i64)
}

/// Takes for gone each subagent of this session with no hook of its own
/// for [`ASSUME_ENDED_AFTER_MS`], and records a soft
/// `subagent_assumed_ended` event for each. Call it only when the main
/// agent is at `Stop`. Returns how many it took for gone.
pub fn assume_ended(
    tx: &Transaction<'_>,
    thread_id: &str,
    session_id: &str,
    now: i64,
) -> Result<i64, Failure> {
    let quiet: Vec<Open> = open(tx, thread_id, session_id)?
        .into_iter()
        .filter(|found| now - found.last_seen >= ASSUME_ENDED_AFTER_MS)
        .collect();
    if quiet.is_empty() {
        return Ok(0);
    }
    let repo_id: String = tx
        .query_row(
            "SELECT repo_id FROM threads WHERE thread_id = ?1",
            [thread_id],
            |row| row.get(0),
        )
        .map_err(db("read the thread"))?;
    for found in &quiet {
        let name = found.agent_id.as_deref().unwrap_or("unknown");
        record_event(
            tx,
            &Event {
                at: now,
                repo_id: Some(&repo_id),
                thread_id: Some(thread_id),
                actor: "kiki",
                kind: "subagent_assumed_ended",
                level: "soft",
                detail: json!({
                    "session_id": session_id,
                    "agent_id": found.agent_id,
                    "last_seen": found.last_seen,
                    "why": format!(
                        "assumed subagent {name} ended: no hook of its own for 30 minutes"
                    ),
                }),
            },
        )?;
        if let Some(agent_id) = &found.agent_id {
            forget(tx, session_id, agent_id)?;
        }
    }
    Ok(quiet.len() as i64)
}

/// Clears the session's subagent count, at `SessionStart` or `SessionEnd`:
/// no subagent outlives its session. Returns how many were counted.
pub fn clear(
    tx: &Transaction<'_>,
    repo_id: &str,
    thread_id: &str,
    session_id: &str,
    now: i64,
) -> Result<i64, Failure> {
    let counted = count(tx, thread_id, session_id)?;
    if counted > 0 {
        record_event(
            tx,
            &Event {
                at: now,
                repo_id: Some(repo_id),
                thread_id: Some(thread_id),
                actor: "kiki",
                kind: "subagents_cleared",
                level: "silent",
                detail: json!({"session_id": session_id, "count": counted}),
            },
        )?;
    }
    tx.execute(
        "DELETE FROM meta WHERE key LIKE ?1 ESCAPE '\\'",
        [format!(
            "subagent.{}.%",
            session_id.replace('%', "\\%").replace('_', "\\_")
        )],
    )
    .map_err(db("forget the subagents"))?;
    Ok(counted)
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
