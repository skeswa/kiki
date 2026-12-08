//! What `kk hook <event>` writes down about an agent, and the base updates
//! it runs at a safe moment.
//!
//! A harness runs `kk hook` at each of its hooks, with the event's details
//! as JSON on standard input. [`record`] saves the harness's session id,
//! the last hook, the agent's turn, and how much background work is going
//! on. It also works out whether this hook is a safe moment for the
//! thread's files: a batch in Claude Code's main agent, or the end of a
//! turn, with no background work known
//! (`docs/reference/book/05-cascade.md#safe-moments`). After catch-up,
//! [`update_now`] runs the thread's waiting update at that moment. See
//! `docs/reference/book/13-architecture/harness-adapter.md`.
//!
//! A prompt hook waits while kiki moves the thread's files, so a prompt
//! never enters a half-moved folder ([`prompt_may_enter`]).
//!
//! Last, a hook that can carry text gives the thread's waiting notes, and
//! a later hook of the same session marks them seen ([`crate::note`]). At
//! `Stop`, it may also ask the agent to finish its work, and it stores the
//! turn's outcome ([`super::ask`]).
//!
//! Every write is one short transaction. A hook that fails here ends with
//! code 0 anyway, and the next hook catches up
//! (`harness-adapter.md#hooks-never-block`).

use std::path::{Path, PathBuf};

use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::json;

use super::ask;
use crate::config;
use crate::failure::Failure;
use crate::note::{self, Chance};
use crate::operations::Context;
use crate::operations::locks::{Held, Taken};
use crate::outside::harness::{Harness, HarnessKind, HookEvent, HookKind, HookOutput, HookReply};
use crate::store::{Event, Store, record_event};
use crate::update::due;
use crate::update::moment::{self, Moment};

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
    pid: Option<i32>,
}

/// What [`record`] saw, for the steps after catch-up.
#[derive(Debug, Default)]
pub struct Recorded {
    /// What the hook prints if nothing more happens.
    pub output: HookOutput,
    /// The safe moment this hook stands at, if any.
    pub moment: Option<Moment>,
    /// The hook, when it is one of kiki's agents and may still answer.
    found: Option<Found>,
}

/// One of kiki's agents' hooks, as the steps after catch-up need it.
#[derive(Debug)]
struct Found {
    thread_id: String,
    repo_id: String,
    session_id: String,
    workspace: PathBuf,
    /// `autonomous` or `guarded`.
    mode: String,
    harness: HarnessKind,
    event: HookEvent,
    /// The chance this hook gives to carry notes, if any.
    chance: Option<Chance>,
    /// Text that goes before the notes: the session-start text, or a word
    /// about an update that a crash cut short.
    before: Vec<String>,
    /// At `Stop`: notes that waited before this hook, which the agent
    /// should have had during the turn. A crash kept them back. Kiki
    /// continues the turn for them (D-0033).
    missed: Vec<String>,
    /// At a `Stop` that ends a continued turn: notes that kiki already
    /// continued a turn for, which still show as not seen. Kiki gives up
    /// on them instead of continuing again (D-0033).
    abandoned: Vec<String>,
}

/// What a hook prints, and the notes in it. The caller marks the notes as
/// given once the text is out ([`crate::note::given`]).
#[derive(Debug, Default)]
pub struct Answer {
    pub output: HookOutput,
    pub notes: Vec<String>,
    pub session_id: String,
}

