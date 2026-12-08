//! Asking an agent to finish its work when its turn ends, and the outcome
//! of each turn. See `docs/reference/book/03-threads.md#finishing-work`.
//!
//! A thread's children, its parent, and an arrival take only its finished
//! revisions. So when a turn ends with unfinished work (edits above the
//! finished tip, `docs/reference/book/appendix-a-glossary.md#unfinished-work`),
//! the `Stop` hook may continue the turn with one note: finish with
//! `kk done`, or say why not. Kiki asks only when the thread is a helper,
//! has open children, or was asked to arrive.
//!
//! A continued turn ends with another `Stop`, and that one could ask again,
//! like two people who each wait for the other to hang up. Three rules
//! keep it from looping:
//!
//! - Kiki asks at most `[done] ask_attempts` times for each prompt
//!   (default 1). The `finish` note's `cause` names the prompt, and its
//!   `attempts` counts the asks.
//! - A prompt that comes while an ask is open keeps the old prompt's key.
//!   Codex turns kiki's answer into a new prompt, so a fresh key there
//!   would ask without end.
//! - A crash between taking the note and printing it leaves it ungiven.
//!   The next `Stop` gives it again (D-0033).
//!
//! The ask lives in `threads.result` too: `prompt` is the prompt's key and
//! `asked_at` the time of the open ask. While it is open, and for at most
//! `[done] ask_timeout`, the thread does not show `unfinished` ([`asking`]).
//!
//! A turn that ends stores an outcome in `threads.result`
//! (`docs/reference/book/13-architecture/harness-adapter.md#results-from-children`):
//! `conflicted` if the chain has a conflict, and otherwise `blocked` or
//! `done`. `blocked` means the agent could not go on, so it shows as
//! `blocked` until its next turn. It comes in two cases (D-0036):
//!
//! 1. Kiki asked the agent to finish at an earlier `Stop`, and it stopped
//!    again with unfinished work. Why: its last message ([`ended`]).
//! 2. The turn ended in a harness error (`StopFailure`), or at a usage
//!    limit that kiki did not hand to another account. Why: the error
//!    ([`failed`]).
//!
//! The reason is stored as `why`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

use super::unsaved;
use crate::chain;
use crate::config;
use crate::failure::Failure;
use crate::note;
use crate::operations::locks::Held;
use crate::operations::{self, Context};
use crate::outside::jj;
use crate::store::{Event, Store, new_id, record_event};

/// The `notes.kind` of an ask.
pub const KIND: &str = "finish";

/// The turn whose `Stop` hook runs.
#[derive(Debug, Clone, Copy)]
pub struct Turn<'a> {
    pub thread_id: &'a str,
    pub repo_id: &'a str,
    /// Kiki's session row.
    pub session_id: &'a str,
    pub workspace: &'a Path,
}

/// What [`at_stop`] found.
#[derive(Debug, Default)]
pub struct Decision {
    /// The note that asks, which continues the turn. `None` lets the turn
    /// end.
    pub ask: Option<note::Waiting>,
    /// Whether kiki already asked during this prompt.
    asked_before: bool,
    /// Files of unfinished work, as far as kiki could tell.
    unfinished: usize,
}

impl Decision {
    pub fn asks(&self) -> bool {
        self.ask.is_some()
    }
}

