//! What `kk hook <event>` writes down about an agent.
//!
//! A harness runs `kk hook` at each of its hooks, with the event's details
//! as JSON on standard input. This module only records: it saves the
//! harness's session id, the last hook, the agent's turn, and how much
//! background work is going on. It changes no files and starts no turn.
//! Updates, notes, and wakes build on these records later. See
//! `docs/reference/book/13-architecture/harness-adapter.md`.
//!
//! Every write is one short transaction. A hook that fails here ends with
//! code 0 anyway, and the next hook catches up
//! (`harness-adapter.md#hooks-never-block`).

use std::path::{Path, PathBuf};

use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::json;

use crate::config;
use crate::failure::Failure;
use crate::outside::Outside;
use crate::outside::harness::{Harness, HarnessKind, HookEvent, HookKind, HookOutput, HookReply};
use crate::store::{Event, Store, record_event};

/// The thread and its live harness run, as a hook needs them.
struct Live {
    thread_id: String,
    repo_id: String,
    slug: String,
    mode: String,
    harness: HarnessKind,
    workspace: PathBuf,
    base_change: String,
    parent: Option<String>,
    session_id: String,
    account: String,
    harness_session_id: Option<String>,
    turn: Option<String>,
}

/// Records one hook event for the thread named by `KIKI_THREAD`, and
/// returns what the hook should print.
///
/// Without `KIKI_THREAD`, or without a live run of that thread, the hook
/// is not one of kiki's agents and does nothing.
pub fn record(
    outside: &Outside,
    state_dir: &Path,
    store: &mut Store,
    event_name: &str,
    input: impl FnOnce() -> Vec<u8>,
) -> Result<HookOutput, Failure> {
    let Some(thread_id) = std::env::var("KIKI_THREAD")
        .ok()
        .filter(|id| !id.is_empty())
    else {
        return Ok(HookOutput::default());
    };
    let Some(live) = read_live(store, &thread_id)? else {
        return Ok(HookOutput::default());
    };
    let harness = outside.harness(live.harness);
    // An event kiki does not listen to, such as `wait` before the wake
    // step exists, or a payload it cannot read: nothing to record.
    let Ok(event) = harness.parse_hook(event_name, &input()) else {
        return Ok(HookOutput::default());
    };
    // A hook from another conversation than the one this run reported,
    // such as a second harness left in the same folder, is not this run's.
    // Only `SessionStart` may bring a new id, as after `/clear`.
    let other_session = matches!(
        (&live.harness_session_id, &event.session_id),
        (Some(known), Some(sent)) if known != sent
    );
    if other_session && !matches!(event.kind, HookKind::SessionStarted { .. }) {
        return Ok(HookOutput::default());
    }

    let now = outside.clock.now_ms();
    // Only a usage limit needs the settings, so the file is read only
    // then. A mistake in the file must not lose this record, so the
    // settings are read the forgiving way, with defaults for bad values.
    // The other accounts listed are named in the `usage_limit` event.
    let (limited_for, accounts) = match &event.kind {
        HookKind::StopFailed { error } if error.as_deref() == Some("rate_limit") => {
            match config::Config::read() {
                Ok(config) => {
                    let settings = config.settings(Some(&live.workspace));
                    (
                        settings.accounts.limited_for.as_millis() as i64,
                        super::accounts::listed(&settings, live.harness).to_vec(),
                    )
                }
                // No home folder: the documented default of 5 hours.
                Err(_) => (5 * 60 * 60 * 1000, Vec::new()),
            }
        }
        _ => (0, Vec::new()),
    };
    let folder_found = std::env::var_os(harness.account_variable()).map(PathBuf::from);
    store.write(|tx| {
        save(
            tx,
            harness,
            state_dir,
            &live,
            &event,
            event_name,
            now,
            Limit {
                lasts: limited_for,
                accounts: &accounts,
            },
            folder_found.as_deref(),
        )
    })?;

    let reply = match &event.kind {
        HookKind::SessionStarted { .. } => HookReply::Context(session_start_text(&live)),
        _ => HookReply::Nothing,
    };
    Ok(harness.reply(&event, &reply))
}

