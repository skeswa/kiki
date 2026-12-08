//! Wakes: starting a turn in an agent that is not working. See
//! `docs/reference/book/13-architecture/harness-adapter.md#starting-a-turn`,
//! [D-0027](https://github.com/skeswa/kiki/blob/main/journal/decisions/0027-start-turns-through-the-harness.md),
//! and the `wakes` table in `docs/reference/book/13-architecture/schema.md#wakes`.
//!
//! A wake is like an envelope. Messages for one thread wait in it
//! ([`join`]) until the watcher mails it ([`run`]). Mailing it moves the
//! row from `waiting` to `sent`, which is a claim: two callers cannot
//! both send one. There is one open envelope per thread, which the
//! database's `one_open_wake` index enforces.
//!
//! Each harness has its own route, and both have the same fallback:
//!
//! | Route    | Claude Code                                    | Codex                       |
//! | -------- | ---------------------------------------------- | --------------------------- |
//! | own      | the waiting `Stop` hook, `kk hook wait` ([`wait_at_stop`]) | `codex queue`   |
//! | fallback | end the idle harness and resume the conversation with the message | the same |
//!
//! Kiki never types into a terminal: typed text could land in a
//! permission question or in another program.
//!
//! A wake counts as delivered when the session's next hook shows a new
//! turn ([`confirm`]). A prompt must carry one of the wake's marks, such
//! as `[kiki message m-4]`. A wake that the waiting hook handed over may
//! never show up as a prompt, so there any later hook of the turn counts.
//! A route that says "accepted" proves nothing.
//!
//! A wake that shows no new turn within `[wake] timeout` is tried again,
//! up to `[wake] attempts` times, and then by the fallback. Only Codex
//! tries its own route again: Claude Code's waiting hook ends when it
//! hands a wake over, so a lost one goes straight to the fallback. If the
//! fallback shows nothing either, or fails, kiki gives up and raises
//! `delivery_failed`. A message may so arrive twice, but it never
//! silently disappears.
//!
//! None of the routes is proven against the real harnesses yet
//! (observation 9 in `docs/reference/book/15-build-sequencing.md`). The
//! scripted harness follows the book.

use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};

use crate::config::{self, Handoff};
use crate::failure::Failure;
use crate::operations::Context;
use crate::outside::harness::HarnessKind;
use crate::outside::{Liveness, ProcessId};
use crate::store::{self, Event, Store, new_id, record_event};
use crate::update::moment::{self, Verdict};

/// The `[wake]` settings, in milliseconds.
#[derive(Debug, Clone, Copy)]
pub struct Settings {
    pub attempts: i64,
    pub timeout: i64,
    pub restart_after: i64,
}

/// The `[wake]` settings for a repo. A mistake in the file, or no home
/// folder, gives the documented defaults.
pub fn settings(root: &Path) -> Settings {
    let read = config::Config::read()
        .ok()
        .map(|config| config.settings(Some(root)).wake);
    match read {
        Some(wake) => Settings {
            attempts: i64::from(wake.attempts.max(1)),
            timeout: wake.timeout.as_millis() as i64,
            restart_after: wake.restart_after.as_millis() as i64,
        },
        None => Settings {
            attempts: 3,
            timeout: 60_000,
            restart_after: 600_000,
        },
    }
}

/// A thread's open wake: `waiting` or `sent`.
#[derive(Debug, Clone)]
pub struct Open {
    pub wake_id: String,
    pub thread_id: String,
    pub state: String,
    /// `harness` or `restart`, once kiki chose one.
    pub route: Option<String>,
    /// Set for a handoff: the account the new run uses.
    pub account: Option<String>,
    pub attempts: i64,
    pub sent_at: Option<i64>,
    /// While Rex.app shows the terminal, a restart waits until then.
    pub restart_ok: Option<i64>,
}

/// The thread's open wake, if any.
pub fn open(conn: &Connection, thread_id: &str) -> Result<Option<Open>, Failure> {
    conn.query_row(
        "SELECT wake_id, thread_id, state, route, account, attempts, sent_at, restart_ok
         FROM wakes WHERE thread_id = ?1 AND state IN ('waiting','sent')",
        [thread_id],
        read_open,
    )
    .optional()
    .map_err(db("read the thread's wake"))
}

fn read_open(row: &rusqlite::Row<'_>) -> rusqlite::Result<Open> {
    Ok(Open {
        wake_id: row.get(0)?,
        thread_id: row.get(1)?,
        state: row.get(2)?,
        route: row.get(3)?,
        account: row.get(4)?,
        attempts: row.get(5)?,
        sent_at: row.get(6)?,
        restart_ok: row.get(7)?,
    })
}

/// Joins a stored note to the thread's waiting wake, and makes a new
/// waiting wake if none is open. Returns the wake, or `None` while an
/// earlier wake is on its way: a `sent` wake is closed, so the note waits
/// for it to end and then gets a new one ([`run`] does that).
pub fn join(
    tx: &Transaction<'_>,
    thread_id: &str,
    note_id: &str,
    now: i64,
) -> Result<Option<String>, Failure> {
    let wake_id = match open(tx, thread_id)? {
        Some(open) if open.state == "waiting" => open.wake_id,
        Some(_) => return Ok(None),
        None => {
            let wake_id = new_id();
            tx.execute(
                "INSERT INTO wakes (wake_id, thread_id, state, created_at)
                 VALUES (?1, ?2, 'waiting', ?3)",
                params![wake_id, thread_id, now],
            )
            .map_err(db("save a wake"))?;
            wake_id
        }
    };
    tx.execute(
        "UPDATE notes SET wake_id = ?1 WHERE note_id = ?2",
        params![wake_id, note_id],
    )
    .map_err(db("join a note to its wake"))?;
    Ok(Some(wake_id))
}

