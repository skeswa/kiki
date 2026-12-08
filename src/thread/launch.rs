//! Launching an agent once. See
//! `docs/reference/book/13-architecture/terminal-runtime.md#launching-an-agent-once`.
//!
//! Two agents in one workspace would overwrite each other's work. Rex has
//! no request key, a value that would let it spot a repeated call, so a
//! lost reply could lead to two terminals. Kiki lets both happen and lets
//! only one start an agent, as a ticket admits only the first person who
//! shows it:
//!
//! 1. [`start_agent`] writes a `planned` session row with a new attempt
//!    number and a deadline, then asks Rex for one terminal that runs
//!    `kk launch <thread> <attempt>`.
//! 2. [`launcher`], which is `kk launch`, checks its folder and claims the
//!    attempt in the database. Only a change from `planned` counts, so the
//!    first claim wins. Then it replaces itself with the harness.
//!
//! A lost reply is not sent again: kiki waits for the claim, which names
//! the terminal.

use std::path::PathBuf;
use std::time::Duration;

use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::json;

use super::{accounts, rex_server};
use crate::catchup::agents;
use crate::config;
use crate::failure::Failure;
use crate::operations::Context;
use crate::operations::locks::Taken;
use crate::outside::harness::{HarnessKind, LaunchSpec, Permissions};
use crate::outside::rex::SHELL_FLAVOR;
use crate::outside::{Outside, RexError};
use crate::store::{Event, Store, new_id, record_event};

/// How long an attempt may wait for its launcher's claim.
pub const LAUNCH_DEADLINE_MS: i64 = 60_000;

/// How long kiki waits for Rex's reply to the call that makes a terminal.
/// It can be short: a late or lost reply is harmless, because kiki then
/// waits for the claim instead of calling again.
const REPLY_WAIT: Duration = Duration::from_millis(250);

/// How long one control call made while waiting for the claim may take.
const CALL_WAIT: Duration = Duration::from_secs(5);

/// How often a waiting `kk` reads the attempt again.
const POLL: Duration = Duration::from_millis(5);

/// The message that resumes a conversation when no prompt is waiting.
/// Both adapters resume with a message, but the book names none for a
/// restart with nothing waiting, so this text is kiki's own choice
/// (issue #30).
pub const RESUME_TEXT: &str =
    "kiki started this session again. Go on with your task if one is unfinished; otherwise stop.";

/// An attempt whose launcher has claimed it.
#[derive(Debug, Clone)]
pub struct Started {
    pub session_id: String,
    pub attempt: i64,
    /// `claimed`, or `running` if the session-start hook already came.
    pub state: String,
    /// The thread's Rex session, if kiki could find it.
    pub rex_session: Option<String>,
    /// The terminal that claimed the attempt.
    pub rex_block: Option<String>,
    /// True if Rex's reply to the call never came.
    pub reply_lost: bool,
    /// Problems that do not stop the command.
    pub warnings: Vec<String>,
}

/// One thread's facts that a launch needs.
struct ThreadRow {
    thread_id: String,
    repo_id: String,
    repo_root: PathBuf,
    slug: String,
    lifecycle: String,
    harness: String,
    permissions: String,
    account: String,
    workspace: PathBuf,
    rex_session: Option<String>,
}

/// Starts a thread's agent: makes sure the dedicated Rex server runs,
/// plans a new attempt, asks Rex for the agent terminal, and waits until
/// the launcher has claimed the attempt.
///
/// `reason` is the session row's reason, such as `new` or `restart`. For
/// `new`, the first waiting `prompt` note of the thread becomes the
/// harness's first prompt. Fails with code 4 if the thread already has a
/// live agent, with code 5 if Rex cannot be used, and with code 1 if no
/// launcher claims the attempt before its deadline.
pub fn start_agent(
    cx: &Context<'_>,
    store: &mut Store,
    thread_id: &str,
    reason: &str,
) -> Result<Started, Failure> {
    start_agent_as(cx, store, thread_id, reason, None, false)
}