fn read_live(store: &Store, thread_id: &str) -> Result<Option<Live>, Failure> {
    store
        .reader()
        .query_row(
            "SELECT t.repo_id, t.slug, t.mode, t.harness, t.workspace_path, t.base_change,
                    p.slug, s.session_id, s.account, s.harness_session_id, s.turn
             FROM threads t
             JOIN sessions s ON s.thread_id = t.thread_id
                 AND s.state IN ('claimed','running')
             LEFT JOIN threads p ON p.thread_id = t.parent_id
             WHERE t.thread_id = ?1",
            [thread_id],
            |row| {
                let harness: String = row.get(3)?;
                Ok((
                    harness,
                    Live {
                        thread_id: thread_id.to_string(),
                        repo_id: row.get(0)?,
                        slug: row.get(1)?,
                        mode: row.get(2)?,
                        harness: HarnessKind::ClaudeCode,
                        workspace: PathBuf::from(row.get::<_, String>(4)?),
                        base_change: row.get(5)?,
                        parent: row.get(6)?,
                        session_id: row.get(7)?,
                        account: row.get(8)?,
                        harness_session_id: row.get(9)?,
                        turn: row.get(10)?,
                    },
                ))
            },
        )
        .optional()
        .map_err(db("read the thread's live run"))
        .map(|found| {
            found.and_then(|(harness, mut live)| {
                live.harness = HarnessKind::parse(&harness)?;
                Some(live)
            })
        })
}

/// Saves what one event says. Runs inside one transaction.
#[allow(clippy::too_many_arguments)]
fn save(
    tx: &Transaction<'_>,
    harness: &dyn Harness,
    state_dir: &Path,
    live: &Live,
    event: &HookEvent,
    event_name: &str,
    now: i64,
    limit: Limit<'_>,
    folder_found: Option<&Path>,
) -> Result<(), Failure> {
    let limited_for = limit.lasts;
    let session = live.session_id.as_str();
    let set = |sql: &str, extra: &[&dyn rusqlite::ToSql]| -> Result<(), Failure> {
        let mut values: Vec<&dyn rusqlite::ToSql> = vec![&session];
        values.extend_from_slice(extra);
        tx.execute(
            &format!("UPDATE sessions SET {sql} WHERE session_id = ?1"),
            values.as_slice(),
        )
        .map_err(db("record a hook"))?;
        Ok(())
    };
    // A hook inside a subagent: the main agent may be doing something else,
    // so it does not change the main agent's turn.
    let in_subagent = event.agent_id.is_some();

    match &event.kind {
        // `idle_prompt` and other notices are not a sign of anything kiki
        // tracks. Recording them as the last hook would hide a `Stop`, which
        // the idle rules look for (`05-cascade.md#idle-agents`).
        HookKind::Notified { kind } if kind.as_deref() != Some("permission_prompt") => {
            return Ok(());
        }
        _ => {}
    }
    set(
        "last_hook = ?2, last_hook_at = ?3",
        &[&event_name.to_string(), &now],
    )?;

    match &event.kind {
        HookKind::SessionStarted { source } => {
            set(
                "harness_session_id = COALESCE(?2, harness_session_id),
                 state = CASE WHEN state = 'claimed' THEN 'running' ELSE state END",
                &[&event.session_id],
            )?;
            // A new process has no background work yet. After `/clear` or a
            // compaction the same process goes on, and so may its work.
            if matches!(source.as_deref(), None | Some("startup") | Some("resume")) {
                set("background = 0, turn = COALESCE(turn, 'idle')", &[])?;
            }
            check_account_folder(tx, harness, state_dir, live, folder_found, now)?;
        }
        HookKind::PromptSubmitted { .. } => {
            set("turn = 'working', stop_error = NULL", &[])?;
        }
        HookKind::ToolBatchEnded { background_calls } => {
            if in_subagent {
                // Its `SubagentStart` normally counted it already. If not, a
                // subagent still means background work.
                set(
                    "background = CASE WHEN background IS NULL THEN NULL
                                  ELSE MAX(background, 1) END",
                    &[],
                )?;
            } else {
                let calls = *background_calls as i64;
                set("turn = 'working', background = background + ?2", &[&calls])?;
            }
        }
        HookKind::ToolUsed { .. } => {
            if !in_subagent {
                set("turn = 'working'", &[])?;
            }
        }
        HookKind::PermissionRequested => {
            blocked(tx, live, "permission_request", now)?;
            set("turn = 'blocked'", &[])?;
        }
        HookKind::Notified { .. } => {
            blocked(tx, live, "permission_prompt", now)?;
            set("turn = 'blocked'", &[])?;
        }
        HookKind::SubagentStarted => {
            subagent_event(tx, live, event, "subagent_started", now)?;
            set("background = background + 1", &[])?;
        }
        HookKind::SubagentStopped => {
            subagent_event(tx, live, event, "subagent_stopped", now)?;
            set("background = MAX(background - 1, 0)", &[])?;
        }
        HookKind::Stopped {
            last_message,
            background_tasks,
            ..
        } => {
            // Claude Code lists the background tasks at `Stop`, so the
            // count starts again from that list, plus subagents still
            // running (issue #6). If the list also names subagents, they
            // count twice, which only makes kiki wait longer. Codex gives
            // no list, so the count becomes unknown.
            let background = match background_tasks {
                Some(tasks) => Some(*tasks as i64 + live_subagents(tx, live)?),
                None => None,
            };
            set(
                "turn = 'finished', stop_error = NULL, background = ?2",
                &[&background],
            )?;
            tx.execute(
                "UPDATE threads SET result = json_set(COALESCE(result, '{}'),
                   '$.last_message', ?2, '$.session_id', ?3, '$.at', ?4)
                 WHERE thread_id = ?1",
                params![live.thread_id, last_message, session, now],
            )
            .map_err(db("store the last message"))?;
            // A turn that ends well under an account lifts its limit mark
            // (`harness-adapter.md#at-a-usage-limit`).
            tx.execute(
                "DELETE FROM account_limits WHERE harness = ?1 AND account = ?2",
                params![live.harness.as_str(), live.account],
            )
            .map_err(db("lift a limit mark"))?;
        }
        HookKind::StopFailed { error } => {
            set("turn = 'blocked', stop_error = ?2", &[error])?;
            stopped_by_error(tx, live, error.as_deref(), &limit, now)?;
            if error.as_deref() == Some("rate_limit") {
                // The hook gives no reset time, so the mark lasts
                // `[accounts] limited_for`. A newer limit replaces it.
                tx.execute(
                    "INSERT INTO account_limits (harness, account, seen_at, until, session_id)
                     VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT (harness, account) DO UPDATE SET
                       seen_at = excluded.seen_at, until = excluded.until,
                       session_id = excluded.session_id",
                    params![
                        live.harness.as_str(),
                        live.account,
                        now,
                        now + limited_for,
                        session
                    ],
                )
                .map_err(db("save a limit mark"))?;
            }
        }
        // The last hook is enough: catch-up reads it when the process is
        // gone, and then counts the end as clean rather than a crash.
        HookKind::SessionEnded { .. } => {}
    }
    Ok(())
}