/// Decides, at the main agent's `Stop`, whether to ask it to finish. When
/// it asks, the note is stored and returned, ready for [`note::take`],
/// and the ask is marked open. Call it after catch-up and before any
/// update: kiki asks first and leaves the update waiting
/// (`docs/reference/book/05-cascade.md#notes`).
pub fn at_stop(cx: &Context<'_>, store: &mut Store, turn: Turn<'_>) -> Result<Decision, Failure> {
    let Some(thread) = read(store, turn.thread_id)? else {
        return Ok(Decision::default());
    };
    let key = prompt_key(&thread.result, turn.session_id);
    let earlier = earlier_ask(store, turn.thread_id, &key)?;
    let asked_before = earlier.as_ref().is_some_and(|note| note.attempts > 0);
    let Some(why) = thread.why else {
        return Ok(Decision {
            asked_before,
            ..Decision::default()
        });
    };
    let attempts = config::Config::read()
        .map(|config| config.settings(Some(turn.workspace)).done.ask_attempts)
        .unwrap_or(1);
    let files = unfinished_now(cx, store, &thread, turn)?;
    let mut decision = Decision {
        ask: None,
        asked_before,
        unfinished: files.count,
    };
    if files.count == 0 {
        return Ok(decision);
    }
    // A hook that took the note and died before printing it: give the same
    // ask again, even past the limit. Only a crash does this.
    let ungiven = earlier.as_ref().is_some_and(note::Waiting::ungiven);
    let used = earlier.as_ref().map_or(0, |note| note.attempts);
    if !ungiven && used >= i64::from(attempts) {
        return Ok(decision);
    }
    let text = ask_text(&thread.slug, &files, why);
    let now = cx.now();
    let note_id = store.write(|tx| {
        note::store(tx, turn.thread_id, KIND, &key, &text, now)?;
        // The same prompt asks again: the earlier ask was seen, so it
        // waits again, with the files as they are now.
        tx.execute(
            "UPDATE notes SET text = ?3, seen_at = NULL
             WHERE thread_id = ?1 AND kind = 'finish' AND cause = ?2",
            params![turn.thread_id, key, text],
        )
        .map_err(db("ask again"))?;
        tx.execute(
            "UPDATE threads SET result = json_set(COALESCE(result, '{}'),
               '$.prompt', ?2, '$.asked_at', ?3)
             WHERE thread_id = ?1",
            params![turn.thread_id, key, now],
        )
        .map_err(db("mark the ask"))?;
        tx.query_row(
            "SELECT note_id FROM notes WHERE thread_id = ?1 AND kind = 'finish' AND cause = ?2",
            params![turn.thread_id, key],
            |row| row.get::<_, String>(0),
        )
        .map_err(db("read the ask"))
    })?;
    decision.ask = Some(note::Waiting {
        note_id,
        kind: KIND.to_string(),
        text,
        attempts: used,
        given_session: earlier.as_ref().and_then(|note| note.given_session.clone()),
        given_at: None,
    });
    Ok(decision)
}