/// Records one hook event for the thread named by `KIKI_THREAD`, and
/// returns what the hook should print.
///
/// Without `KIKI_THREAD`, or without a live run of that thread, the hook
/// is not one of kiki's agents and does nothing.
pub fn record(
    cx: &Context<'_>,
    store: &mut Store,
    event_name: &str,
    input: impl FnOnce() -> Vec<u8>,
) -> Result<Recorded, Failure> {
    let outside = cx.outside;
    let state_dir = cx.state_dir.as_path();
    let Some(thread_id) = std::env::var("KIKI_THREAD")
        .ok()
        .filter(|id| !id.is_empty())
    else {
        return Ok(Recorded::default());
    };
    let Some(live) = read_live(store, &thread_id)? else {
        return Ok(Recorded::default());
    };
    let harness = outside.harness(live.harness);
    // An event kiki does not listen to, such as `wait` before the wake
    // step exists, or a payload it cannot read: nothing to record.
    let Ok(event) = harness.parse_hook(event_name, &input()) else {
        return Ok(Recorded::default());
    };
    // A hook from another conversation than the one this run reported,
    // such as a second harness left in the same folder, is not this run's.
    // Only `SessionStart` may bring a new id, as after `/clear`.
    let other_session = matches!(
        (&live.harness_session_id, &event.session_id),
        (Some(known), Some(sent)) if known != sent
    );
    if other_session && !matches!(event.kind, HookKind::SessionStarted { .. }) {
        return Ok(Recorded::default());
    }

    // A prompt waits while files move, and may be refused if they move
    // for too long.
    let mut before = Vec::new();
    if matches!(event.kind, HookKind::PromptSubmitted { .. }) && event.agent_id.is_none() {
        match prompt_may_enter(cx, store, &live)? {
            Entry::Refused(text) => {
                return Ok(Recorded {
                    output: harness.reply(&event, &HookReply::RefusePrompt(text)),
                    ..Recorded::default()
                });
            }
            Entry::Enters(words) => before = words,
        }
        if let Some(pid) = live.pid {
            moment::note_tool_servers(cx, store, &live.session_id, pid)?;
        }
    }

    let now = outside.clock.now_ms();
    // Only a usage limit needs the settings, so the file is read only
    // then. A mistake in the file must not lose this record, so the
    // settings are read the forgiving way, with defaults for bad values.
    // The other accounts listed are named in the `usage_limit` event.
    //
    // With `[accounts] handoff = "auto"`, kiki also chooses the account to
    // hand the thread to. That asks the harness about logins, so it runs
    // here, before the write. A second report of the same cut-off turn
    // hands nothing off again.
    let (limited_for, accounts, handoff) = match &event.kind {
        HookKind::StopFailed { error } if error.as_deref() == Some("rate_limit") => {
            match config::Config::read() {
                Ok(config) => {
                    let settings = config.settings(Some(&live.workspace));
                    let handoff = match live.turn.as_deref() {
                        Some("blocked") => None,
                        _ => note::wake::handoff_target(
                            cx,
                            store.reader(),
                            &settings,
                            live.harness,
                            &live.account,
                        ),
                    };
                    (
                        settings.accounts.limited_for.as_millis() as i64,
                        super::accounts::listed(&settings, live.harness).to_vec(),
                        handoff,
                    )
                }
                // No home folder: the documented default of 5 hours.
                Err(_) => (5 * 60 * 60 * 1000, Vec::new(), None),
            }
        }
        _ => (0, Vec::new(), None),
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
                handoff: handoff.as_deref(),
            },
            folder_found.as_deref(),
        )
    })?;

    let moment = safe_moment(cx, store, &live, &event)?;
    let chance = chance(&event);
    if let HookKind::SessionStarted { .. } = event.kind {
        before.insert(0, session_start_text(&live));
    }
    // What waited before this `Stop`, and before any update it runs.
    let missed: Vec<String> = match chance {
        Some(Chance::Stop) => note::waiting(store, &thread_id, &live.session_id, Chance::Stop)?
            .into_iter()
            // An ask to finish is decided afresh at each `Stop`
            // ([`super::ask`]), so it is never carried over here.
            .filter(|waiting| waiting.kind != super::ask::KIND)
            .filter(|waiting| {
                waiting.ungiven()
                    || matches!(waiting.kind.as_str(), "update" | "conflict" | "recovery")
            })
            .map(|waiting| waiting.note_id)
            .collect(),
        _ => Vec::new(),
    };
    // At most one continuation for each `Stop` (D-0033). `stop_hook_active`
    // says this turn was already continued. Then a missed note is not
    // given here. One that kiki already continued a turn for is given up,
    // loudly. Any other waits for the next prompt. Without this cap, two
    // hooks could pass the turn back and forth like a ball, forever.
    let (missed, abandoned) = match event.kind {
        HookKind::Stopped {
            continued: true, ..
        } => {
            let before = note::continued_for(store.reader(), &thread_id, &live.session_id)?;
            let abandoned = missed
                .into_iter()
                .filter(|id| before.contains(id))
                .collect();
            (Vec::new(), abandoned)
        }
        _ => (missed, Vec::new()),
    };
    let output = match before.is_empty() {
        true => HookOutput::default(),
        false => harness.reply(&event, &HookReply::Context(before.join("\n\n"))),
    };
    Ok(Recorded {
        output,
        moment,
        found: Some(Found {
            thread_id,
            repo_id: live.repo_id.clone(),
            session_id: live.session_id.clone(),
            workspace: live.workspace.clone(),
            mode: live.mode.clone(),
            harness: live.harness,
            event,
            chance,
            before,
            missed,
            abandoned,
        }),
    })
}