/// [`start_agent`], under the account `account` if one is given, as
/// `kk new --account` and `kk restart --account` ask. Without one, kiki
/// chooses (`harness-adapter.md#choosing-an-account`). The choice is
/// saved on the thread and on the new session row.
///
/// For `new`, `reopen`, and `restart`, the agent cap is counted in the
/// same transaction that adds the `planned` session, so two commands at
/// once cannot both take the last place. `over_limit` is the owner's
/// `--over-limit`. A wake or a handoff is never refused: it carries on
/// work that already had a place, as when a failed check sends a thread
/// back (`docs/reference/book/04-authority.md#the-agent-cap`).
pub fn start_agent_as(
    cx: &Context<'_>,
    store: &mut Store,
    thread_id: &str,
    reason: &str,
    account: Option<&str>,
    over_limit: bool,
) -> Result<Started, Failure> {
    start_agent_for(cx, store, thread_id, reason, account, over_limit, None)
}

/// [`start_agent_as`] for a wake: the new run resumes the conversation
/// with the message of `resume_wake`, which the session row names
/// (`docs/reference/book/13-architecture/harness-adapter.md#the-fallback`).
pub fn start_agent_for(
    cx: &Context<'_>,
    store: &mut Store,
    thread_id: &str,
    reason: &str,
    account: Option<&str>,
    over_limit: bool,
    resume_wake: Option<&str>,
) -> Result<Started, Failure> {
    let thread = read_thread(store.reader(), thread_id)?
        .ok_or_else(|| Failure::new(2, "no_thread", format!("there is no thread {thread_id}")))?;
    if matches!(thread.lifecycle.as_str(), "closed" | "failed") {
        return Err(Failure::new(
            4,
            "thread_not_open",
            format!("thread {} is {}", thread.slug, thread.lifecycle),
        ));
    }
    // The account comes first: with none signed in, nothing else starts.
    let kind = HarnessKind::parse(&thread.harness).ok_or_else(|| {
        Failure::failed(
            "bad_harness",
            format!(
                "thread {} names an unknown harness {}",
                thread.slug, thread.harness
            ),
        )
    })?;
    let settings = config::Config::load()?.settings(Some(&thread.repo_root));
    let account = accounts::choose(
        cx,
        store.reader(),
        &settings,
        kind,
        // A new thread has never run, so it has no account of its own yet.
        (reason != "new").then_some(thread.account.as_str()),
        account,
    )?;
    // Codex runs no hook that the account has not trusted, and without
    // hooks kiki cannot see the agent (D-0035).
    super::trust::require(cx.outside, store.reader(), kind, &account)?;
    let mut server = rex_server::ensure(cx, store)?;

    // 1. Plan the attempt.
    let now = cx.now();
    let session_id = new_id();
    let attempt = store.write(|tx| {
        let live: Option<String> = tx
            .query_row(
                "SELECT state FROM sessions
                 WHERE thread_id = ?1 AND state IN ('planned','claimed','running')",
                [thread_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(db("look for a live agent"))?;
        if let Some(state) = live {
            return Err(Failure::new(
                4,
                "agent_live",
                format!("thread {} already has an agent ({state})", thread.slug),
            ));
        }
        if matches!(reason, "new" | "reopen" | "restart") && !over_limit {
            let live = if counts_toward_cap(&thread.lifecycle) {
                crate::thread::view::live_agents(tx, &thread.repo_id)?
            } else {
                0
            };
            refuse_at_cap(live, settings.limits.live_agents, &thread.repo_root)?;
        }
        let attempt: i64 = tx
            .query_row(
                "SELECT COALESCE(MAX(attempt), 0) + 1 FROM sessions WHERE thread_id = ?1",
                [thread_id],
                |row| row.get(0),
            )
            .map_err(db("number the attempt"))?;
        tx.execute(
            "INSERT INTO sessions (session_id, thread_id, attempt, account, reason, state,
               rex_instance, deadline, created_at, resume_wake)
             VALUES (?1, ?2, ?3, ?4, ?5, 'planned', ?6, ?7, ?8, ?9)",
            params![
                session_id,
                thread_id,
                attempt,
                account,
                reason,
                server.instance_id,
                now + LAUNCH_DEADLINE_MS,
                now,
                resume_wake
            ],
        )
        .map_err(db("plan the attempt"))?;
        tx.execute(
            "UPDATE threads SET account = ?1 WHERE thread_id = ?2",
            params![account, thread_id],
        )
        .map_err(db("record the thread's account"))?;
        Ok(attempt)
    })?;

    // 2. Ask Rex for the terminal, once.
    let kk = std::env::current_exe().map_err(|error| {
        Failure::failed("no_kk", format!("kk cannot find its own program: {error}"))
    })?;
    let window = json!({
        "window_label": "agent",
        "layout": {"block": {
            "flavor": SHELL_FLAVOR,
            "label": "agent",
            "options": {
                "command": [kk, "launch", thread_id, attempt.to_string()],
                "cwd": thread.workspace,
                // With a login shell, Rex reported the system's `login`
                // program, running as root, and not the real one (measured).
                "shell": "none",
                "login": false,
            },
        }},
    });
    // In a restart the thread's session may still exist. Then the new
    // terminal joins it.
    let existing = thread.rex_session.clone().filter(|id| {
        server
            .connection
            .call("session.list", json!({}))
            .ok()
            .and_then(|list| list["sessions"].as_array().cloned())
            .is_some_and(|list| list.iter().any(|session| session["session_id"] == *id))
    });
    let label = format!(
        "{}/{}",
        thread
            .repo_root
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
        thread.slug
    );
    let reply = match cx.outside.rex.connect(&server.socket, REPLY_WAIT) {
        Ok(mut connection) => match &existing {
            Some(rex_session) => {
                let mut payload = window.clone();
                payload["session_id"] = json!(rex_session);
                connection
                    .call("session.new_window", payload)
                    .map(|reply| (rex_session.clone(), reply))
            }
            None => connection
                .call(
                    "session.create",
                    json!({"label": label, "initial_windows": [window]}),
                )
                .map(|reply| {
                    let id = reply["session_id"].as_str().unwrap_or_default().to_string();
                    (id, reply)
                }),
        },
        Err(error) => Err(error),
    };

    let mut started = Started {
        session_id: session_id.clone(),
        attempt,
        state: "planned".to_string(),
        rex_session: existing,
        rex_block: None,
        reply_lost: false,
        warnings: std::mem::take(&mut server.warnings),
    };
    match reply {
        Ok((rex_session, _)) => {
            store.write(|tx| {
                tx.execute(
                    "UPDATE threads SET rex_session = ?1 WHERE thread_id = ?2",
                    params![rex_session, thread_id],
                )
                .map_err(db("record the thread's Rex session"))
            })?;
            started.rex_session = Some(rex_session);
        }
        // The call failed whole and left no session (measured), so no
        // launcher can come. End the attempt now.
        Err(RexError::Refused {
            method, message, ..
        }) => {
            fail_attempt(store, &thread, &session_id, cx.now(), &message)?;
            return Err(Failure::outside(
                "rex_refused",
                format!("Rex refused {method}: {message}"),
            ));
        }
        Err(RexError::NoServer(error)) => {
            fail_attempt(store, &thread, &session_id, cx.now(), &error.to_string())?;
            return Err(Failure::outside(
                "rex_not_answering",
                format!("kiki's Rex server stopped answering: {error}"),
            ));
        }
        // The request may have run. Never send it again: wait for a claim.
        Err(_) => started.reply_lost = true,
    }

    // 3. Wait for the claim.
    wait_for_claim(cx, store, &thread, &mut started)?;
    Ok(started)
}

/// Waits until the attempt is claimed, or its deadline passes.
fn wait_for_claim(
    cx: &Context<'_>,
    store: &mut Store,
    thread: &ThreadRow,
    started: &mut Started,
) -> Result<(), Failure> {
    loop {
        let (state, block, deadline): (String, Option<String>, i64) = store
            .reader()
            .query_row(
                "SELECT state, rex_block, deadline FROM sessions WHERE session_id = ?1",
                [&started.session_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .map_err(db("read the attempt"))?;
        match state.as_str() {
            "claimed" | "running" => {
                started.state = state;
                started.rex_block = block;
                break;
            }
            "planned" => {
                let now = cx.now();
                if now >= deadline {
                    store.write(|tx| {
                        agents::expire_attempt(
                            tx,
                            &started.session_id,
                            &thread.thread_id,
                            &thread.repo_id,
                            now,
                        )
                    })?;
                    continue;
                }
                std::thread::sleep(POLL);
            }
            _ => {
                let why: Option<String> = store
                    .reader()
                    .query_row(
                        "SELECT json_extract(detail, '$.why') FROM events
                         WHERE kind = 'launch_failed'
                           AND json_extract(detail, '$.session_id') = ?1
                         ORDER BY seq DESC LIMIT 1",
                        [&started.session_id],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(db("read why the attempt failed"))?
                    .flatten();
                return Err(Failure::failed(
                    "launch_failed",
                    format!(
                        "attempt {} of thread {} failed before its harness started: {}",
                        started.attempt,
                        thread.slug,
                        why.unwrap_or_else(|| format!("it is {state}"))
                    ),
                ));
            }
        }
    }

    // After a lost reply, the claim names the terminal. Find its session
    // on this server.
    if started.rex_session.is_none()
        && let Some(block) = started.rex_block.clone()
        && let Some(rex_session) = session_of_block(cx, &block)
    {
        store.write(|tx| {
            tx.execute(
                "UPDATE threads SET rex_session = ?1 WHERE thread_id = ?2",
                params![rex_session, thread.thread_id],
            )
            .map_err(db("record the thread's Rex session"))
        })?;
        started.rex_session = Some(rex_session);
    }
    Ok(())
}

/// The Rex session that holds `block`, found with `session.list_blocks`,
/// which also lists a block outside any window (measured).
fn session_of_block(cx: &Context<'_>, block: &str) -> Option<String> {
    let socket = rex_server::spec(&cx.state_dir).socket;
    let mut connection = cx.outside.rex.connect(&socket, CALL_WAIT).ok()?;
    let sessions = connection.call("session.list", json!({})).ok()?;
    sessions["sessions"].as_array()?.iter().find_map(|session| {
        let id = session["session_id"].as_str()?;
        let blocks = connection
            .call("session.list_blocks", json!({"session_id": id}))
            .ok()?;
        blocks["blocks"]
            .as_array()?
            .iter()
            .any(|found| found["block_id"] == block)
            .then(|| id.to_string())
    })
}

/// Ends an attempt that no launcher can claim.
fn fail_attempt(
    store: &mut Store,
    thread: &ThreadRow,
    session_id: &str,
    now: i64,
    why: &str,
) -> Result<(), Failure> {
    store.write(|tx| {
        let changed = tx
            .execute(
                "UPDATE sessions SET state = 'failed', end_reason = 'failed', ended_at = ?1
                 WHERE session_id = ?2 AND state = 'planned'",
                params![now, session_id],
            )
            .map_err(db("end the attempt"))?;
        if changed > 0 {
            launch_failed_event(tx, &thread.repo_id, &thread.thread_id, session_id, why, now)?;
        }
        Ok(())
    })
}

fn launch_failed_event(
    tx: &Transaction<'_>,
    repo_id: &str,
    thread_id: &str,
    session_id: &str,
    why: &str,
    now: i64,
) -> Result<(), Failure> {
    record_event(
        tx,
        &Event {
            at: now,
            repo_id: Some(repo_id),
            thread_id: Some(thread_id),
            actor: "kiki",
            kind: "launch_failed",
            level: "silent",
            detail: json!({"session_id": session_id, "why": why}),
        },
    )?;
    Ok(())
}

/// `kk launch <thread> <attempt>`: runs in the agent terminal, claims the
/// attempt, and replaces itself with the harness. It returns only when it
/// refuses or fails, with the reason to print.
///
/// It does not catch up first. It must claim before its deadline, and
/// catch-up could wait for locks that an update holds.
pub fn launcher(outside: &Outside, thread_id: &str, attempt: i64) -> Failure {
    match claim(outside, thread_id, attempt) {
        Ok(claimed) => become_harness(outside, claimed),
        Err(failure) => failure,
    }
}

/// What a claim found, for starting the harness.
struct Claimed {
    state_dir: PathBuf,
    session_id: String,
    thread_id: String,
    repo_id: String,
    kind: HarnessKind,
    spec: LaunchSpec,
    /// The conversation to resume, or `None` for a new one.
    resume: Option<String>,
    /// The first prompt, or the message that resumes.
    prompt: Option<String>,
}

fn claim(outside: &Outside, thread_id: &str, attempt: i64) -> Result<Claimed, Failure> {
    let state_dir = config::state_dir()?;
    let mut store = Store::open(&state_dir, outside.stops.as_ref())?;
    let cx = Context::new(outside, state_dir.clone());

    let thread = read_thread(store.reader(), thread_id)?
        .ok_or_else(|| Failure::new(2, "no_thread", format!("there is no thread {thread_id}")))?;
    type Attempt = (String, String, String, String, i64, Option<String>);
    let row: Option<Attempt> = store
        .reader()
        .query_row(
            "SELECT session_id, state, reason, account, deadline, resume_wake FROM sessions
             WHERE thread_id = ?1 AND attempt = ?2",
            params![thread_id, attempt],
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
        .map_err(db("read the attempt"))?;
    let Some((session_id, state, reason, account, deadline, resume_wake)) = row else {
        return Err(Failure::new(
            2,
            "no_attempt",
            format!("thread {} has no attempt {attempt}", thread.slug),
        ));
    };

    // Rex gives every terminal `REX_BLOCK` (measured). Without it this is
    // not a terminal that kiki asked for.
    let block = std::env::var("REX_BLOCK")
        .ok()
        .filter(|block| !block.is_empty())
        .ok_or_else(|| {
            Failure::new(
                4,
                "not_in_rex",
                "kk launch runs only in a terminal that kiki asked Rex for; it claimed nothing",
            )
        })?;

    // Rex accepts a folder that does not exist and starts in the home
    // folder instead (measured). A harness there would work on the wrong
    // files.
    let here = std::env::current_dir()
        .ok()
        .and_then(|dir| dir.canonicalize().ok());
    let wanted = thread.workspace.canonicalize().ok();
    if here.is_none() || here != wanted {
        return Err(Failure::new(
            4,
            "wrong_folder",
            format!(
                "kk launch started in {}, not in the thread's folder {}; it claimed nothing",
                here.map_or_else(
                    || "an unknown folder".to_string(),
                    |dir| dir.display().to_string()
                ),
                thread.workspace.display()
            ),
        ));
    }
    if state != "planned" {
        return Err(taken(&thread.slug, attempt, &state));
    }

    let kind = HarnessKind::parse(&thread.harness).ok_or_else(|| {
        Failure::failed(
            "bad_harness",
            format!(
                "thread {} names an unknown harness {}",
                thread.slug, thread.harness
            ),
        )
    })?;
    let permissions = Permissions::parse(&thread.permissions).ok_or_else(|| {
        Failure::failed(
            "bad_permissions",
            format!("thread {} has an unknown permission setting", thread.slug),
        )
    })?;
    // The settings apply at each launch, and are read before the claim so
    // that a mistake in them claims nothing (`11-configuration.md#harnesses`).
    let settings = config::Config::load()?.settings(Some(&thread.repo_root));
    // The trust may be gone since `kk new` checked. Then end the attempt
    // now, so the command that waits for the claim hears why at once.
    if let Err(failure) = super::trust::require(outside, store.reader(), kind, &account) {
        fail_attempt(&mut store, &thread, &session_id, cx.now(), &failure.message)?;
        return Err(failure);
    }
    let accounts_listed = accounts::listed(&settings, kind).len();
    let extra_args = match kind {
        HarnessKind::ClaudeCode => settings.claude_code.args.clone(),
        HarnessKind::Codex => settings.codex.args.clone(),
    };
    // Every reason but `new` continues the thread's conversation. Kiki
    // never starts a new conversation in place of one it cannot resume.
    let resume = if reason == "new" {
        None
    } else {
        let found: Option<String> = store
            .reader()
            .query_row(
                "SELECT harness_session_id FROM sessions
                 WHERE thread_id = ?1 AND attempt < ?2 AND harness_session_id IS NOT NULL
                 ORDER BY attempt DESC LIMIT 1",
                params![thread_id, attempt],
                |row| row.get(0),
            )
            .optional()
            .map_err(db("find the conversation"))?;
        Some(found.ok_or_else(|| {
            Failure::new(
                4,
                "nothing_to_resume",
                format!(
                    "thread {} has no saved conversation to resume; it claimed nothing",
                    thread.slug
                ),
            )
        })?)
    };

    // Take the thread lock, so an update that moves files ends first. Try
    // until the deadline, by kiki's clock.
    let lock = loop {
        match cx
            .locks
            .take(&cx.locks.thread_path(thread_id), Duration::from_millis(20))
        {
            Ok(lock) => break lock,
            Err(Taken::Busy) if cx.now() < deadline => {}
            Err(Taken::Busy) => {
                return Err(Failure::new(
                    6,
                    "lock_busy",
                    format!(
                        "the lock of thread {} stayed busy until the attempt's deadline; it claimed nothing",
                        thread.slug
                    ),
                ));
            }
            Err(Taken::Failed(failure)) => return Err(failure),
        }
    };

    let me = outside.processes.this_process().ok_or_else(|| {
        Failure::failed(
            "no_start_time",
            "kk launch cannot read its own start time, so it cannot claim",
        )
    })?;
    cx.stop("launch.claim:before");
    let now = cx.now();
    let prompt = store.write(|tx| {
        let instance: Option<String> = tx
            .query_row(
                "SELECT instance_id FROM rex_server WHERE state = 'running'",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(db("read the Rex server"))?;
        // The claim: only a change from `planned` counts, and only before
        // the deadline. A deadline that catch-up saw first wins instead.
        let changed = tx
            .execute(
                "UPDATE sessions SET state = 'claimed', pid = ?1, start_time = ?2,
                   rex_block = ?3, rex_instance = COALESCE(?4, rex_instance), claimed_at = ?6
                 WHERE session_id = ?5 AND state = 'planned' AND deadline > ?6",
                params![me.pid, me.start_time, block, instance, session_id, now],
            )
            .map_err(db("claim the attempt"))?;
        if changed == 0 {
            let state: String = tx
                .query_row(
                    "SELECT state FROM sessions WHERE session_id = ?1",
                    [&session_id],
                    |row| row.get(0),
                )
                .map_err(db("read the attempt"))?;
            return Err(taken(&thread.slug, attempt, &state));
        }
        // A resumed conversation carries the thread's wake, if one waits,
        // so its messages arrive once (`crate::note::wake::for_resume`).
        let woken = match reason.as_str() {
            "new" => None,
            _ => crate::note::wake::for_resume(
                tx,
                thread_id,
                &session_id,
                resume_wake.as_deref(),
                now,
            )?,
        };
        let prompt = match woken {
            Some(text) => Some(text),
            None => give_prompt(tx, thread_id, &session_id, now)?,
        };
        record_event(
            tx,
            &Event {
                at: now,
                repo_id: Some(&thread.repo_id),
                thread_id: Some(thread_id),
                actor: "kiki",
                kind: "agent_launched",
                level: "silent",
                detail: json!({
                    "session_id": session_id,
                    "attempt": attempt,
                    "pid": me.pid,
                    "rex_block": block,
                }),
            },
        )?;
        Ok(prompt)
    })?;
    cx.stop("launch.claim:after");
    // The harness must not inherit the lock or the database.
    drop(lock);
    drop(store);

    let prompt = match (&resume, prompt) {
        (Some(_), None) => Some(RESUME_TEXT.to_string()),
        (_, prompt) => prompt,
    };
    let kk = std::env::current_exe().map_err(|error| {
        Failure::failed("no_kk", format!("kk cannot find its own program: {error}"))
    })?;
    Ok(Claimed {
        state_dir: state_dir.clone(),
        session_id,
        thread_id: thread_id.to_string(),
        repo_id: thread.repo_id,
        kind,
        spec: LaunchSpec {
            kk,
            thread_id: thread_id.to_string(),
            workspace: thread.workspace,
            state_dir,
            permissions,
            account,
            accounts_listed,
            extra_args,
        },
        resume,
        prompt,
    })
}

/// Gives the thread's oldest waiting `prompt` note to this session, in the
/// claim's transaction, so a prompt reaches exactly one harness. A note in
/// an open wake is left out: that wake delivers it.
fn give_prompt(
    tx: &Transaction<'_>,
    thread_id: &str,
    session_id: &str,
    now: i64,
) -> Result<Option<String>, Failure> {
    let note: Option<(String, String)> = tx
        .query_row(
            "SELECT note_id, text FROM notes
             WHERE thread_id = ?1 AND kind = 'prompt'
               AND given_at IS NULL AND gave_up_at IS NULL
               AND NOT EXISTS (SELECT 1 FROM wakes w WHERE w.wake_id = notes.wake_id
                 AND w.state IN ('waiting','sent'))
             ORDER BY created_at, note_id LIMIT 1",
            [thread_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(db("read the waiting prompt"))?;
    let Some((note_id, text)) = note else {
        return Ok(None);
    };
    tx.execute(
        "UPDATE notes SET given_session = ?1, given_at = ?2, attempts = attempts + 1
         WHERE note_id = ?3",
        params![session_id, now, note_id],
    )
    .map_err(db("give the prompt"))?;
    Ok(Some(text))
}

/// Writes the harness's settings and becomes it. Returns only on failure.
fn become_harness(outside: &Outside, claimed: Claimed) -> Failure {
    let harness = outside.harness(claimed.kind);
    // The account folder normally exists from `kk account login`. Making
    // any missing link here costs little and never touches a login.
    let home = config::home().unwrap_or_else(|_| PathBuf::from("/"));
    let result = harness
        .prepare_account(&claimed.spec.state_dir, &home, &claimed.spec.account)
        .and_then(|_| harness.settings(&claimed.spec))
        .map(|()| {
            let call = match &claimed.resume {
                Some(conversation) => harness.resume(
                    &claimed.spec,
                    conversation,
                    claimed.prompt.as_deref().unwrap_or(RESUME_TEXT),
                ),
                None => harness.launch(&claimed.spec, claimed.prompt.as_deref()),
            };
            // Replacing keeps the process id and start time, so the claim
            // stays true for the harness.
            outside.processes.exec(&call)
        });
    let error = match result {
        Ok(error) | Err(error) => error,
    };
    // The harness never started. End the attempt now rather than leave a
    // claim for a process that is about to exit.
    let message = error.to_string();
    let _ = end_claimed(outside, &claimed, &message);
    error.into_failure("harness_missing")
}

fn end_claimed(outside: &Outside, claimed: &Claimed, why: &str) -> Result<(), Failure> {
    let mut store = Store::open(&claimed.state_dir, outside.stops.as_ref())?;
    let now = outside.clock.now_ms();
    store.write(|tx| {
        let changed = tx
            .execute(
                "UPDATE sessions SET state = 'failed', end_reason = 'failed', ended_at = ?1
                 WHERE session_id = ?2 AND state = 'claimed'",
                params![now, claimed.session_id],
            )
            .map_err(db("end the attempt"))?;
        if changed > 0 {
            launch_failed_event(
                tx,
                &claimed.repo_id,
                &claimed.thread_id,
                &claimed.session_id,
                why,
                now,
            )?;
        }
        Ok(())
    })
}

/// The refusal for an attempt that is no longer `planned`.
fn taken(slug: &str, attempt: i64, state: &str) -> Failure {
    let why = match state {
        "planned" | "failed" => "its deadline passed",
        "claimed" | "running" => "another launcher claimed it first",
        _ => "it has ended",
    };
    Failure::new(
        4,
        "attempt_taken",
        format!(
            "attempt {attempt} of thread {slug} is {state}, because {why}; this launcher exits"
        ),
    )
}

/// Whether a thread's running harness counts toward the agent cap: not
/// while its work waits for review, `proposed` or `arrived`.
pub(crate) fn counts_toward_cap(lifecycle: &str) -> bool {
    !matches!(lifecycle, "proposed" | "arrived")
}

/// Refuses with code 4 when `live` agents already fill the cap of the repo
/// at `root`, so one more would go over it.
pub(crate) fn refuse_at_cap(live: i64, limit: u32, root: &std::path::Path) -> Result<(), Failure> {
    let limit = i64::from(limit);
    if live < limit {
        return Ok(());
    }
    Err(Failure::new(
        4,
        "agent_cap",
        format!(
            "{live} of {limit} {CAP_WORDS} {}",
            super::create::folder_name(root)
        ),
    )
    .with_next("kk ls")
    .with_next("kk close <thread>"))
}

/// The words of every cap refusal. An operation keeps only the text of the
/// error that undid it, so a command finds a cap refusal there by them.
const CAP_WORDS: &str = "agents are live in";

/// Turns the failure of an undone launch into the cap's code 4 when the
/// cap is what undid it: another command took the last place between the
/// command's first count and the planned session.
pub(crate) fn as_cap_refusal(mut failure: Failure, error: Option<&str>) -> Failure {
    if error.is_some_and(|error| error.contains(CAP_WORDS)) {
        failure.code = 4;
        failure.reason = "agent_cap";
        failure = failure.with_next("kk ls");
    }
    failure
}

fn read_thread(conn: &rusqlite::Connection, thread_id: &str) -> Result<Option<ThreadRow>, Failure> {
    conn.query_row(
        "SELECT t.repo_id, r.root_path, t.slug, t.lifecycle, t.harness, t.permissions,
                t.account, t.workspace_path, t.rex_session
         FROM threads t JOIN repos r ON r.repo_id = t.repo_id
         WHERE t.thread_id = ?1",
        [thread_id],
        |row| {
            Ok(ThreadRow {
                thread_id: thread_id.to_string(),
                repo_id: row.get(0)?,
                repo_root: PathBuf::from(row.get::<_, String>(1)?),
                slug: row.get(2)?,
                lifecycle: row.get(3)?,
                harness: row.get(4)?,
                permissions: row.get(5)?,
                account: row.get(6)?,
                workspace: PathBuf::from(row.get::<_, String>(7)?),
                rex_session: row.get(8)?,
            })
        },
    )
    .optional()
    .map_err(db("read the thread"))
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