/// Records how a turn ended, when kiki did not ask at its `Stop`: the
/// outcome, and that no ask is open. `conflicted` says whether an update
/// at this `Stop` left a conflict. A `blocked` outcome marks the agent
/// `blocked` and raises `agent_blocked` once for the prompt.
///
/// `continues` says that another note at this `Stop` continues the turn,
/// such as a conflict note. Then the agent has not given up, so it is not
/// marked `blocked`.
pub fn ended(
    cx: &Context<'_>,
    store: &mut Store,
    turn: Turn<'_>,
    decision: &Decision,
    conflicted: bool,
    continues: bool,
) -> Result<(), Failure> {
    let now = cx.now();
    store.write(|tx| {
        let (conflicted_row, result): (bool, Option<String>) = tx
            .query_row(
                "SELECT conflicted, result FROM threads WHERE thread_id = ?1",
                [turn.thread_id],
                |row| Ok((row.get::<_, i64>(0)? == 1, row.get(1)?)),
            )
            .map_err(db("read the thread"))?;
        let result: Value = result
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or(Value::Null);
        let outcome = if conflicted || conflicted_row {
            "conflicted"
        } else if decision.asked_before && decision.unfinished > 0 && !continues {
            "blocked"
        } else {
            "done"
        };
        // A `blocked` agent's last message says why it gave up.
        let why = match outcome {
            "blocked" => result.get("last_message").cloned().unwrap_or(Value::Null),
            _ => Value::Null,
        };
        tx.execute(
            "UPDATE threads SET result = json_set(COALESCE(result, '{}'),
               '$.outcome', ?2, '$.asked_at', NULL, '$.why', json(?3))
             WHERE thread_id = ?1",
            params![turn.thread_id, outcome, why.to_string()],
        )
        .map_err(db("store the outcome"))?;
        // A turn that a note goes on with has not ended yet: its result
        // goes to the parent at the `Stop` that ends it.
        if !continues {
            note::children::turn_ended(tx, turn.thread_id, turn.session_id, outcome, now)?;
        }
        if outcome != "blocked" {
            return Ok(());
        }
        tx.execute(
            "UPDATE sessions SET turn = 'blocked' WHERE session_id = ?1",
            [turn.session_id],
        )
        .map_err(db("mark the agent blocked"))?;
        // Another `Stop` in the same prompt, as after another program's
        // hook continued the turn, raises nothing new.
        let key = prompt_key(&result, turn.session_id);
        let raised: bool = tx
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM events WHERE thread_id = ?1
                   AND kind = 'agent_blocked' AND json_extract(detail, '$.prompt') = ?2)",
                params![turn.thread_id, key],
                |row| row.get(0),
            )
            .map_err(db("look for an earlier warning"))?;
        if raised {
            return Ok(());
        }
        record_event(
            tx,
            &Event {
                at: now,
                repo_id: Some(turn.repo_id),
                thread_id: Some(turn.thread_id),
                actor: "kiki",
                kind: "agent_blocked",
                level: "loud",
                detail: json!({
                    "session_id": turn.session_id,
                    "prompt": key,
                    "why": format!(
                        "asked to finish, it stopped with {} of unfinished work",
                        files_word(decision.unfinished)
                    ),
                }),
            },
        )?;
        Ok(())
    })
}

/// Records how a turn ended when a harness error ended it (`StopFailure`),
/// and returns the outcome: `conflicted` if the thread has a conflict, and
/// otherwise `blocked`, with the error as the reason. Runs in the hook's
/// own transaction. Do not call it when kiki hands the thread to another
/// account: then the turn goes on there.
///
/// The failed turn left no last message, so an older turn's message is
/// cleared rather than passed on as this one's.
pub fn failed(
    tx: &rusqlite::Transaction<'_>,
    thread_id: &str,
    session_id: &str,
    error: Option<&str>,
    now: i64,
) -> Result<&'static str, Failure> {
    let conflicted: bool = tx
        .query_row(
            "SELECT conflicted = 1 FROM threads WHERE thread_id = ?1",
            [thread_id],
            |row| row.get(0),
        )
        .map_err(db("read the thread"))?;
    let (outcome, why) = match conflicted {
        true => ("conflicted", None),
        false => (
            "blocked",
            Some(match error {
                Some("rate_limit") => "the turn ended at a usage limit".to_string(),
                error => format!(
                    "the turn ended with an error: {}",
                    error.unwrap_or("unknown")
                ),
            }),
        ),
    };
    tx.execute(
        "UPDATE threads SET result = json_set(COALESCE(result, '{}'),
           '$.outcome', ?2, '$.why', ?3, '$.last_message', NULL,
           '$.session_id', ?4, '$.at', ?5, '$.asked_at', NULL)
         WHERE thread_id = ?1",
        params![thread_id, outcome, why, session_id, now],
    )
    .map_err(db("store the outcome"))?;
    Ok(outcome)
}

/// At a prompt of the main agent: gives the prompt a new key, unless an
/// ask is still open. Runs in the hook's own transaction.
///
/// An open ask keeps its key because Codex turns kiki's answer at `Stop`
/// into a new prompt. A new key would reset the count and ask without
/// end. The cost: a prompt that comes after an interrupt, while an ask
/// is open, gets no ask of its own.
pub fn new_prompt(
    tx: &rusqlite::Transaction<'_>,
    thread_id: &str,
    session_id: &str,
) -> Result<(), Failure> {
    tx.execute(
        "UPDATE threads SET result = json_set(COALESCE(result, '{}'), '$.prompt', ?2)
         WHERE thread_id = ?1 AND json_extract(COALESCE(result, '{}'), '$.asked_at') IS NULL",
        params![thread_id, format!("{session_id}:{}", new_id())],
    )
    .map_err(db("record the prompt"))?;
    Ok(())
}