/// The chance a hook gives to carry notes to the main agent
/// (`docs/reference/book/05-cascade.md#notes`). A subagent's hook gives
/// none: its text would reach the subagent, not the main agent.
fn chance(event: &HookEvent) -> Option<Chance> {
    if event.agent_id.is_some() {
        return None;
    }
    match event.kind {
        HookKind::SessionStarted { .. } => Some(Chance::SessionStart),
        HookKind::PromptSubmitted { .. } => Some(Chance::Prompt),
        HookKind::ToolBatchEnded { .. } | HookKind::ToolUsed { .. } => Some(Chance::AfterTools),
        HookKind::Stopped { .. } => Some(Chance::Stop),
        _ => None,
    }
}

/// Whether a hook shows that the main agent went on after an earlier
/// hook gave it a note, so that note counts as seen. A session start does
/// not: a compaction or `/clear` may have dropped the note. Neither does
/// a turn that ended with an error, which may have come before the model
/// read anything.
fn went_on(event: &HookEvent) -> bool {
    event.agent_id.is_none()
        && matches!(
            event.kind,
            HookKind::PromptSubmitted { .. }
                | HookKind::ToolBatchEnded { .. }
                | HookKind::ToolUsed { .. }
                | HookKind::Stopped { .. }
                | HookKind::PermissionRequested
                | HookKind::Notified { .. }
        )
}