/// What a usage limit needs from the settings.
struct Limit<'a> {
    /// How long a limit mark lasts, in milliseconds.
    lasts: i64,
    /// The accounts listed for the thread's harness.
    accounts: &'a [String],
}

/// Raises an attention event once when a turn ends with an error: a
/// `usage_limit` for a usage limit, or `agent_blocked` for any other error
/// (`docs/reference/book/12-observability.md#attention-events`). A second
/// report of the same cut-off turn raises nothing.
///
/// This build never hands a thread to another account, so a usage limit
/// always says "kiki did not move the thread". It names the command that
/// would, for each other listed account with no limit mark.
fn stopped_by_error(
    tx: &Transaction<'_>,
    live: &Live,
    error: Option<&str>,
    limit: &Limit<'_>,
    now: i64,
) -> Result<(), Failure> {
    if live.turn.as_deref() == Some("blocked") {
        return Ok(());
    }
    let (kind, detail) = if error == Some("rate_limit") {
        let mut next = Vec::new();
        for account in limit.accounts {
            if *account == live.account {
                continue;
            }
            let marked: bool = tx
                .query_row(
                    "SELECT EXISTS (SELECT 1 FROM account_limits
                       WHERE harness = ?1 AND account = ?2 AND until > ?3)",
                    params![live.harness.as_str(), account, now],
                    |row| row.get(0),
                )
                .map_err(db("read the limit marks"))?;
            if !marked {
                next.push(format!("kk restart {} --account {account}", live.slug));
            }
        }
        (
            "usage_limit",
            json!({
                "session_id": live.session_id,
                "account": live.account,
                "moved": false,
                "next": next,
            }),
        )
    } else {
        (
            "agent_blocked",
            json!({
                "session_id": live.session_id,
                "why": format!("the turn ended with an error: {}", error.unwrap_or("unknown")),
            }),
        )
    };
    record_event(
        tx,
        &Event {
            at: now,
            repo_id: Some(&live.repo_id),
            thread_id: Some(&live.thread_id),
            actor: "kiki",
            kind,
            level: "loud",
            detail,
        },
    )?;
    Ok(())
}

/// Raises `agent_blocked` once when an agent starts to wait on a
/// permission prompt. A second report of the same wait raises nothing.
fn blocked(tx: &Transaction<'_>, live: &Live, why: &str, now: i64) -> Result<(), Failure> {
    if live.turn.as_deref() == Some("blocked") {
        return Ok(());
    }
    record_event(
        tx,
        &Event {
            at: now,
            repo_id: Some(&live.repo_id),
            thread_id: Some(&live.thread_id),
            actor: "kiki",
            kind: "agent_blocked",
            level: "loud",
            detail: json!({"session_id": live.session_id, "why": why}),
        },
    )?;
    Ok(())
}

