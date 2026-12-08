//! Notes for agents: storing them, giving them at a hook, and noticing
//! that the agent read them. See `docs/reference/book/05-cascade.md#notes`
//! and `docs/reference/book/13-architecture/schema.md#notes`.
//!
//! A message from `kk prompt` is a note too, of kind `prompt`
//! ([`save_message`]). It is not extra text for a hook to carry: it starts
//! a new turn, as if the person had typed it. So it joins a wake, a row in
//! the `wakes` table that says "start a turn in this agent". [`wake`]
//! sends wakes.
//!
//! A note is a short text that tells an agent what changed, such as the
//! files that a base update moved. Like a sticky note left on a desk until
//! someone reads it, a note waits in the `notes` table until a hook can
//! carry its text to the agent. Kiki may give one note more than once:
//! reading it twice does no harm, and missing it could.
//!
//! One note, from the first chance to the last:
//!
//! 1. Something stores it, in the same transaction as the change it
//!    describes ([`store`]). `UNIQUE (thread_id, kind, cause)` keeps one
//!    note for each reason.
//! 2. A hook that can carry text takes it ([`take`]): it adds one to
//!    `attempts`, writes the session, and clears `given_at`, all in one
//!    transaction.
//! 3. The hook prints the note, then records `given_at` ([`given`]). A
//!    crash between steps 2 and 3 leaves `given_at` empty, so the note is
//!    "ungiven" and the next chance gives it again. That wastes one try,
//!    and never repeats the note without end.
//! 4. A later hook from the same session shows that the agent went on, so
//!    the note counts as seen ([`mark_seen`]).
//!
//! A note that was taken `[deliver] attempts` times and never seen is not
//! given again. Kiki gives up on it and raises `delivery_failed`, which
//! sends a notification. `kk status` still counts it.

use rusqlite::{Transaction, params};
use serde_json::json;

use crate::failure::Failure;
use crate::store::{Event, Store, new_id, record_event};

pub mod children;
pub mod wake;

/// A hook that can carry a note's text to the agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chance {
    /// The harness started, resumed, cleared, or compacted the
    /// conversation. A cleared or compacted one may have lost a note it
    /// was given, so even a note given earlier in this session goes again.
    SessionStart,
    /// A prompt goes in.
    Prompt,
    /// Claude Code's `PostToolBatch`, or Codex's `PostToolUse`.
    AfterTools,
    /// The end of a turn. Text here continues the turn, so the caller
    /// chooses which notes may go.
    Stop,
}

/// One note that waits to be given.
#[derive(Debug, Clone)]
pub struct Waiting {
    pub note_id: String,
    pub kind: String,
    pub text: String,
    pub attempts: i64,
    /// Kiki's session row that last took it.
    pub given_session: Option<String>,
    /// When a hook printed it. Empty after a crash between taking and
    /// printing.
    pub given_at: Option<i64>,
}

impl Waiting {
    /// A hook took this note and died before it could print it.
    pub fn ungiven(&self) -> bool {
        self.attempts > 0 && self.given_at.is_none()
    }
}

/// The notes one hook gives: their ids, to mark them given after the hook
/// prints, and their text.
#[derive(Debug, Clone, Default)]
pub struct Given {
    pub ids: Vec<String>,
    pub texts: Vec<String>,
}

impl Given {
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// The notes as one text, oldest first, or `None` with none.
    pub fn text(&self) -> Option<String> {
        (!self.texts.is_empty()).then(|| self.texts.join("\n\n"))
    }
}

/// Who a hook is: the thread and its live session.
#[derive(Debug, Clone, Copy)]
pub struct Target<'a> {
    pub repo_id: &'a str,
    pub thread_id: &'a str,
    pub session_id: &'a str,
}

/// Stores a note, unless one for the same reason exists. Returns whether
/// it stored one. Call it inside the transaction that records the change
/// the note describes, so a crash cannot keep one without the other.
pub fn store(
    tx: &Transaction<'_>,
    thread_id: &str,
    kind: &str,
    cause: &str,
    text: &str,
    now: i64,
) -> Result<bool, Failure> {
    store_with_id(tx, &new_id(), thread_id, kind, cause, text, now)
}