/// Whether this hook is a safe moment for its own thread's files
/// (`docs/reference/book/05-cascade.md#safe-moments`). It reads the
/// session as this hook just saved it.
fn safe_moment(
    cx: &Context<'_>,
    store: &Store,
    live: &Live,
    event: &HookEvent,
) -> Result<Option<Moment>, Failure> {
    // A hook inside a subagent is never one: the main agent may be
    // working too (`05-cascade.md#background-tasks-and-subagents`).
    if event.agent_id.is_some() {
        return Ok(None);
    }
    let background: Option<i64> = store
        .reader()
        .query_row(
            "SELECT background FROM sessions WHERE session_id = ?1",
            [&live.session_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("read the session"))?
        .flatten();
    Ok(match (&event.kind, live.harness) {
        // Codex has no hook for a whole batch, so its threads update only
        // when a turn ends (`harness-adapter.md#codex`).
        (HookKind::ToolBatchEnded { .. }, HarnessKind::ClaudeCode) if background == Some(0) => {
            Some(Moment::Batch)
        }
        (HookKind::Stopped { .. }, HarnessKind::ClaudeCode) if background == Some(0) => {
            Some(Moment::Stop)
        }
        // Codex lists no background tasks at `Stop`, so kiki looks for
        // programs that its harness started since the first prompt.
        (HookKind::Stopped { .. }, HarnessKind::Codex) => {
            let quiet = match live.pid {
                // No list from the first prompt means kiki cannot tell.
                Some(pid) => moment::new_processes(cx, store, &live.session_id, pid)?
                    .is_some_and(|new| new.is_empty()),
                None => false,
            };
            quiet.then_some(Moment::Stop)
        }
        _ => None,
    })
}

/// The steps after catch-up: runs the thread's waiting update if this
/// hook is a safe moment, then gives the notes that this hook can carry
/// (`docs/reference/book/05-cascade.md#notes`).
///
/// | Hook                         | Notes it gives                              |
/// | ---------------------------- | ------------------------------------------- |
/// | Session start, prompt        | every waiting note                          |
/// | `PostToolBatch`, `PostToolUse` | every waiting note, with this batch's own |
/// | `Stop`                       | conflicts, an ask to finish, and notes a crash kept back |
///
/// Text at `Stop` continues the turn, so an ordinary update note from this
/// `Stop` waits for the next prompt. A note a crash kept back continues a
/// turn at most once: at the `Stop` of a continued turn it is not given
/// again (D-0033). An ask to finish comes first and
/// leaves the update waiting ([`super::ask`]).
///
/// A hook never fails because of this: on any error the agent goes on,
/// and the next hook or the watcher tries again.
pub fn update_now(cx: &Context<'_>, store: &mut Store, recorded: Recorded) -> Answer {
    let Recorded {
        output,
        moment,
        found,
    } = recorded;
    let Some(found) = found else {
        return Answer {
            output,
            ..Answer::default()
        };
    };
    let turn = ask::Turn {
        thread_id: &found.thread_id,
        repo_id: &found.repo_id,
        session_id: &found.session_id,
        workspace: &found.workspace,
    };
    // At the main agent's `Stop`, kiki may ask it to finish its work. Then
    // the turn goes on, so the update waits for the `Stop` that ends it
    // (`docs/reference/book/05-cascade.md#notes`).
    let ends_turn = found.chance == Some(Chance::Stop);
    // A `kk done` that the sandbox stopped left a request to finish the
    // work now (`03-threads.md#finishing-work`). A failure is a loud
    // event, and the ask below still sees the unfinished work.
    if ends_turn
        && let Some(Ok(finished)) =
            super::done_request::carry_out(cx, store, &found.thread_id, &found.workspace)
    {
        let _ = super::done_request::exclude(&finished.repo.root_path);
    }
    let decision = match ends_turn {
        true => ask::at_stop(cx, store, turn).unwrap_or_default(),
        false => ask::Decision::default(),
    };
    let mut conflicted = false;
    if let Some(moment) = moment
        && !decision.asks()
        && let Ok(due::Due::Ran(update)) = due::run(cx, store, &found.thread_id, Some(moment))
    {
        conflicted = update["conflicts"]
            .as_array()
            .is_some_and(|conflicts| !conflicts.is_empty());
    }
    // A helper that is ready folds into this thread at its safe moment
    // (`docs/reference/book/07-publishing.md#folding-into-a-parent`).
    // Its cleanup ends terminals, which a hook leaves to the watcher or a
    // command. The fold's note is given below with the others.
    if let Some(moment) = moment
        && !decision.asks()
    {
        let _ = crate::arrive::fold_into(cx, store, &found.thread_id, Some(moment), false);
    }
    // Give up on notes that a continued turn did not get across, before
    // choosing what this hook gives, so none of them goes out again.
    let _ = note::abandon(
        store,
        note::Target {
            repo_id: &found.repo_id,
            thread_id: &found.thread_id,
            session_id: &found.session_id,
        },
        &found.abandoned,
        cx.now(),
    );
    // An update's note is stored with its result. A crash here leaves it
    // ungiven, and the next chance gives it.
    cx.stop("note.take:before");
    let notes = match found.chance {
        Some(chance) => give(cx, store, &found, chance, decision.ask.as_ref()).unwrap_or_default(),
        None => note::Given::default(),
    };
    if ends_turn && !decision.asks() {
        let _ = ask::ended(cx, store, turn, &decision, conflicted, !notes.is_empty());
    }
    cx.stop("note.give:before");
    let harness = cx.outside.harness(found.harness);
    let mut texts = found.before.clone();
    texts.extend(notes.texts.iter().cloned());
    let reply = match (found.chance, texts.is_empty()) {
        (_, true) => HookReply::Nothing,
        (Some(Chance::Stop), false) => HookReply::ContinueTurn(texts.join("\n\n")),
        (_, false) => HookReply::Context(texts.join("\n\n")),
    };
    Answer {
        output: match reply {
            HookReply::Nothing => output,
            reply => harness.reply(&found.event, &reply),
        },
        notes: notes.ids,
        session_id: found.session_id,
    }
}

/// Takes the notes this hook may give. `ask` is the note that asks the
/// agent to finish, at a `Stop` that asks. An ask goes at no other time:
/// at a later prompt or batch it would only confuse.
fn give(
    cx: &Context<'_>,
    store: &mut Store,
    found: &Found,
    chance: Chance,
    ask: Option<&note::Waiting>,
) -> Result<note::Given, Failure> {
    let waiting = note::waiting(store, &found.thread_id, &found.session_id, chance)?;
    let mut chosen: Vec<note::Waiting> = waiting
        .into_iter()
        .filter(|waiting| waiting.kind != ask::KIND)
        .filter(|waiting| match chance {
            // Only an autonomous thread's turn goes on for a conflict. A
            // guarded thread's note waits for the next prompt
            // (the table in `05-cascade.md#conflicts`).
            Chance::Stop => {
                (waiting.kind == "conflict" && found.mode == "autonomous")
                    || found.missed.contains(&waiting.note_id)
            }
            _ => true,
        })
        .collect();
    chosen.extend(ask.cloned());
    if chosen.is_empty() {
        return Ok(note::Given::default());
    }
    note::take(
        store,
        note::Target {
            repo_id: &found.repo_id,
            thread_id: &found.thread_id,
            session_id: &found.session_id,
        },
        chance,
        &chosen,
        note::attempts(&found.workspace),
        cx.now(),
    )
}

/// Records that a hook printed its notes. Call it after the print.
pub fn printed(cx: &Context<'_>, store: &mut Store, answer: &Answer) {
    cx.stop("note.give:after");
    let _ = note::given(store, &answer.notes, &answer.session_id, cx.now());
}

/// What happens to a new prompt.
enum Entry {
    /// It goes in, with these words before its notes.
    Enters(Vec<String>),
    /// It is refused, with this text for the sender.
    Refused(String),
}

/// Lets a prompt in only when no update is moving the thread's files
/// (`docs/reference/book/05-cascade.md#when-a-prompt-arrives-during-an-update`).
///
/// 1. If a crash left a move half done, the prompt first finishes it when
///    the agent is idle. Otherwise it goes in with a note to run `kk sync`.
/// 2. The hook marks the session: a prompt is waiting. Then it tries for
///    the thread's lock, which every update holds.
/// 3. An update that has touched no file sees the mark at its next step.
///    Once the mark is 3 seconds old, it gives way and tries later.
/// 4. An update that is moving files goes on. The prompt waits for it,
///    until shortly before the hook's own 120-second limit. Then it
///    refuses this one prompt, and the sender may send it again.
///
/// Every wait reads kiki's clock, so tests move time instead of sleeping.
fn prompt_may_enter(cx: &Context<'_>, store: &mut Store, live: &Live) -> Result<Entry, Failure> {
    let mut notes = Vec::new();
    if cut_short(store, &live.thread_id)? {
        let _ = due::run(cx, store, &live.thread_id, None);
        if cut_short(store, &live.thread_id)? {
            notes.push(format!(
                "[kiki note] An update of the thread {} was cut short while it moved files. \
                 Some files may be old. `kk sync`, run alone, finishes it.",
                live.slug
            ));
        }
    }

    let start = cx.now();
    store.write(|tx| {
        tx.execute(
            "UPDATE sessions SET prompt_waiting = ?1 WHERE session_id = ?2",
            params![start, live.session_id],
        )
        .map_err(db("mark the waiting prompt"))?;
        Ok(())
    })?;
    let clock = &cx.outside.clock;
    let depth = crate::operations::depth(store, &live.thread_id)?;
    let refuse_at = start + moment::PROMPT_REFUSE_AFTER_MS;
    let mut told = false;
    let entry = loop {
        let mut held = Held::new(&cx.locks);
        match held.thread(&live.thread_id, depth, std::time::Duration::ZERO) {
            Ok(()) => break Entry::Enters(Vec::new()),
            Err(Taken::Busy) => {}
            Err(Taken::Failed(failure)) => {
                clear_prompt_mark(store, &live.session_id)?;
                return Err(failure);
            }
        }
        drop(held);
        // Shortly before the harness would kill this hook, it decides,
        // whatever holds the lock. A killed hook would record no prompt,
        // and the agent would then look idle while it works. Only moving
        // files keep a prompt out. Any other holder, such as `kk done`
        // running a long check, leaves the files alone, so the prompt goes
        // in. An update that is still saving then gives way before it
        // moves anything (`Update::may_start` in `src/update.rs`).
        if cx.now() >= refuse_at {
            if moving(store.reader(), &live.thread_id)? {
                break Entry::Refused("kiki is moving files, send it again".to_string());
            }
            let now = cx.now();
            store.write(|tx| {
                crate::store::set_meta(
                    tx,
                    &crate::update::prompt_in_key(&live.thread_id),
                    &now.to_string(),
                )
            })?;
            break Entry::Enters(Vec::new());
        }
        if !told {
            clock.waiting("prompt", Some(refuse_at));
            told = true;
        }
        let pause = clock
            .recheck_every()
            .unwrap_or(std::time::Duration::from_millis(20))
            .min(std::time::Duration::from_millis(20));
        std::thread::sleep(pause);
    };
    clock.waiting("prompt", None);
    Ok(match entry {
        // The mark stays until the prompt is recorded, in the same write
        // that marks the turn `working`. Until then the watcher does not
        // take the agent for idle. An update that finished while the
        // prompt waited goes in with it, as the note
        // (`05-cascade.md#when-a-prompt-arrives-during-an-update`); the
        // hook's last step gives it.
        Entry::Enters(_) => Entry::Enters(notes),
        refused => {
            clear_prompt_mark(store, &live.session_id)?;
            refused
        }
    })
}

fn clear_prompt_mark(store: &mut Store, session_id: &str) -> Result<(), Failure> {
    store.write(|tx| {
        tx.execute(
            "UPDATE sessions SET prompt_waiting = NULL WHERE session_id = ?1",
            [session_id],
        )
        .map_err(db("clear the waiting prompt"))?;
        Ok(())
    })
}

/// Whether an update of the thread is past its point: jj has begun to
/// record the move, so it only goes forward. A wake waits for it too, so
/// a turn never starts on half-moved files ([`crate::note::wake`]).
pub(crate) fn moving(conn: &rusqlite::Connection, thread_id: &str) -> Result<bool, Failure> {
    conn.query_row(
        // A fold moves the parent's files, and its row sits on the
        // child, with the parent in its plan.
        "SELECT EXISTS (SELECT 1 FROM operations o JOIN operation_steps s USING (operation_id)
               WHERE ((o.thread_id = ?1 AND o.kind = 'update')
                   OR (o.kind = 'arrive' AND json_extract(o.plan, '$.parent_id') = ?1))
                 AND o.state = 'running'
                 AND s.kind = 'prepare' AND s.state IN ('started','done'))",
        [thread_id],
        |row| row.get(0),
    )
    .map_err(db("look for files that move"))
}

