//! Results from children, and the wake a parent gets when its helpers
//! are done. See
//! `docs/reference/book/13-architecture/harness-adapter.md#results-from-children`
//! and reason 2 in `#starting-a-turn`.
//!
//! When a child's turn ends, its parent gets a note: the child's last
//! message, its finished tip, and an outcome (`done`, `blocked`, or
//! `conflicted`). The note waits like any other, so the parent reads it
//! at its next prompt or tool batch.
//!
//! A parent that is idle would read it only when someone writes to it. So
//! when no helper of the parent is running or `proposed` any more, the
//! waiting results join one wake ([`settle`]). That happens when the last
//! running helper stops, and again when the last proposed one folds or
//! fails. Like a teacher who collects the whole class's tests before
//! grading, the parent is woken once, after the last one, with every
//! result in one message.
//!
//! A helper is a child that an agent made (`threads.created_by` is set).
//! A child the owner made sends its result too, but never wakes anyone.

use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::json;

use crate::failure::Failure;
use crate::store::{Event, new_id, record_event};

/// The most of a child's last message that its note carries. A longer
/// message is cut, and the note says so.
const MESSAGE_LIMIT: usize = 4000;

/// A child's slug and maker, its parent, its finished tip, its last
/// message, and why its turn was `blocked`.
type ChildRow = (
    String,
    Option<String>,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
);

/// Called in the transaction that ends a child's turn: stores the child's
/// result for its parent, and, for a helper, wakes the parent if no other
/// helper still runs or is proposed. A thread with no parent thread does
/// nothing.
pub fn turn_ended(
    tx: &Transaction<'_>,
    child_id: &str,
    session_id: &str,
    outcome: &str,
    now: i64,
) -> Result<(), Failure> {
    let found: Option<ChildRow> = tx
        .query_row(
            "SELECT t.slug, t.created_by, p.thread_id, t.tip_commit,
                    json_extract(t.result, '$.last_message'),
                    json_extract(t.result, '$.why')
             FROM threads t JOIN threads p ON p.thread_id = t.parent_id
             WHERE t.thread_id = ?1 AND p.lifecycle IN ('active','proposed')",
            [child_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            },
        )
        .optional()
        .map_err(db("read the child"))?;
    let Some((slug, created_by, parent_id, tip, last_message, why)) = found else {
        return Ok(());
    };
    let note_id = new_id();
    let finished = match &tip {
        Some(tip) => format!("Its finished tip is {}.", crate::chain::short(tip)),
        None => "It has no finished revisions yet.".to_string(),
    };
    let message = match last_message.as_deref().map(str::trim) {
        None | Some("") => "It left no last message.".to_string(),
        Some(text) if text.len() > MESSAGE_LIMIT => {
            let mut end = MESSAGE_LIMIT;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            format!("Its last message, cut short:\n{}…", &text[..end])
        }
        Some(text) => format!("Its last message:\n{text}"),
    };
    // A `blocked` turn says why. When the agent gave up, its last message
    // is the reason, and the note already carries it.
    let why = match why.filter(|why| outcome == "blocked" && Some(why) != last_message.as_ref()) {
        Some(why) => format!(" Why: {why}."),
        None => String::new(),
    };
    let text = format!(
        "[kiki note {note_id}] Your child {slug} ended its turn: {outcome}.{why} {finished} {message}"
    );
    // One note for each turn that ends: the session and the time name it.
    crate::note::store_with_id(
        tx,
        &note_id,
        &parent_id,
        "child_result",
        &format!("{child_id}:stop:{session_id}:{now}"),
        &text,
        now,
    )?;
    if created_by.is_some() {
        settle(tx, &parent_id, now)?;
    }
    Ok(())
}

/// If no helper of `parent_id` runs or is proposed any more, joins the
/// parent's waiting results to one wake and records `children_stopped`.
/// Call it in the transaction that made the last one stop, fold, or fail,
/// so each such change wakes the parent once. Returns whether it woke it.
///
/// Only results that no hook took yet join: a parent that is still in a
/// turn reads them at its next hook, and needs no wake for them.
pub fn settle(tx: &Transaction<'_>, parent_id: &str, now: i64) -> Result<bool, Failure> {
    let (alive, repo_id): (bool, String) = tx
        .query_row(
            "SELECT lifecycle IN ('active','proposed'), repo_id FROM threads
             WHERE thread_id = ?1",
            [parent_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(db("read the parent"))?;
    if !alive || helpers_busy(tx, parent_id)? {
        return Ok(false);
    }
    let waiting: Vec<String> = {
        let mut statement = tx
            .prepare(
                "SELECT note_id FROM notes WHERE thread_id = ?1
                   AND kind IN ('child_result','folded')
                   AND attempts = 0 AND wake_id IS NULL
                   AND seen_at IS NULL AND gave_up_at IS NULL
                 ORDER BY created_at, rowid",
            )
            .map_err(db("read the waiting results"))?;
        statement
            .query_map([parent_id], |row| row.get(0))
            .map_err(db("read the waiting results"))?
            .collect::<Result<_, _>>()
            .map_err(db("read the waiting results"))?
    };
    if waiting.is_empty() {
        return Ok(false);
    }
    let mut wake_id = None;
    for note_id in &waiting {
        wake_id = super::wake::join(tx, parent_id, note_id, now)?.or(wake_id);
    }
    record_event(
        tx,
        &Event {
            at: now,
            repo_id: Some(&repo_id),
            thread_id: Some(parent_id),
            actor: "kiki",
            kind: "children_stopped",
            level: "soft",
            detail: json!({ "notes": waiting, "wake_id": wake_id }),
        },
    )?;
    Ok(true)
}

/// Whether a helper of `parent_id` still runs or is `proposed`. A helper
/// runs while its agent is in a turn
/// ([`crate::thread::view::IN_A_TURN`]).
fn helpers_busy(tx: &Transaction<'_>, parent_id: &str) -> Result<bool, Failure> {
    tx.query_row(
        &format!(
            "SELECT EXISTS (SELECT 1 FROM threads h WHERE h.parent_id = ?1
               AND h.created_by IS NOT NULL
               AND (h.lifecycle = 'proposed'
                 OR (h.lifecycle = 'active' AND EXISTS (SELECT 1 FROM sessions s
                      WHERE s.thread_id = h.thread_id AND {}))))",
            crate::thread::view::IN_A_TURN
        ),
        params![parent_id],
        |row| row.get(0),
    )
    .map_err(db("look for running helpers"))
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