/// Closes any open ask: a turn ended with an error, or a new harness
/// process started. Runs in the hook's own transaction.
pub fn close(tx: &rusqlite::Transaction<'_>, thread_id: &str) -> Result<(), Failure> {
    tx.execute(
        "UPDATE threads SET result = json_set(result, '$.asked_at', NULL)
         WHERE thread_id = ?1 AND json_extract(result, '$.asked_at') IS NOT NULL",
        [thread_id],
    )
    .map_err(db("close the ask"))?;
    Ok(())
}

/// Whether an ask is open and younger than `timeout`, from the thread's
/// `result`. Until then the thread does not show `unfinished`: the agent
/// may be finishing it right now.
pub fn asking(result: &Value, now: i64, timeout: Duration) -> bool {
    result
        .get("asked_at")
        .and_then(Value::as_i64)
        .is_some_and(|at| now - at < timeout.as_millis() as i64)
}

/// The current prompt's key: the one a prompt hook saved for this session,
/// or the session itself when no prompt came yet, as when a harness
/// starts with its first prompt on the command line.
fn prompt_key(result: &Value, session_id: &str) -> String {
    result
        .get("prompt")
        .and_then(Value::as_str)
        .filter(|key| key.starts_with(&format!("{session_id}:")))
        .map(str::to_string)
        .unwrap_or_else(|| format!("{session_id}:start"))
}

/// The thread as this module needs it.
struct Thread {
    slug: String,
    repo_id: String,
    workspace: PathBuf,
    result: Value,
    /// Why kiki would ask, or `None` if it never asks this thread.
    why: Option<Why>,
}

/// Why finished work matters to this thread.
#[derive(Debug, Clone, Copy)]
enum Why {
    Helper,
    Children,
    Arrival,
}

fn read(store: &Store, thread_id: &str) -> Result<Option<Thread>, Failure> {
    let found = store
        .reader()
        .query_row(
            "SELECT slug, repo_id, workspace_path, result,
                    parent_id IS NOT NULL AND created_by IS NOT NULL,
                    EXISTS (SELECT 1 FROM threads c WHERE c.parent_id = t.thread_id
                              AND c.lifecycle IN ('creating','active','proposed')),
                    lifecycle = 'proposed' OR EXISTS (SELECT 1 FROM arrivals a
                      WHERE a.thread_id = t.thread_id AND a.state IN
                        ('wanted','checking','waiting_approval','ready','moving'))
             FROM threads t WHERE thread_id = ?1 AND lifecycle IN ('active','proposed')",
            [thread_id],
            |row| {
                let result: Option<String> = row.get(3)?;
                let why = if row.get(4)? {
                    Some(Why::Helper)
                } else if row.get(5)? {
                    Some(Why::Children)
                } else if row.get(6)? {
                    Some(Why::Arrival)
                } else {
                    None
                };
                Ok(Thread {
                    slug: row.get(0)?,
                    repo_id: row.get(1)?,
                    workspace: PathBuf::from(row.get::<_, String>(2)?),
                    result: result
                        .and_then(|text| serde_json::from_str(&text).ok())
                        .unwrap_or(Value::Null),
                    why,
                })
            },
        )
        .optional()
        .map_err(db("read the thread"))?;
    Ok(found)
}