/// [`store`], for a note whose text names its own id.
pub fn store_with_id(
    tx: &Transaction<'_>,
    note_id: &str,
    thread_id: &str,
    kind: &str,
    cause: &str,
    text: &str,
    now: i64,
) -> Result<bool, Failure> {
    let stored = tx
        .execute(
            "INSERT INTO notes (note_id, thread_id, kind, text, cause, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (thread_id, kind, cause) DO NOTHING",
            params![note_id, thread_id, kind, text, cause, now],
        )
        .map_err(db("store a note"))?;
    Ok(stored > 0)
}

/// Marks as seen every note that an earlier hook of this session printed.
/// The caller decides that this hook shows the agent went on.
pub fn mark_seen(tx: &Transaction<'_>, session_id: &str, now: i64) -> Result<usize, Failure> {
    tx.execute(
        "UPDATE notes SET seen_at = ?2
         WHERE given_session = ?1 AND given_at IS NOT NULL AND seen_at IS NULL",
        params![session_id, now],
    )
    .map_err(db("mark notes as seen"))
}

/// The thread's notes that this chance may give, oldest first. A note
/// that this session already printed waits to be seen instead, except at
/// a session start. `prompt` notes are messages, which wakes deliver.
pub fn waiting(
    store: &Store,
    thread_id: &str,
    session_id: &str,
    chance: Chance,
) -> Result<Vec<Waiting>, Failure> {
    let conn = store.reader();
    let mut statement = conn
        .prepare(
            "SELECT note_id, kind, text, attempts, given_session, given_at FROM notes
             WHERE thread_id = ?1 AND kind <> 'prompt'
               AND seen_at IS NULL AND gave_up_at IS NULL
             ORDER BY created_at, rowid",
        )
        .map_err(db("read the waiting notes"))?;
    let all: Vec<Waiting> = statement
        .query_map([thread_id], |row| {
            Ok(Waiting {
                note_id: row.get(0)?,
                kind: row.get(1)?,
                text: row.get(2)?,
                attempts: row.get(3)?,
                given_session: row.get(4)?,
                given_at: row.get(5)?,
            })
        })
        .map_err(db("read the waiting notes"))?
        .collect::<Result<_, _>>()
        .map_err(db("read the waiting notes"))?;
    Ok(all
        .into_iter()
        .filter(|note| {
            chance == Chance::SessionStart
                || note.given_at.is_none()
                || note.given_session.as_deref() != Some(session_id)
        })
        .collect())
}

/// Takes the chosen notes for one hook, in one transaction.
///
/// Each note counts one try. A note already tried `limit` times is not
/// given: kiki gives up on it and raises `delivery_failed`. At `Stop`,
/// any note given continues the turn, so the session is marked `working`
/// first and a `turn_continued` event is recorded
/// (`docs/reference/book/05-cascade.md#idle-agents`).
pub fn take(
    store: &mut Store,
    target: Target<'_>,
    chance: Chance,
    chosen: &[Waiting],
    limit: u32,
    now: i64,
) -> Result<Given, Failure> {
    if chosen.is_empty() {
        return Ok(Given::default());
    }
    store.write(|tx| {
        let mut given = Given::default();
        for note in chosen {
            // Read the row again inside the transaction: another hook may
            // have taken or given up on it since the look.
            let attempts: Option<i64> = tx
                .query_row(
                    "SELECT attempts FROM notes
                     WHERE note_id = ?1 AND seen_at IS NULL AND gave_up_at IS NULL",
                    [&note.note_id],
                    |row| row.get(0),
                )
                .ok();
            let Some(attempts) = attempts else {
                continue;
            };
            // An ask to finish has its own limit, `[done] ask_attempts`,
            // which the `Stop` hook checks before it asks
            // ([`crate::thread::ask`]).
            if attempts >= i64::from(limit) && note.kind != crate::thread::ask::KIND {
                tx.execute(
                    "UPDATE notes SET gave_up_at = ?2 WHERE note_id = ?1",
                    params![note.note_id, now],
                )
                .map_err(db("give up on a note"))?;
                record_event(
                    tx,
                    &Event {
                        at: now,
                        repo_id: Some(target.repo_id),
                        thread_id: Some(target.thread_id),
                        actor: "kiki",
                        kind: "delivery_failed",
                        level: "loud",
                        detail: json!({
                            "note_id": note.note_id,
                            "kind": note.kind,
                            "attempts": attempts,
                            "session_id": target.session_id,
                        }),
                    },
                )?;
                continue;
            }
            tx.execute(
                "UPDATE notes SET attempts = attempts + 1, given_session = ?2, given_at = NULL
                 WHERE note_id = ?1",
                params![note.note_id, target.session_id],
            )
            .map_err(db("take a note"))?;
            given.ids.push(note.note_id.clone());
            given.texts.push(note.text.clone());
        }
        if chance == Chance::Stop && !given.is_empty() {
            tx.execute(
                "UPDATE sessions SET turn = 'working' WHERE session_id = ?1",
                [target.session_id],
            )
            .map_err(db("mark the turn as working"))?;
            record_event(
                tx,
                &Event {
                    at: now,
                    repo_id: Some(target.repo_id),
                    thread_id: Some(target.thread_id),
                    actor: "kiki",
                    kind: "turn_continued",
                    level: "silent",
                    detail: json!({
                        "session_id": target.session_id,
                        "notes": given.ids,
                    }),
                },
            )?;
        }
        Ok(given)
    })
}