/// Keeps a record of each subagent that starts or stops, so `Stop` can
/// count the ones still running (issue #6). The schema has one number for
/// background work, and these events keep the subagents' part of it apart.
fn subagent_event(
    tx: &Transaction<'_>,
    live: &Live,
    event: &HookEvent,
    kind: &str,
    now: i64,
) -> Result<(), Failure> {
    record_event(
        tx,
        &Event {
            at: now,
            repo_id: Some(&live.repo_id),
            thread_id: Some(&live.thread_id),
            actor: "kiki",
            kind,
            level: "silent",
            detail: json!({"session_id": live.session_id, "agent_id": event.agent_id}),
        },
    )?;
    Ok(())
}

/// How many subagents of this run have started and not stopped.
fn live_subagents(tx: &Transaction<'_>, live: &Live) -> Result<i64, Failure> {
    tx.query_row(
        "SELECT COUNT(*) FROM (
           SELECT SUM(CASE kind WHEN 'subagent_started' THEN 1 ELSE -1 END) AS open
           FROM events
           WHERE thread_id = ?1 AND kind IN ('subagent_started','subagent_stopped')
             AND json_extract(detail, '$.session_id') = ?2
           GROUP BY json_extract(detail, '$.agent_id'))
         WHERE open > 0",
        params![live.thread_id, live.session_id],
        |row| row.get(0),
    )
    .map_err(db("count running subagents"))
}

/// Records `wrong_account_folder` if the harness did not get its
/// account's folder. Kiki ends nothing; `kk restart` starts it again
/// with the right one (`harness-adapter.md#launching-under-an-account`).
fn check_account_folder(
    tx: &Transaction<'_>,
    harness: &dyn Harness,
    state_dir: &Path,
    live: &Live,
    found: Option<&Path>,
    now: i64,
) -> Result<(), Failure> {
    let wanted = harness.account_folder(state_dir, &live.account);
    // Compare with links resolved, as `/tmp` is `/private/tmp` on a Mac.
    let same = |a: &Path, b: &Path| {
        a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
    };
    let right = match (&wanted, found) {
        (None, None) => true,
        (Some(wanted), Some(found)) => same(wanted, found),
        _ => false,
    };
    if right {
        return Ok(());
    }
    // A compaction runs this hook again in the same process. One event
    // for each run is enough.
    let already: bool = tx
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM events
               WHERE thread_id = ?1 AND kind = 'wrong_account_folder'
                 AND json_extract(detail, '$.session_id') = ?2)",
            params![live.thread_id, live.session_id],
            |row| row.get(0),
        )
        .map_err(db("look for an earlier warning"))?;
    if already {
        return Ok(());
    }
    record_event(
        tx,
        &Event {
            at: now,
            repo_id: Some(&live.repo_id),
            thread_id: Some(&live.thread_id),
            actor: "kiki",
            kind: "wrong_account_folder",
            level: "silent",
            detail: json!({
                "session_id": live.session_id,
                "account": live.account,
                "variable": harness.account_variable(),
                "wanted": wanted,
                "found": found,
            }),
        },
    )?;
    Ok(())
}

/// The short text an agent gets when its session starts, and again after
/// a resume, `/clear`, or a compaction. Its points come from
/// `docs/reference/book/13-architecture/harness-adapter.md#session-start`.
fn session_start_text(live: &Live) -> String {
    let base = match &live.parent {
        Some(parent) => format!("the newest finished revision of the thread {parent}"),
        None => "trunk".to_string(),
    };
    let short = &live.base_change[..live.base_change.len().min(12)];
    let mut text = format!(
        "This session runs in the kiki thread {slug}. Its jj workspace is {workspace}. \
         Its base is {base} (change {short}).\n\
         \n\
         - A described revision below @ is offered to this thread's children. \
         Run `kk done -m \"<what and why>\"` to make one when a piece of work is finished.\n\
         - Never run `jj workspace update-stale`. When jj says the workspace is stale, \
         run `kk sync`, and run it alone.\n\
         - Files may change between your steps when the base moves. A note will name them.\n\
         - End by stopping. The owner or the parent thread closes this thread.",
        slug = live.slug,
        workspace = live.workspace.display(),
    );
    if live.mode == "autonomous" {
        text.push_str(
            "\n- This thread is autonomous. You may start helper threads below it with \
             `kk new`, and use `kk prompt`, `kk close`, `kk reopen`, `kk restart`, and \
             `kk repair` on the threads you or your helpers started. You may always read \
             with `kk ls`, `kk log`, `kk status`, and `kk events`, and wait with `kk wait`.",
        );
    } else {
        text.push_str(
            "\n- This thread is guarded. You may read with `kk ls`, `kk log`, `kk status`, \
             and `kk events`, wait with `kk wait`, and run `kk done` and `kk sync` here. \
             You may not start or close other threads.",
        );
    }
    text
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