/// Whether a crash cut an update short after files began to move.
fn cut_short(store: &Store, thread_id: &str) -> Result<bool, Failure> {
    moving(store.reader(), thread_id)
}

fn read_live(store: &Store, thread_id: &str) -> Result<Option<Live>, Failure> {
    store
        .reader()
        .query_row(
            "SELECT t.repo_id, t.slug, t.mode, t.harness, t.workspace_path, t.base_change,
                    p.slug, s.session_id, s.account, s.harness_session_id, s.turn, s.pid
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
                        pid: row.get(11)?,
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
    if went_on(event) {
        note::mark_seen(tx, session, now)?;
    }
    // A hook that carries a subagent's id shows that the subagent still
    // works ([`super::subagents`]).
    if let Some(agent_id) = &event.agent_id
        && !matches!(event.kind, HookKind::SubagentStopped)
    {
        super::subagents::seen(tx, session, agent_id, now)?;
    }
    // A hook of a new turn shows that a sent wake arrived
    // (`harness-adapter.md#knowing-that-it-arrived`).
    if !in_subagent {
        match &event.kind {
            HookKind::PromptSubmitted { prompt } => {
                note::wake::confirm(tx, &live.thread_id, session, Some(prompt), now)?;
            }
            HookKind::ToolBatchEnded { .. }
            | HookKind::ToolUsed { .. }
            | HookKind::Stopped { .. }
            | HookKind::StopFailed { .. }
            | HookKind::PermissionRequested
            | HookKind::Notified { .. } => {
                note::wake::confirm(tx, &live.thread_id, session, None, now)?;
            }
            _ => {}
        }
    }

    match &event.kind {
        HookKind::SessionStarted { source } => {
            set(
                "harness_session_id = COALESCE(?2, harness_session_id),
                 state = CASE WHEN state = 'claimed' THEN 'running' ELSE state END",
                &[&event.session_id],
            )?;
            // No subagent outlives its session, so the count starts again
            // (D-0034).
            let subagents =
                super::subagents::clear(tx, &live.repo_id, &live.thread_id, session, now)?;
            // A new process has no background work yet. After `/clear` or a
            // compaction the same process goes on, and so may its
            // background tasks, but not its subagents.
            if matches!(source.as_deref(), None | Some("startup") | Some("resume")) {
                set("background = 0, turn = COALESCE(turn, 'idle')", &[])?;
                // An ask to the old process is over.
                ask::close(tx, &live.thread_id)?;
            } else {
                set("background = MAX(background - ?2, 0)", &[&subagents])?;
            }
            check_account_folder(tx, harness, state_dir, live, folder_found, now)?;
        }
        HookKind::PromptSubmitted { .. } => {
            set(
                "turn = 'working', stop_error = NULL, prompt_waiting = NULL",
                &[],
            )?;
            if !in_subagent {
                ask::new_prompt(tx, &live.thread_id, session)?;
            }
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
                // A batch kiki cannot read makes the count unknown until a
                // `Stop` lists the tasks again.
                let calls = background_calls.map(|calls| calls as i64);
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
            if let Some(agent_id) = &event.agent_id {
                super::subagents::forget(tx, session, agent_id)?;
            }
            set("background = MAX(background - 1, 0)", &[])?;
        }
        HookKind::Stopped {
            last_message,
            background_tasks,
            continued,
        } => {
            // Another program's `Stop` hook continued this turn. Kiki no
            // longer takes this session for idle (`05-cascade.md#idle-agents`).
            if *continued {
                continued_elsewhere(tx, live, now)?;
            }
            // Claude Code lists the background tasks at `Stop`, so the
            // count starts again from that list, plus subagents still
            // running. If the list also names subagents, they count twice,
            // which only makes kiki wait longer. A subagent with no hook
            // of its own for 30 minutes counts as gone now that the main
            // agent is at `Stop` (D-0034). Codex gives no list, so the
            // count becomes unknown.
            let background = match background_tasks {
                Some(tasks) => {
                    if !in_subagent {
                        super::subagents::assume_ended(tx, &live.thread_id, session, now)?;
                    }
                    Some(*tasks as i64 + super::subagents::count(tx, &live.thread_id, session)?)
                }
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
            ask::close(tx, &live.thread_id)?;
            stopped_by_error(tx, live, error.as_deref(), &limit, now)?;
            // An error ended the turn, so its outcome is `blocked`, and the
            // parent hears of it, once (D-0036). A handoff to another
            // account goes on with the turn instead.
            if live.turn.as_deref() != Some("blocked") && limit.handoff.is_none() {
                let outcome = ask::failed(tx, &live.thread_id, session, error.as_deref(), now)?;
                note::children::turn_ended(tx, &live.thread_id, session, outcome, now)?;
            }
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
                if let Some(account) = limit.handoff
                    && live.turn.as_deref() != Some("blocked")
                {
                    note::wake::save_handoff(tx, &live.thread_id, account, now)?;
                }
            }
        }
        // The last hook is enough: catch-up reads it when the process is
        // gone, and then counts the end as clean rather than a crash. No
        // subagent outlives the session, so their count goes (D-0034).
        HookKind::SessionEnded { .. } => {
            let subagents =
                super::subagents::clear(tx, &live.repo_id, &live.thread_id, session, now)?;
            set("background = MAX(background - ?2, 0)", &[&subagents])?;
        }
    }
    Ok(())
}

/// What a usage limit needs from the settings.
struct Limit<'a> {
    /// How long a limit mark lasts, in milliseconds.
    lasts: i64,
    /// The accounts listed for the thread's harness.
    accounts: &'a [String],
    /// The account to hand the thread to, if kiki hands it off.
    handoff: Option<&'a str>,
}