/// Records that the hook printed these notes. Runs after the print, so a
/// crash before it gives the notes again rather than never.
pub fn given(store: &mut Store, ids: &[String], session_id: &str, now: i64) -> Result<(), Failure> {
    if ids.is_empty() {
        return Ok(());
    }
    store.write(|tx| {
        for id in ids {
            tx.execute(
                "UPDATE notes SET given_at = ?2
                 WHERE note_id = ?1 AND given_session = ?3 AND given_at IS NULL",
                params![id, now, session_id],
            )
            .map_err(db("mark a note as given"))?;
        }
        Ok(())
    })
}

/// The notes that kiki already continued a turn of this session for, at a
/// `Stop`. Each `turn_continued` event lists them ([`take`]).
pub fn continued_for(
    conn: &rusqlite::Connection,
    thread_id: &str,
    session_id: &str,
) -> Result<std::collections::HashSet<String>, Failure> {
    let mut statement = conn
        .prepare(
            "SELECT DISTINCT n.value FROM events e, json_each(e.detail, '$.notes') n
             WHERE e.thread_id = ?1 AND e.kind = 'turn_continued'
               AND json_extract(e.detail, '$.session_id') = ?2",
        )
        .map_err(db("read the continued turns"))?;
    let ids = statement
        .query_map(params![thread_id, session_id], |row| {
            row.get::<_, String>(0)
        })
        .map_err(db("read the continued turns"))?
        .collect::<Result<_, _>>()
        .map_err(db("read the continued turns"))?;
    Ok(ids)
}