/// The ask for this prompt, if one was stored.
fn earlier_ask(
    store: &Store,
    thread_id: &str,
    key: &str,
) -> Result<Option<note::Waiting>, Failure> {
    store
        .reader()
        .query_row(
            "SELECT note_id, kind, text, attempts, given_session, given_at FROM notes
             WHERE thread_id = ?1 AND kind = 'finish' AND cause = ?2",
            params![thread_id, key],
            |row| {
                Ok(note::Waiting {
                    note_id: row.get(0)?,
                    kind: row.get(1)?,
                    text: row.get(2)?,
                    attempts: row.get(3)?,
                    given_session: row.get(4)?,
                    given_at: row.get(5)?,
                })
            },
        )
        .optional()
        .map_err(db("read the ask"))
}

/// Unfinished work as it is on disk now.
struct Files {
    count: usize,
    /// Their paths, if jj could be read. Unsaved files come last.
    names: Vec<String>,
}

/// Saves the folder with jj, then reads the thread's unfinished work. The
/// agent may have edited files since jj last looked, and only a snapshot
/// shows them.
///
/// The snapshot needs the thread and repo locks. A hook never waits, so if
/// either is busy, or jj fails, this falls back to what kiki last saved.
fn unfinished_now(
    cx: &Context<'_>,
    store: &mut Store,
    thread: &Thread,
    turn: Turn<'_>,
) -> Result<Files, Failure> {
    let depth = operations::depth(store, turn.thread_id)?;
    let mut held = Held::new(&cx.locks);
    if held.thread(turn.thread_id, depth, Duration::ZERO).is_err()
        || held.repo(&thread.repo_id, Duration::ZERO).is_err()
    {
        return saved(store, turn.thread_id);
    }
    let Ok(found) = unsaved::snapshot(cx, &thread.workspace, &held.fds()) else {
        return saved(store, turn.thread_id);
    };
    let now = cx.now();
    store.write(|tx| unsaved::record(tx, turn.thread_id, &found.paths, now))?;
    drop(held);
    let Ok(repo) = super::close::repo_of(store, &thread.repo_id) else {
        return saved(store, turn.thread_id);
    };
    let heads = jj::list_op_heads(&repo.op_heads_path).unwrap_or_default();
    let [op] = heads.as_slice() else {
        return saved(store, turn.thread_id);
    };
    let chain = chain::read_thread(cx, store.reader(), &repo.root_path, op, turn.thread_id)
        .ok()
        .flatten()
        .filter(|chain| chain.diverged.is_none());
    let Some(chain) = chain else {
        return saved(store, turn.thread_id);
    };
    let mut names: Vec<String> = chain.unfinished_files.into_iter().collect();
    names.extend(found.paths);
    Ok(Files {
        count: names.len(),
        names,
    })
}

/// Unfinished work as kiki last saved it, without names.
fn saved(store: &Store, thread_id: &str) -> Result<Files, Failure> {
    let found = unsaved::unfinished(store.reader(), thread_id)?;
    Ok(Files {
        count: found.files().max(0) as usize,
        names: Vec::new(),
    })
}

/// The note that asks. It names up to five files, the reason, and both
/// ways to answer.
fn ask_text(slug: &str, files: &Files, why: Why) -> String {
    let shown = match files.names.len() {
        0 => files_word(files.count),
        n if n <= 5 => format!("{} ({})", files_word(n), files.names.join(", ")),
        n => format!(
            "{} ({}, and {} more)",
            files_word(n),
            files.names[..5].join(", "),
            n - 5
        ),
    };
    let reason = match why {
        Why::Helper => "Its parent thread uses only finished work.",
        Why::Children => "Its child threads use only finished work.",
        Why::Arrival => "It was asked to arrive, and only finished work arrives.",
    };
    format!(
        "[kiki note] This turn is ending, but the thread {slug} has unfinished work: \
         {shown}. {reason} Finish it with `kk done -m \"<what and why>\"`, or say why it \
         is not finished yet. Then stop."
    )
}

fn files_word(count: usize) -> String {
    match count {
        1 => "1 file".to_string(),
        n => format!("{n} files"),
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