/// Raises an attention event once when a turn ends with an error: a
/// `usage_limit` for a usage limit, or `agent_blocked` for any other error
/// (`docs/reference/book/12-observability.md#attention-events`). A second
/// report of the same cut-off turn raises nothing.
///
/// When kiki hands the thread to another account, the limit is only
/// recorded, as the silent `usage_limit_seen`; the restart raises the soft
/// `handed_off`. Otherwise `usage_limit` says "kiki did not move the
/// thread", and names the command that would, for each other listed
/// account with no limit mark (`harness-adapter.md#at-a-usage-limit`).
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
    let (kind, detail) = if error == Some("rate_limit")
        && let Some(account) = limit.handoff
    {
        (
            "usage_limit_seen",
            json!({
                "session_id": live.session_id,
                "account": live.account,
                "handing_to": account,
            }),
        )
    } else if error == Some("rate_limit") {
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
            level: if kind == "usage_limit_seen" {
                "silent"
            } else {
                "loud"
            },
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

/// Records, once for each session, that a turn was continued by someone
/// other than kiki. Kiki continues a turn only after it records the
/// `turn_continued` event ([`note::take`]), as when it gives a conflict
/// note or asks the agent to finish.
fn continued_elsewhere(tx: &Transaction<'_>, live: &Live, now: i64) -> Result<(), Failure> {
    let known: bool = tx
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM events WHERE thread_id = ?1
               AND kind IN (?2, 'turn_continued')
               AND json_extract(detail, '$.session_id') = ?3)",
            params![live.thread_id, moment::CONTINUED_ELSEWHERE, live.session_id],
            |row| row.get(0),
        )
        .map_err(db("look for a continued turn"))?;
    if known {
        return Ok(());
    }
    record_event(
        tx,
        &Event {
            at: now,
            repo_id: Some(&live.repo_id),
            thread_id: Some(&live.thread_id),
            actor: "kiki",
            kind: moment::CONTINUED_ELSEWHERE,
            level: "silent",
            detail: json!({ "session_id": live.session_id }),
        },
    )?;
    Ok(())
}

/// Keeps a record of each subagent that starts or stops, so `Stop` can
/// count the ones still running ([`super::subagents`]). The schema has one number for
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