/// Gives up on notes that kiki already continued a turn for, when the
/// agent stopped again and they still show as not seen (D-0033). Kiki
/// continues a turn at most once for them, so the two `Stop` hooks never
/// pass the turn back and forth forever. Each note gets a loud
/// `delivery_failed`, which sends a notification, and `kk status` still
/// counts it.
pub fn abandon(
    store: &mut Store,
    target: Target<'_>,
    ids: &[String],
    now: i64,
) -> Result<(), Failure> {
    if ids.is_empty() {
        return Ok(());
    }
    store.write(|tx| {
        for id in ids {
            let found: Option<(String, i64)> = tx
                .query_row(
                    "SELECT kind, attempts FROM notes
                     WHERE note_id = ?1 AND seen_at IS NULL AND gave_up_at IS NULL",
                    [id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .ok();
            let Some((kind, attempts)) = found else {
                continue;
            };
            tx.execute(
                "UPDATE notes SET gave_up_at = ?2 WHERE note_id = ?1",
                params![id, now],
            )
            .map_err(db("give up on a note"))?;
            record_event(
                tx,
                &Event {
                    at: now,
                    repo_id: Some(target.repo_id),
                    thread_id: Some(target.thread_id),
                    actor: "kiki",
                    kind: "delivery_failed",
                    level: "loud",
                    detail: json!({
                        "note_id": id,
                        "kind": kind,
                        "attempts": attempts,
                        "session_id": target.session_id,
                        "why": "the agent stopped again after a continued turn, and the note \
                                still shows as not seen",
                    }),
                },
            )?;
        }
        Ok(())
    })
}

/// Records that a command's output was this note, as `kk sync` prints the
/// note of the update it ran. The agent that ran it reads the output as it
/// would read a hook's, so the note counts as given to its session.
pub fn given_by_command(
    store: &mut Store,
    note_id: &str,
    session_id: &str,
    now: i64,
) -> Result<(), Failure> {
    store.write(|tx| {
        tx.execute(
            "UPDATE notes SET attempts = attempts + 1, given_session = ?2, given_at = ?3
             WHERE note_id = ?1 AND seen_at IS NULL AND gave_up_at IS NULL",
            params![note_id, session_id, now],
        )
        .map_err(db("mark a note as given"))?;
        Ok(())
    })
}

/// A message saved by [`save_message`].
#[derive(Debug, Clone)]
pub struct Message {
    /// The message's id, such as `m-41`, which the agent sees with it.
    pub message_id: String,
    /// The wake it joined, or `None` while an earlier wake is on its way.
    pub wake_id: Option<String>,
}

/// Saves a message for `kk prompt`, as a `prompt` note that joins the
/// thread's waiting wake (`docs/reference/book/13-architecture/schema.md#wakes`).
///
/// All messages for one thread join one wake, like letters that wait in
/// one envelope until the mail goes out. So two quick `kk prompt` calls
/// start one turn that holds both. A wake already `sent` is closed: the
/// message waits for it to end and then gets a new one, as the schema
/// chapter says.
///
/// The id is `m-` and a number, short enough for a person to type, such
/// as `m-41`. It counts every message ever saved on this Mac, so it never
/// repeats while the rows stay.
pub fn save_message(
    tx: &Transaction<'_>,
    thread_id: &str,
    text: &str,
    now: i64,
) -> Result<Message, Failure> {
    let count: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM notes WHERE kind = 'prompt'",
            [],
            |row| row.get(0),
        )
        .map_err(db("count the messages"))?;
    // Rows of a forgotten repo may have left a gap, so look for a free id.
    let mut number = count + 1;
    let message_id = loop {
        let id = format!("m-{number}");
        let taken: bool = tx
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM notes WHERE note_id = ?1)",
                [&id],
                |row| row.get(0),
            )
            .map_err(db("look for a message id"))?;
        if !taken {
            break id;
        }
        number += 1;
    };
    // The cause is the message's own id, so two equal messages are two
    // notes (`schema.md#notes`).
    tx.execute(
        "INSERT INTO notes (note_id, thread_id, kind, text, cause, created_at)
         VALUES (?1, ?2, 'prompt', ?3, ?1, ?4)",
        params![message_id, thread_id, text, now],
    )
    .map_err(db("save a message"))?;
    let wake_id = wake::join(tx, thread_id, &message_id, now)?;
    Ok(Message {
        message_id,
        wake_id,
    })
}

/// Stores a note that also wakes the agent, as a failed check does
/// (`docs/reference/book/07-publishing.md#checks`). It joins the thread's
/// waiting wake, or starts one, as [`save_message`] does. Returns whether
/// it stored a note; one for the same reason is not stored twice.
pub fn store_waking(
    tx: &Transaction<'_>,
    note_id: &str,
    thread_id: &str,
    kind: &str,
    cause: &str,
    text: &str,
    now: i64,
) -> Result<bool, Failure> {
    let exists: bool = tx
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM notes WHERE thread_id = ?1 AND kind = ?2 AND cause = ?3)",
            params![thread_id, kind, cause],
            |row| row.get(0),
        )
        .map_err(db("look for a note"))?;
    if exists {
        return Ok(false);
    }
    tx.execute(
        "INSERT INTO notes (note_id, thread_id, kind, text, cause, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![note_id, thread_id, kind, text, cause, now],
    )
    .map_err(db("store a note"))?;
    wake::join(tx, thread_id, note_id, now)?;
    Ok(true)
}

/// Whether a message from `kk prompt` still waits to reach the thread's
/// agent. No harness took it, kiki has not given up on it, and its wake,
/// if any, was not delivered. `kk wait` does not count such a thread as
/// `finished`, so a script may prompt and then wait
/// (`docs/reference/book/09-commands.md#kk-wait`).
pub fn message_waiting(conn: &rusqlite::Connection, thread_id: &str) -> Result<bool, Failure> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM notes n LEFT JOIN wakes w ON w.wake_id = n.wake_id
           WHERE n.thread_id = ?1 AND n.kind = 'prompt'
             AND n.given_at IS NULL AND n.gave_up_at IS NULL AND n.seen_at IS NULL
             AND (w.state IS NULL OR w.state IN ('waiting','sent')))",
        [thread_id],
        |row| row.get(0),
    )
    .map_err(db("look for a waiting message"))
}

/// `[deliver] attempts` for a repo. A mistake in the file, or no home
/// folder, gives the documented default of 3.
pub fn attempts(root: &std::path::Path) -> u32 {
    crate::config::Config::read()
        .map(|config| config.settings(Some(root)).deliver.attempts)
        .unwrap_or(3)
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