/// What a wake says, and the marks that show that it arrived.
#[derive(Debug, Clone, Default)]
pub struct Message {
    pub text: String,
    pub marks: Vec<String>,
}

/// The message of a wake: each of its notes, oldest first. A message from
/// `kk prompt` gets its id in front, as `[kiki message m-4] ...`; other
/// notes already start with their own id. A handoff starts with kiki's
/// own short message. The id lets an agent that reads one twice tell.
pub fn message(conn: &Connection, wake: &Open) -> Result<Message, Failure> {
    let mut message = Message::default();
    let mut parts = Vec::new();
    if let Some(account) = &wake.account {
        let mark = format!("[kiki handoff {}]", short(&wake.wake_id));
        parts.push(format!(
            "{mark} A usage limit ended the last turn. This conversation now runs under \
             the account {account}. Continue where you stopped."
        ));
        message.marks.push(mark);
    }
    let mut statement = conn
        .prepare(
            "SELECT note_id, kind, text FROM notes WHERE wake_id = ?1
             ORDER BY created_at, rowid",
        )
        .map_err(db("read a wake's notes"))?;
    let notes = statement
        .query_map([&wake.wake_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .map_err(db("read a wake's notes"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(db("read a wake's notes"))?;
    for (note_id, kind, text) in notes {
        if kind == "prompt" {
            let mark = format!("[kiki message {note_id}]");
            parts.push(format!("{mark} {text}"));
            message.marks.push(mark);
        } else {
            // Other notes begin with their own id, such as `[kiki note 3f9a]`.
            if let Some(end) = text.find(']').filter(|_| text.starts_with("[kiki ")) {
                message.marks.push(text[..=end].to_string());
            }
            parts.push(text);
        }
    }
    message.text = parts.join("\n\n");
    Ok(message)
}

/// The last 4 characters of an id, as kiki's notes show them.
fn short(id: &str) -> &str {
    &id[id.len().saturating_sub(4)..]
}

/// Called by a hook of the main agent, in the hook's own transaction,
/// when it shows a turn: a prompt, a batch, a tool, a `Stop`, an error
/// that ended a turn, or a permission question. If the thread's `sent`
/// wake reached this session, it is delivered.
///
/// A prompt counts when it carries one of the wake's marks. Any such hook
/// counts after the waiting hook of this session handed the wake over,
/// because a wake by `asyncRewake` never shows up as a prompt
/// (`harness-adapter.md#knowing-that-it-arrived`).
pub fn confirm(
    tx: &Transaction<'_>,
    thread_id: &str,
    session_id: &str,
    prompt: Option<&str>,
    now: i64,
) -> Result<(), Failure> {
    let Some(wake) = open(tx, thread_id)? else {
        return Ok(());
    };
    if wake.state != "sent" {
        return Ok(());
    }
    let carried = match prompt {
        Some(prompt) => message(tx, &wake)?
            .marks
            .iter()
            .any(|mark| prompt.contains(mark.as_str())),
        None => false,
    };
    let how = if carried {
        "prompt"
    } else if handed_over(tx, &wake.wake_id, Some(session_id))? {
        "turn"
    } else {
        return Ok(());
    };
    tx.execute(
        "UPDATE wakes SET state = 'delivered', ended_at = ?2 WHERE wake_id = ?1 AND state = 'sent'",
        params![wake.wake_id, now],
    )
    .map_err(db("mark a wake delivered"))?;
    // Its notes reached the agent with it, so no hook gives them again.
    tx.execute(
        "UPDATE notes SET attempts = attempts + 1, given_session = ?2,
           given_at = COALESCE(given_at, ?3), seen_at = COALESCE(seen_at, ?3)
         WHERE wake_id = ?1",
        params![wake.wake_id, session_id, now],
    )
    .map_err(db("mark a wake's notes given"))?;
    event(
        tx,
        &wake,
        "wake_delivered",
        "silent",
        json!({
            "wake_id": wake.wake_id,
            "route": wake.route,
            "attempts": wake.attempts,
            "session_id": session_id,
            "seen_in": how,
        }),
        now,
    )
}

/// Whether a waiting hook handed this wake over, for its newest try, in
/// `session_id` if one is named.
fn handed_over(
    conn: &Connection,
    wake_id: &str,
    session_id: Option<&str>,
) -> Result<bool, Failure> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM events e JOIN wakes w
           ON w.wake_id = json_extract(e.detail, '$.wake_id')
         WHERE e.kind = 'wake_handed' AND w.wake_id = ?1
           AND json_extract(e.detail, '$.attempt') = w.attempts
           AND (?2 IS NULL OR json_extract(e.detail, '$.session_id') = ?2))",
        params![wake_id, session_id],
        |row| row.get(0),
    )
    .map_err(db("look for a handed-over wake"))
}

// The waiting hook.

/// The `meta` key that names the newest waiting hook of a session.
fn waiter_key(session_id: &str) -> String {
    format!("wait.{session_id}")
}

/// How often the waiting hook looks at the database. It is real time,
/// not the clock's: the hook runs in the background, and nothing waits
/// for it.
const WAITER_POLL: Duration = Duration::from_millis(20);

/// How long a waiting hook waits, by kiki's clock. Kiki gives the hook a
/// limit of 86,400 seconds; it ends by itself an hour before that, so the
/// harness never has to kill it.
const WAITER_LIMIT_MS: i64 = 23 * 60 * 60 * 1000;

/// `kk hook wait`: the second `Stop` hook of Claude Code, marked
/// `asyncRewake`. It runs in the background and waits for a wake. Then it
/// records the agent as `working` and returns the wake's text; the caller
/// prints it and exits with 2, which wakes the agent
/// (`harness-adapter.md#the-native-route`).
///
/// Each `Stop` starts a new one, so the newest one names itself in the
/// `meta` table. An older one sees that it was replaced and returns
/// `None`, as it does when its run ended, when the database is gone, or
/// after [`WAITER_LIMIT_MS`].
pub fn wait_at_stop(cx: &Context<'_>, store: &mut Store, thread_id: &str) -> Option<String> {
    let me = cx.outside.processes.this_process()?;
    let session_id = live_session(store.reader(), thread_id).ok()??.session_id;
    let token = new_id();
    let key = waiter_key(&session_id);
    let mine = json!({"pid": me.pid, "start_time": me.start_time, "token": token}).to_string();
    store.write(|tx| store::set_meta(tx, &key, &mine)).ok()?;
    let started = cx.now();
    let database = cx.state_dir.join("state.db");
    loop {
        if !database.is_file() || cx.now() >= started + WAITER_LIMIT_MS {
            return None;
        }
        match store::meta(store.reader(), &key) {
            Ok(Some(text)) if text == mine => {}
            _ => return None,
        }
        match live_session(store.reader(), thread_id) {
            Ok(Some(live)) if live.session_id == session_id => {}
            _ => return None,
        }
        if let Ok(Some(text)) = hand_over(cx, store, thread_id, &session_id) {
            return Some(text);
        }
        std::thread::sleep(WAITER_POLL);
    }
}

/// Takes a `sent` wake for the waiting hook, once for each try. In one
/// transaction it marks the agent `working`, so no update takes the woken
/// agent for an idle one, and records `wake_handed`, which [`confirm`]
/// reads.
fn hand_over(
    cx: &Context<'_>,
    store: &mut Store,
    thread_id: &str,
    session_id: &str,
) -> Result<Option<String>, Failure> {
    let Some(wake) = open(store.reader(), thread_id)? else {
        return Ok(None);
    };
    if wake.state != "sent"
        || wake.route.as_deref() != Some("harness")
        || handed_over(store.reader(), &wake.wake_id, None)?
    {
        return Ok(None);
    }
    let now = cx.now();
    store.write(|tx| {
        // Read again inside the transaction: the wake may have moved on.
        let Some(again) = open(tx, thread_id)? else {
            return Ok(None);
        };
        if again.wake_id != wake.wake_id
            || again.state != "sent"
            || again.attempts != wake.attempts
            || handed_over(tx, &wake.wake_id, None)?
        {
            return Ok(None);
        }
        // Never start a turn on half-moved files: an update or a fold that
        // moves this thread's files goes first
        // (`02-invariants.md`, "Files change only at safe moments").
        if crate::thread::hooks::moving(tx, thread_id)? {
            return Ok(None);
        }
        let text = message(tx, &again)?.text;
        let (turn, last_hook_at): (Option<String>, Option<i64>) = tx
            .query_row(
                "SELECT turn, last_hook_at FROM sessions WHERE session_id = ?1",
                [session_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(db("read the session"))?;
        tx.execute(
            "UPDATE sessions SET turn = 'working' WHERE session_id = ?1",
            [session_id],
        )
        .map_err(db("mark the agent working"))?;
        // The hook time it had, so a later try can tell that no hook came
        // since this hand-over ([`woken_only`]).
        event(
            tx,
            &again,
            "wake_handed",
            "silent",
            json!({
                "wake_id": again.wake_id,
                "attempt": again.attempts,
                "session_id": session_id,
                "turn_before": turn,
                "last_hook_at": last_hook_at,
            }),
            now,
        )?;
        Ok(Some(text))
    })
}

/// Whether the newest waiting hook of a session still runs.
fn waiter_runs(cx: &Context<'_>, conn: &Connection, session_id: &str) -> Result<bool, Failure> {
    let Some(text) = store::meta(conn, &waiter_key(session_id))? else {
        return Ok(false);
    };
    let Ok(found) = serde_json::from_str::<Value>(&text) else {
        return Ok(false);
    };
    let (Some(pid), Some(start_time)) = (found["pid"].as_i64(), found["start_time"].as_i64())
    else {
        return Ok(false);
    };
    let process = ProcessId {
        pid: pid as i32,
        start_time,
    };
    Ok(cx.outside.processes.liveness(process) == Liveness::Running)
}

// Sending.

/// A thread's live harness run, as the wake step needs it.
#[derive(Debug, Clone)]
struct Live {
    session_id: String,
    state: String,
    harness: HarnessKind,
    account: String,
    harness_session_id: Option<String>,
    turn: Option<String>,
    last_hook: Option<String>,
    last_hook_at: Option<i64>,
    stop_error: Option<String>,
    rex_block: Option<String>,
    rex_session: Option<String>,
    root: std::path::PathBuf,
}

fn live_session(conn: &Connection, thread_id: &str) -> Result<Option<Live>, Failure> {
    conn.query_row(
        "SELECT s.session_id, s.state, t.harness, s.account, s.harness_session_id, s.turn,
                s.last_hook, s.stop_error, s.rex_block, t.rex_session, r.root_path,
                s.last_hook_at
         FROM sessions s JOIN threads t USING (thread_id) JOIN repos r ON r.repo_id = t.repo_id
         WHERE s.thread_id = ?1 AND s.state IN ('planned','claimed','running')",
        [thread_id],
        |row| {
            Ok((
                row.get::<_, String>(2)?,
                Live {
                    session_id: row.get(0)?,
                    state: row.get(1)?,
                    harness: HarnessKind::ClaudeCode,
                    account: row.get(3)?,
                    harness_session_id: row.get(4)?,
                    turn: row.get(5)?,
                    last_hook: row.get(6)?,
                    stop_error: row.get(7)?,
                    rex_block: row.get(8)?,
                    rex_session: row.get(9)?,
                    root: std::path::PathBuf::from(row.get::<_, String>(10)?),
                    last_hook_at: row.get(11)?,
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

impl Live {
    /// Whether a usage limit ended the agent's last turn, which a handoff
    /// waits for in the place of `Stop` (`harness-adapter.md#at-a-usage-limit`).
    fn at_limit(&self) -> bool {
        self.last_hook.as_deref() == Some("StopFailure")
            && self.turn.as_deref() == Some("blocked")
            && self.stop_error.as_deref() == Some("rate_limit")
    }

    /// Whether the agent's turn is over, so a wake may start the next.
    /// A working agent gets the message when its turn ends
    /// (`09-commands.md#kk-prompt`).
    fn between_turns(&self) -> bool {
        matches!(self.last_hook.as_deref(), Some("Stop" | "SessionStart"))
            && matches!(self.turn.as_deref(), Some("idle" | "finished"))
    }
}

/// Whether the agent counts as `working` only because this wake's route
/// marked it so, and no hook came since. Kiki keeps that mark until a
/// hook proves otherwise, so no update takes the woken agent for an idle
/// one, even when the turn shows nothing for a long time
/// (`05-cascade.md#idle-agents`). Only this wake's own next try, or its
/// fallback, may go on from there, after `[wake] timeout`.
fn woken_only(conn: &Connection, wake: &Open, live: &Live) -> Result<bool, Failure> {
    if live.turn.as_deref() != Some("working")
        || !matches!(live.last_hook.as_deref(), Some("Stop" | "SessionStart"))
    {
        return Ok(false);
    }
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM events WHERE kind IN ('wake_handed','wake_queued')
           AND json_extract(detail, '$.wake_id') = ?1
           AND json_extract(detail, '$.session_id') = ?2
           AND json_extract(detail, '$.last_hook_at') IS ?3)",
        params![wake.wake_id, live.session_id, live.last_hook_at],
        |row| row.get(0),
    )
    .map_err(db("look for a wake that marked the agent working"))
}

/// The watcher's wake step for every thread with an open wake or a
/// message that waits for one. Returns one warning for each thread that
/// failed.
pub fn run_all(cx: &Context<'_>, store: &mut Store) -> Result<Vec<String>, Failure> {
    let threads: Vec<(String, String)> = {
        let conn = store.reader();
        let mut statement = conn
            .prepare(
                "SELECT t.thread_id, t.slug FROM threads t
                 WHERE t.lifecycle IN ('active','proposed','arrived')
                   AND (EXISTS (SELECT 1 FROM wakes w WHERE w.thread_id = t.thread_id
                          AND w.state IN ('waiting','sent'))
                     OR EXISTS (SELECT 1 FROM notes n WHERE n.thread_id = t.thread_id
                          AND n.kind = 'prompt' AND n.wake_id IS NULL AND n.given_at IS NULL
                          AND n.seen_at IS NULL AND n.gave_up_at IS NULL))
                 ORDER BY t.created_at, t.thread_id",
            )
            .map_err(db("list the open wakes"))?;
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(db("list the open wakes"))?
            .collect::<Result<_, _>>()
            .map_err(db("list the open wakes"))?
    };
    let mut warnings = Vec::new();
    for (thread_id, slug) in threads {
        if let Err(failure) = run(cx, store, &thread_id) {
            warnings.push(format!("could not wake {slug}: {}", failure.message));
        }
    }
    Ok(warnings)
}

/// One pass of the wake step for one thread: gathers messages that came
/// while a wake was on its way, sends a waiting wake by its route when the
/// agent is between turns, and tries again or falls back when a sent one
/// showed nothing in time.
pub fn run(cx: &Context<'_>, store: &mut Store, thread_id: &str) -> Result<(), Failure> {
    let Some(live) = live_session(store.reader(), thread_id)? else {
        // With no harness, the next start of one carries the messages
        // (`launch::give_prompt`). The one exception is a restart for a
        // wake that a crash cut short after it ended the old harness.
        return again_after_crash(cx, store, thread_id);
    };
    if live.state != "running" {
        return Ok(());
    }
    gather(cx, store, thread_id)?;
    let Some(wake) = open(store.reader(), thread_id)? else {
        return Ok(());
    };
    if wake.state == "waiting" && read_already(cx, store, &wake)? {
        return Ok(());
    }
    let settings = settings(&live.root);
    match wake.state.as_str() {
        "sent" => after_sending(cx, store, wake, settings),
        _ => send(cx, store, &live, wake, settings),
    }
}

/// A waiting wake whose notes the agent already read at its hooks, as a
/// parent in a turn reads its children's results at its next tool batch.
/// Sending it would only repeat them, so it ends as delivered. A handoff
/// is never read this way: it must restart the agent.
fn read_already(cx: &Context<'_>, store: &mut Store, wake: &Open) -> Result<bool, Failure> {
    if wake.account.is_some() {
        return Ok(false);
    }
    let now = cx.now();
    store.write(|tx| {
        let unread: bool = tx
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM notes WHERE wake_id = ?1
                   AND seen_at IS NULL AND gave_up_at IS NULL)",
                [&wake.wake_id],
                |row| row.get(0),
            )
            .map_err(db("read a wake's notes"))?;
        if unread {
            return Ok(false);
        }
        let changed = tx
            .execute(
                "UPDATE wakes SET state = 'delivered', ended_at = ?2
                 WHERE wake_id = ?1 AND state = 'waiting'",
                params![wake.wake_id, now],
            )
            .map_err(db("end a wake"))?;
        if changed > 0 {
            event(
                tx,
                wake,
                "wake_delivered",
                "silent",
                json!({"wake_id": wake.wake_id, "attempts": wake.attempts, "seen_in": "hooks"}),
                now,
            )?;
        }
        Ok(true)
    })
}

/// Messages from `kk prompt` that came while a wake was `sent` wait with
/// no wake. Once that wake has ended, they join a new one
/// (`schema.md#wakes`).
fn gather(cx: &Context<'_>, store: &mut Store, thread_id: &str) -> Result<(), Failure> {
    let now = cx.now();
    store.write(|tx| {
        if open(tx, thread_id)?.is_some_and(|open| open.state == "sent") {
            return Ok(());
        }
        let waiting: Vec<String> = {
            let mut statement = tx
                .prepare(
                    "SELECT note_id FROM notes WHERE thread_id = ?1 AND kind = 'prompt'
                       AND wake_id IS NULL AND given_at IS NULL AND seen_at IS NULL
                       AND gave_up_at IS NULL
                     ORDER BY created_at, rowid",
                )
                .map_err(db("read the waiting messages"))?;
            statement
                .query_map([thread_id], |row| row.get(0))
                .map_err(db("read the waiting messages"))?
                .collect::<Result<_, _>>()
                .map_err(db("read the waiting messages"))?
        };
        for note_id in waiting {
            join(tx, thread_id, &note_id, now)?;
        }
        Ok(())
    })
}

/// Sends a waiting wake by the harness's own route, or by the restart.
fn send(
    cx: &Context<'_>,
    store: &mut Store,
    live: &Live,
    wake: Open,
    settings: Settings,
) -> Result<(), Failure> {
    let handoff = wake.account.is_some();
    let woken = woken_only(store.reader(), &wake, live)?;
    let ready = if handoff {
        live.at_limit() || live.between_turns()
    } else {
        live.between_turns() || woken
    };
    if !ready {
        return Ok(());
    }
    // An update or a fold that moves the thread's files ends first; a turn
    // must never start on half-moved files.
    if crate::thread::hooks::moving(store.reader(), &wake.thread_id)? {
        return Ok(());
    }
    if handoff || wake.route.as_deref() == Some("restart") {
        return restart(cx, store, live, wake, settings, woken);
    }
    let now = cx.now();
    match live.harness {
        HarnessKind::ClaudeCode => {
            // Before the first `Stop` there is no waiting hook, and after a
            // wake the hook that delivered it has ended. Then only the
            // restart is left.
            if !waiter_runs(cx, store.reader(), &live.session_id)? {
                fall_back(cx, store, &wake, "no waiting Stop hook runs", settings)?;
                return send_again(cx, store, live, &wake.thread_id, settings);
            }
            claim(store, &wake, "harness", now)?;
            Ok(())
        }
        HarnessKind::Codex => {
            let Some(conversation) = live.harness_session_id.clone() else {
                fall_back(cx, store, &wake, "the conversation is not known", settings)?;
                return send_again(cx, store, live, &wake.thread_id, settings);
            };
            if !claim(store, &wake, "harness", now)? {
                return Ok(());
            }
            // Kiki records `working` before it wakes an agent, so no update
            // takes the queued turn for an idle one (`05-cascade.md#idle-agents`).
            mark_queued(store, &wake, live, now)?;
            let text = message(store.reader(), &wake)?.text;
            let harness = cx.outside.harness(live.harness);
            let folder = harness.account_folder(&cx.state_dir, &live.account);
            if let Err(error) = harness.wake(folder.as_deref(), &conversation, &text) {
                // `codex queue` refused. The claim stays counted, and the
                // restart takes over.
                store.write(|tx| {
                    tx.execute(
                        "UPDATE wakes SET state = 'waiting' WHERE wake_id = ?1 AND state = 'sent'",
                        [&wake.wake_id],
                    )
                    .map_err(db("take back a wake"))?;
                    Ok(())
                })?;
                fall_back(cx, store, &wake, &error.to_string(), settings)?;
                return send_again(cx, store, live, &wake.thread_id, settings);
            }
            Ok(())
        }
    }
}

/// For `codex queue`: marks the agent `working` and records the hook time
/// it had, as the waiting hook does for Claude Code ([`hand_over`]).
fn mark_queued(store: &mut Store, wake: &Open, live: &Live, now: i64) -> Result<(), Failure> {
    store.write(|tx| {
        tx.execute(
            "UPDATE sessions SET turn = 'working' WHERE session_id = ?1",
            [&live.session_id],
        )
        .map_err(db("mark the agent working"))?;
        event(
            tx,
            wake,
            "wake_queued",
            "silent",
            json!({
                "wake_id": wake.wake_id,
                "attempt": wake.attempts + 1,
                "session_id": live.session_id,
                "last_hook_at": live.last_hook_at,
            }),
            now,
        )
    })
}

/// Reads the wake again after a change of route, and sends it.
fn send_again(
    cx: &Context<'_>,
    store: &mut Store,
    live: &Live,
    thread_id: &str,
    settings: Settings,
) -> Result<(), Failure> {
    match open(store.reader(), thread_id)? {
        Some(wake) if wake.state == "waiting" => {
            let woken = woken_only(store.reader(), &wake, live)?;
            restart(cx, store, live, wake, settings, woken)
        }
        _ => Ok(()),
    }
}

/// Claims a waiting wake for one try: `waiting` to `sent`, one more
/// attempt. Returns false if another caller claimed it first.
fn claim(store: &mut Store, wake: &Open, route: &str, now: i64) -> Result<bool, Failure> {
    store.write(|tx| {
        let changed = tx
            .execute(
                "UPDATE wakes SET state = 'sent', route = ?2, attempts = attempts + 1, sent_at = ?3
                 WHERE wake_id = ?1 AND state = 'waiting'",
                params![wake.wake_id, route, now],
            )
            .map_err(db("send a wake"))?;
        if changed == 0 {
            return Ok(false);
        }
        event(
            tx,
            wake,
            "wake_sent",
            "silent",
            json!({"wake_id": wake.wake_id, "route": route, "attempt": wake.attempts + 1}),
            now,
        )?;
        Ok(true)
    })
}

/// Switches a waiting wake to the restart. While Rex.app shows the
/// terminal, the restart waits until `restart_ok`.
fn fall_back(
    cx: &Context<'_>,
    store: &mut Store,
    wake: &Open,
    why: &str,
    settings: Settings,
) -> Result<(), Failure> {
    let now = cx.now();
    store.write(|tx| {
        tx.execute(
            "UPDATE wakes SET route = 'restart', restart_ok = COALESCE(restart_ok, ?2)
             WHERE wake_id = ?1 AND state = 'waiting'",
            params![wake.wake_id, now + settings.restart_after],
        )
        .map_err(db("choose the restart"))?;
        event(
            tx,
            wake,
            "wake_route_failed",
            "silent",
            json!({"wake_id": wake.wake_id, "why": why}),
            now,
        )
    })
}

/// A sent wake that showed no new turn in time: try again, fall back to
/// the restart, or give up.
fn after_sending(
    cx: &Context<'_>,
    store: &mut Store,
    wake: Open,
    settings: Settings,
) -> Result<(), Failure> {
    let now = cx.now();
    let sent_at = wake.sent_at.unwrap_or(now);
    if now < sent_at + settings.timeout {
        cx.outside
            .clock
            .waiting("wake", Some(sent_at + settings.timeout));
        return Ok(());
    }
    if wake.route.as_deref() == Some("restart") {
        // The restarted agent never showed the message.
        return give_up(
            cx,
            store,
            &wake,
            "the restarted agent did not show the message",
        );
    }
    let last_try = wake.attempts >= settings.attempts;
    store.write(|tx| {
        tx.execute(
            "UPDATE wakes SET state = 'waiting' WHERE wake_id = ?1 AND state = 'sent'",
            [&wake.wake_id],
        )
        .map_err(db("take back a wake"))?;
        Ok(())
    })?;
    if last_try {
        fall_back(
            cx,
            store,
            &wake,
            &format!("no new turn after {} tries", wake.attempts),
            settings,
        )?;
    }
    // A hook may have come since, so read the session again.
    let Some(live) = live_session(store.reader(), &wake.thread_id)? else {
        return Ok(());
    };
    match open(store.reader(), &wake.thread_id)? {
        Some(again) => send(cx, store, &live, again, settings),
        None => Ok(()),
    }
}

/// The fallback: end the idle harness and resume the same conversation
/// with the message as its prompt (`harness-adapter.md#the-fallback`).
///
/// While Rex.app shows the terminal, ending the harness would lose a
/// draft in its prompt box, so the restart waits up to `restart_ok`. If
/// kiki cannot tell whether the terminal is shown, it waits the full
/// time (`terminal-runtime.md#showing-a-thread`). Then it checks again
/// that the agent is idle, quiet period included, and runs the restart
/// operation, whose steps are in the journal.
fn restart(
    cx: &Context<'_>,
    store: &mut Store,
    live: &Live,
    wake: Open,
    settings: Settings,
    woken: bool,
) -> Result<(), Failure> {
    let now = cx.now();
    let restart_ok = match wake.restart_ok {
        Some(at) => at,
        None => {
            let at = now + settings.restart_after;
            store.write(|tx| {
                tx.execute(
                    "UPDATE wakes SET route = 'restart', restart_ok = ?2 WHERE wake_id = ?1",
                    params![wake.wake_id, at],
                )
                .map_err(db("choose the restart"))?;
                Ok(())
            })?;
            at
        }
    };
    if now < restart_ok && terminal_shown(cx, live) != Some(false) {
        cx.outside.clock.waiting("wake_restart", Some(restart_ok));
        return Ok(());
    }
    let idle = crate::thread::restart::Idle {
        after_limit: wake.account.is_some(),
        woken,
    };
    if let Verdict::Wait(_) = moment::wake_check(cx, store, &wake.thread_id, idle)? {
        return Ok(());
    }
    if !claim(store, &wake, "restart", cx.now())? {
        return Ok(());
    }
    let reason = if wake.account.is_some() {
        "handoff"
    } else {
        "wake"
    };
    let restarted = crate::thread::restart::for_wake(
        cx,
        store,
        &wake.thread_id,
        &wake.wake_id,
        reason,
        wake.account.as_deref(),
        &live.account,
        idle,
    );
    after_restart(cx, store, &wake, restarted)
}

/// What a restart for a wake left. A restart that could not begin for a
/// passing reason, such as a busy lock or an agent that started a turn
/// meanwhile, ran nothing: the wake waits for the next pass. Any other
/// failure gives up loudly.
fn after_restart(
    cx: &Context<'_>,
    store: &mut Store,
    wake: &Open,
    restarted: Result<crate::thread::restart::Restarted, Failure>,
) -> Result<(), Failure> {
    let Err(failure) = restarted else {
        return Ok(());
    };
    if crate::thread::restart::passing(&failure) {
        return store.write(|tx| {
            tx.execute(
                "UPDATE wakes SET state = 'waiting', attempts = MAX(attempts - 1, 0)
                 WHERE wake_id = ?1 AND state = 'sent'",
                [&wake.wake_id],
            )
            .map_err(db("take back a wake"))?;
            Ok(())
        });
    }
    give_up(
        cx,
        store,
        wake,
        &format!("the restart failed: {}", failure.message),
    )
}

/// The restart for a wake ends the old harness before it starts the new
/// one. If kiki dies in between, catch-up undoes the restart and no
/// harness is left ([`restart_undone`]). This starts the restart once more,
/// so a handoff still ends with one harness on the new account
/// (`14-testing.md`, the "Accounts" table).
fn again_after_crash(cx: &Context<'_>, store: &mut Store, thread_id: &str) -> Result<(), Failure> {
    let Some(wake) = open(store.reader(), thread_id)? else {
        return Ok(());
    };
    if wake.state != "waiting" || wake.route.as_deref() != Some("restart") {
        return Ok(());
    }
    let (undone, from): (bool, Option<String>) = store
        .reader()
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM events WHERE kind = 'wake_restart_undone'
                      AND json_extract(detail, '$.wake_id') = ?1),
                    (SELECT account FROM sessions WHERE thread_id = ?2
                      ORDER BY attempt DESC LIMIT 1)",
            params![wake.wake_id, thread_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(db("read an undone restart"))?;
    let Some(from) = from.filter(|_| undone) else {
        return Ok(());
    };
    if !claim(store, &wake, "restart", cx.now())? {
        return Ok(());
    }
    let reason = if wake.account.is_some() {
        "handoff"
    } else {
        "wake"
    };
    // No harness runs, so there is no turn to cut off.
    let idle = crate::thread::restart::Idle {
        after_limit: true,
        woken: true,
    };
    let restarted = crate::thread::restart::for_wake(
        cx,
        store,
        thread_id,
        &wake.wake_id,
        reason,
        wake.account.as_deref(),
        &from,
        idle,
    );
    after_restart(cx, store, &wake, restarted)
}

/// Called when a restart for a wake ended before it touched the agent,
/// because the agent started a turn meanwhile. That is no failure: the
/// wake waits again, and that try does not count.
pub fn restart_waits(tx: &Transaction<'_>, wake_id: &str) -> Result<(), Failure> {
    tx.execute(
        "UPDATE wakes SET state = 'waiting', attempts = MAX(attempts - 1, 0)
         WHERE wake_id = ?1 AND state = 'sent'",
        [wake_id],
    )
    .map_err(db("take back a wake"))?;
    Ok(())
}

/// Called when a restart for a wake is undone. The first time, the wake
/// waits again, so [`again_after_crash`] can start the restart once more.
/// The second time, kiki gives up and says so loudly.
pub fn restart_undone(tx: &Transaction<'_>, wake_id: &str, now: i64) -> Result<(), Failure> {
    let wake = tx
        .query_row(
            "SELECT wake_id, thread_id, state, route, account, attempts, sent_at, restart_ok
             FROM wakes WHERE wake_id = ?1",
            [wake_id],
            read_open,
        )
        .optional()
        .map_err(db("read a wake"))?;
    let Some(wake) = wake else {
        return Ok(());
    };
    if wake.state != "sent" {
        return Ok(());
    }
    let before: bool = tx
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM events WHERE kind = 'wake_restart_undone'
               AND json_extract(detail, '$.wake_id') = ?1)",
            [wake_id],
            |row| row.get(0),
        )
        .map_err(db("read an undone restart"))?;
    if before {
        tx.execute(
            "UPDATE wakes SET state = 'gave_up', ended_at = ?2 WHERE wake_id = ?1",
            params![wake_id, now],
        )
        .map_err(db("give up on a wake"))?;
        return event(
            tx,
            &wake,
            "delivery_failed",
            "loud",
            json!({"wake_id": wake_id, "attempts": wake.attempts, "why": "the restart was undone twice"}),
            now,
        );
    }
    tx.execute(
        "UPDATE wakes SET state = 'waiting' WHERE wake_id = ?1",
        [wake_id],
    )
    .map_err(db("take back a wake"))?;
    event(
        tx,
        &wake,
        "wake_restart_undone",
        "silent",
        json!({"wake_id": wake_id, "attempt": wake.attempts}),
        now,
    )
}

/// Whether Rex.app shows the agent's terminal: `Some(true)` when the
/// terminal has an owner, `Some(false)` when it has none, and `None` when
/// kiki cannot tell. A viewed terminal has an owner (measured with a test
/// client, not with Rex.app; `terminal-runtime.md#showing-a-thread`).
fn terminal_shown(cx: &Context<'_>, live: &Live) -> Option<bool> {
    let (Some(session), Some(block)) = (&live.rex_session, &live.rex_block) else {
        return None;
    };
    let spec = crate::thread::rex_server::spec(&cx.state_dir);
    let mut connection = cx
        .outside
        .rex
        .connect(&spec.socket, Duration::from_secs(2))
        .ok()?;
    let reply = connection
        .call("session.list_blocks", json!({"session_id": session}))
        .ok()?;
    let found = reply["blocks"]
        .as_array()?
        .iter()
        .find(|found| found["block_id"] == block.as_str())?
        .clone();
    Some(!found["owner"].is_null())
}

/// Gives up on a wake: every try is used. The owner hears of it, and
/// `kk status` still shows the messages.
fn give_up(cx: &Context<'_>, store: &mut Store, wake: &Open, why: &str) -> Result<(), Failure> {
    let now = cx.now();
    store.write(|tx| {
        let changed = tx
            .execute(
                "UPDATE wakes SET state = 'gave_up', ended_at = ?2
                 WHERE wake_id = ?1 AND state IN ('waiting','sent')",
                params![wake.wake_id, now],
            )
            .map_err(db("give up on a wake"))?;
        if changed == 0 {
            return Ok(());
        }
        event(
            tx,
            wake,
            "delivery_failed",
            "loud",
            json!({"wake_id": wake.wake_id, "attempts": wake.attempts, "why": why}),
            now,
        )
    })
}

/// Records an event about a wake, for its thread.
fn event(
    tx: &Transaction<'_>,
    wake: &Open,
    kind: &str,
    level: &str,
    detail: Value,
    now: i64,
) -> Result<(), Failure> {
    let repo_id: Option<String> = tx
        .query_row(
            "SELECT repo_id FROM threads WHERE thread_id = ?1",
            [&wake.thread_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("read the thread's repo"))?;
    record_event(
        tx,
        &Event {
            at: now,
            repo_id: repo_id.as_deref(),
            thread_id: Some(&wake.thread_id),
            actor: "kiki",
            kind,
            level,
            detail,
        },
    )?;
    Ok(())
}

// Waking for reasons other than a message.

/// After an idle update left conflicts in an autonomous thread, its note
/// joins a wake, once for each base revision: the note's reason is the
/// base commit, so a second catch-up finds it joined already
/// (`docs/reference/book/05-cascade.md#conflicts`). A guarded thread's
/// note waits for the next prompt; the `conflicted` event tells the owner.
pub fn for_conflict(cx: &Context<'_>, store: &mut Store, note_id: &str) -> Result<(), Failure> {
    let now = cx.now();
    store.write(|tx| conflict_in(tx, note_id, now))
}

/// [`for_conflict`], inside the caller's transaction, such as the one that
/// records a fold whose parent's unfinished work now has conflicts
/// (`07-publishing.md#folding-into-a-parent`: the parent is told as after
/// any update).
pub fn conflict_in(tx: &Transaction<'_>, note_id: &str, now: i64) -> Result<(), Failure> {
    {
        let found: Option<(String, String, i64, Option<String>)> = tx
            .query_row(
                "SELECT n.thread_id, t.mode, n.attempts, n.wake_id FROM notes n
                 JOIN threads t USING (thread_id)
                 WHERE n.note_id = ?1 AND n.kind = 'conflict' AND n.seen_at IS NULL",
                [note_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()
            .map_err(db("read the conflict note"))?;
        let Some((thread_id, mode, attempts, wake_id)) = found else {
            return Ok(());
        };
        // A note a hook already gave, or one in a wake, needs no new one.
        if mode != "autonomous" || attempts > 0 || wake_id.is_some() {
            return Ok(());
        }
        let live: bool = tx
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM sessions WHERE thread_id = ?1
                   AND state = 'running')",
                [&thread_id],
                |row| row.get(0),
            )
            .map_err(db("look for a live agent"))?;
        if live {
            join(tx, &thread_id, note_id, now)?;
        }
        Ok(())
    }
}

/// At a usage limit, the account to hand the thread to, if
/// `[accounts] handoff` is `auto` and another listed account is usable:
/// signed in on this Mac and with no limit mark
/// (`harness-adapter.md#at-a-usage-limit`). The limited account is left
/// out, because its mark is saved in the same hook.
///
/// It asks the harness whether each account is signed in, which runs a
/// program. That happens before the hook's write, never inside it.
pub fn handoff_target(
    cx: &Context<'_>,
    conn: &Connection,
    settings: &config::Settings,
    harness: HarnessKind,
    limited: &str,
) -> Option<String> {
    if settings.accounts.handoff != Handoff::Auto {
        return None;
    }
    let listed = crate::thread::accounts::listed(settings, harness);
    if listed.len() < 2 {
        return None;
    }
    let marks = crate::thread::accounts::limit_marks(conn, harness, cx.now()).ok()?;
    listed
        .iter()
        .filter(|name| name.as_str() != limited && !marks.contains_key(name.as_str()))
        .find(|name| {
            crate::thread::accounts::login_status(cx, harness, name)
                .is_ok_and(|status| status.signed_in)
        })
        .cloned()
}

/// Saves a handoff, in the `StopFailure` hook's own transaction: the
/// thread's waiting wake, or a new one, names the account and always goes
/// by the restart. A wake already on its way is left alone; the restart
/// of the next pass carries what waits.
pub fn save_handoff(
    tx: &Transaction<'_>,
    thread_id: &str,
    account: &str,
    now: i64,
) -> Result<(), Failure> {
    match open(tx, thread_id)? {
        Some(open) if open.state == "sent" => return Ok(()),
        Some(open) => {
            tx.execute(
                "UPDATE wakes SET account = ?2, route = 'restart', restart_ok = NULL
                 WHERE wake_id = ?1",
                params![open.wake_id, account],
            )
            .map_err(db("save a handoff"))?;
        }
        None => {
            tx.execute(
                "INSERT INTO wakes (wake_id, thread_id, state, route, account, created_at)
                 VALUES (?1, ?2, 'waiting', 'restart', ?3, ?4)",
                params![new_id(), thread_id, account, now],
            )
            .map_err(db("save a handoff"))?;
        }
    }
    Ok(())
}

/// For a launch that resumes a conversation, in the claim's transaction:
/// the message its first prompt carries. A run started for a wake carries
/// that wake. Any other resume, such as the owner's `kk restart`, takes
/// the thread's waiting wake, so its messages go with it and are not sent
/// twice. Returns `None` with no wake.
pub fn for_resume(
    tx: &Transaction<'_>,
    thread_id: &str,
    session_id: &str,
    resume_wake: Option<&str>,
    now: i64,
) -> Result<Option<String>, Failure> {
    let wake = match resume_wake {
        Some(wake_id) => tx
            .query_row(
                "SELECT wake_id, thread_id, state, route, account, attempts, sent_at, restart_ok
                 FROM wakes WHERE wake_id = ?1 AND state IN ('waiting','sent')",
                [wake_id],
                read_open,
            )
            .optional()
            .map_err(db("read the wake"))?,
        None => match open(tx, thread_id)? {
            Some(open) if open.state == "waiting" => {
                tx.execute(
                    "UPDATE wakes SET state = 'sent', route = 'restart', attempts = attempts + 1,
                       sent_at = ?2 WHERE wake_id = ?1",
                    params![open.wake_id, now],
                )
                .map_err(db("send a wake"))?;
                tx.execute(
                    "UPDATE sessions SET resume_wake = ?1 WHERE session_id = ?2",
                    params![open.wake_id, session_id],
                )
                .map_err(db("record the wake of a run"))?;
                Some(Open {
                    state: "sent".to_string(),
                    route: Some("restart".to_string()),
                    attempts: open.attempts + 1,
                    sent_at: Some(now),
                    ..open
                })
            }
            _ => None,
        },
    };
    let Some(wake) = wake else {
        return Ok(None);
    };
    let text = message(tx, &wake)?.text;
    Ok((!text.is_empty()).then_some(text))
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
