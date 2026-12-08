//! Works out who is calling `kk`, the owner or an agent, and what they may
//! do. The rules are in `docs/reference/book/04-authority.md`.
//!
//! A caller is an agent if either sign is there:
//!
//! 1. One of its ancestor processes (its parent, the parent's parent, and
//!    so on) is a harness that kiki recorded in a session row. Kiki
//!    matches the process number and the start time, so a reused number
//!    does not fool it.
//! 2. The environment variable `KIKI_THREAD` is set. `kk launch` sets it
//!    for the harness, and the agent's commands inherit it.
//!
//! One is enough, so an agent that clears `KIKI_THREAD` is still an agent.
//! These signs stop accidents, not an agent that sets out to escape: a
//! program that detaches itself from the harness looks like the owner
//! (`04-authority.md#limits`).
//!
//! `cli::run` works out the caller once, before the command runs
//! ([`identify`]). Code that runs without it, such as `kk-test drive`,
//! falls back to the second sign alone.

use std::collections::HashMap;
use std::sync::OnceLock;

use rusqlite::{Connection, OptionalExtension};

use crate::config::Mode;
use crate::failure::Failure;
use crate::outside::Outside;
use crate::outside::harness::Permissions;
use crate::outside::processes::Lookup;
use crate::store::Store;

/// Who runs this `kk`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Caller {
    /// A shell outside any agent.
    Owner,
    /// A program inside a thread's harness. `thread_id` is that thread.
    Agent { thread_id: String },
}

impl Caller {
    /// The thread whose agent calls, or `None` for the owner.
    pub fn agent_thread(&self) -> Option<&str> {
        match self {
            Caller::Owner => None,
            Caller::Agent { thread_id } => Some(thread_id),
        }
    }

    /// The event list's actor: `owner`, or the agent's thread id
    /// (`04-authority.md#the-record-of-what-happened`).
    pub fn actor(&self) -> String {
        match self {
            Caller::Owner => "owner".to_string(),
            Caller::Agent { thread_id } => thread_id.clone(),
        }
    }
}

/// The caller that [`identify`] found for this process.
static CALLER: OnceLock<Caller> = OnceLock::new();

/// Works out the caller from both signs and keeps it for [`current`].
/// `store` is the state database, if there is one yet; with none, kiki
/// has recorded no harness, so only `KIKI_THREAD` can mark an agent.
pub fn identify(outside: &Outside, store: Option<&Store>) -> Caller {
    let found = store
        .and_then(|store| harness_above(outside, store.reader()))
        .map(|thread_id| Caller::Agent { thread_id })
        .unwrap_or_else(from_env);
    CALLER.get_or_init(|| found).clone()
}

/// Who runs this `kk`, as [`identify`] found it, or from `KIKI_THREAD`
/// alone if nothing called [`identify`].
pub fn current() -> Caller {
    CALLER.get().cloned().unwrap_or_else(from_env)
}

/// Whether `kk` runs inside an agent.
pub fn is_agent() -> bool {
    current() != Caller::Owner
}

/// The event list's actor for this caller.
pub fn actor() -> String {
    current().actor()
}

fn from_env() -> Caller {
    match std::env::var("KIKI_THREAD") {
        Ok(thread_id) if !thread_id.is_empty() => Caller::Agent { thread_id },
        _ => Caller::Owner,
    }
}

/// The thread of the nearest recorded harness among this process's
/// ancestors, if any.
fn harness_above(outside: &Outside, conn: &Connection) -> Option<String> {
    let recorded = recorded_harnesses(conn);
    if recorded.is_empty() {
        return None;
    }
    let processes = &outside.processes;
    let Lookup::Found(me) = processes.lookup(std::process::id() as i32) else {
        return None;
    };
    let mut pid = me.parent;
    // A chain of parents is short. The limit only guards against a loop in
    // what the system reports.
    for _ in 0..64 {
        if pid <= 1 {
            return None;
        }
        let Lookup::Found(info) = processes.lookup(pid) else {
            return None;
        };
        if let Some(thread_id) = recorded.get(&(info.id.pid, info.id.start_time)) {
            return Some(thread_id.clone());
        }
        pid = info.parent;
    }
    None
}

/// Every harness process kiki recorded, by number and start time. Rows of
/// ended runs stay in, because a start time makes a stale row harmless: no
/// new process can have the same number and the same start time.
fn recorded_harnesses(conn: &Connection) -> HashMap<(i32, i64), String> {
    let Ok(mut statement) = conn.prepare(
        "SELECT pid, start_time, thread_id FROM sessions
         WHERE pid IS NOT NULL AND start_time IS NOT NULL",
    ) else {
        return HashMap::new();
    };
    let Ok(rows) = statement.query_map([], |row| {
        Ok(((row.get::<_, i32>(0)?, row.get::<_, i64>(1)?), row.get(2)?))
    }) else {
        return HashMap::new();
    };
    rows.filter_map(Result::ok).collect()
}

/// Refuses with exit code 3 unless the owner is calling. `command` names
/// the command for the message, such as `kk init`.
pub fn require_owner(command: &str) -> Result<(), Failure> {
    if is_agent() {
        return Err(Failure::new(
            3,
            "owner_only",
            format!("only the owner may run {command}, from their own shell, not an agent"),
        ));
    }
    Ok(())
}

/// Refuses an agent that passes a flag only the owner may pass, such as
/// `--over-limit`.
pub fn require_owner_flag(given: bool, flag: &str) -> Result<(), Failure> {
    if given && is_agent() {
        return Err(Failure::new(
            3,
            "owner_only",
            format!("only the owner may pass {flag}"),
        ));
    }
    Ok(())
}

/// The rule for "own thread" commands, `kk done` and `kk sync`: an agent
/// may run them only for its own thread
/// (`docs/reference/book/09-commands.md`, the "Who" words).
pub fn require_own_thread(thread_id: &str, command: &str) -> Result<(), Failure> {
    match current() {
        Caller::Agent { thread_id: own } if own != thread_id => Err(Failure::new(
            3,
            "own_thread_only",
            format!("an agent may run {command} only for its own thread"),
        )),
        _ => Ok(()),
    }
}

/// The rule for "descendants" commands, such as `kk close` and
/// `kk restart`: the owner for any thread; an autonomous agent for threads
/// in its reach, and never for its own thread.
///
/// Like everything here, it reads the agent's mode now, so `kk set --mode`
/// counts from the next command (`04-authority.md#modes`).
pub fn require_descendant(store: &Store, target: &str, command: &str) -> Result<(), Failure> {
    let Caller::Agent { thread_id: own } = current() else {
        return Ok(());
    };
    require_autonomous(store.reader(), &own, command)?;
    if own == target {
        return Err(Failure::new(
            3,
            "own_thread",
            format!(
                "an agent never runs {command} on its own thread; it stops, and its parent or the owner acts"
            ),
        ));
    }
    if !in_reach(store.reader(), &own, target)? {
        return Err(not_in_reach(store.reader(), target)?);
    }
    Ok(())
}

/// The rule for `kk new`: the owner, or an autonomous agent whose new
/// thread sits on its own thread or on one in its reach. `base` is the
/// parent thread, or `None` for trunk.
pub fn require_new_on(store: &Store, base: Option<&str>) -> Result<(), Failure> {
    let Caller::Agent { thread_id: own } = current() else {
        return Ok(());
    };
    require_autonomous(store.reader(), &own, "kk new")?;
    match base {
        None => Err(Failure::new(
            3,
            "not_in_reach",
            "an agent's new thread must sit on its own thread, or on one it may manage, not on trunk",
        )),
        Some(base) if base == own || in_reach(store.reader(), &own, base)? => Ok(()),
        Some(base) => Err(not_in_reach(store.reader(), base)?),
    }
}

/// Refuses a guarded agent, for a command that an autonomous agent may
/// run. The owner always passes.
pub fn require_not_guarded(store: &Store, command: &str) -> Result<(), Failure> {
    match current() {
        Caller::Owner => Ok(()),
        Caller::Agent { thread_id } => require_autonomous(store.reader(), &thread_id, command),
    }
}

/// Refuses a guarded agent, which may only read, wait, and finish or sync
/// its own thread (`04-authority.md#what-an-agent-may-do`). A thread kiki
/// does not know counts as guarded, the narrower choice.
fn require_autonomous(conn: &Connection, own: &str, command: &str) -> Result<(), Failure> {
    if mode_of(conn, own)? == Some(Mode::Autonomous) {
        return Ok(());
    }
    Err(Failure::new(
        3,
        "guarded",
        format!(
            "a guarded agent may not run {command}; only the owner and an autonomous agent may"
        ),
    ))
}

fn not_in_reach(conn: &Connection, target: &str) -> Result<Failure, Failure> {
    let name: Option<String> = conn
        .query_row(
            "SELECT slug FROM threads WHERE thread_id = ?1",
            [target],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("read a thread's name"))?;
    Ok(Failure::new(
        3,
        "not_in_reach",
        format!(
            "{} is not a thread that this agent, or an agent below it, created",
            name.as_deref().unwrap_or(target)
        ),
    ))
}

/// A thread's mode, or `None` if there is no such thread.
pub fn mode_of(conn: &Connection, thread_id: &str) -> Result<Option<Mode>, Failure> {
    let word: Option<String> = conn
        .query_row(
            "SELECT mode FROM threads WHERE thread_id = ?1",
            [thread_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("read a thread's mode"))?;
    Ok(word.map(|word| parse_mode(&word)))
}

/// Reads a mode word from the database. Anything unknown counts as
/// guarded, the narrower choice.
pub fn parse_mode(word: &str) -> Mode {
    if word == "autonomous" {
        Mode::Autonomous
    } else {
        Mode::Guarded
    }
}

/// Whether `agent`'s thread created `target`, or created a thread that
/// created it, and so on down: the agent's reach. A thread the owner made
/// is in no agent's reach.
pub fn in_reach(conn: &Connection, agent: &str, target: &str) -> Result<bool, Failure> {
    let mut current = target.to_string();
    // Makers form a tree, so the walk ends. The limit only guards against
    // a damaged database.
    for _ in 0..1000 {
        let created_by: Option<String> = conn
            .query_row(
                "SELECT created_by FROM threads WHERE thread_id = ?1",
                [&current],
                |row| row.get(0),
            )
            .optional()
            .map_err(db("read who made a thread"))?
            .flatten();
        match created_by {
            Some(maker) if maker == agent => return Ok(true),
            Some(maker) => current = maker,
            None => return Ok(false),
        }
    }
    Ok(false)
}

/// How wide a mode is: `guarded` lets an agent do less than `autonomous`.
pub fn mode_rank(mode: Mode) -> u8 {
    match mode {
        Mode::Guarded => 0,
        Mode::Autonomous => 1,
    }
}

/// How wide a permission setting is: `ask` checks the most, `unchecked`
/// nothing.
pub fn permissions_rank(permissions: Permissions) -> u8 {
    match permissions {
        Permissions::Ask => 0,
        Permissions::Reviewed => 1,
        Permissions::Unchecked => 2,
    }
}

/// The permission setting a child gets from its parent when nobody names
/// one. It is the parent's, except that `unchecked` is never passed on:
/// the book says it must be named for each thread and cannot be a
/// default (`04-authority.md#permission-settings`). So a child of an
/// `unchecked` parent starts `reviewed`.
pub fn inherited_permissions(parent: Permissions) -> Permissions {
    match parent {
        Permissions::Unchecked => Permissions::Reviewed,
        other => other,
    }
}

/// Refuses a mode or permission setting wider than the parent's, with
/// code 4: a child can never be wider than its parent
/// (`04-authority.md#modes`). `parent` is `(name, mode, permissions)`.
pub fn refuse_wider(
    mode: Mode,
    permissions: Permissions,
    parent: (&str, Mode, Permissions),
) -> Result<(), Failure> {
    let (name, parent_mode, parent_permissions) = parent;
    if mode_rank(mode) > mode_rank(parent_mode)
        || permissions_rank(permissions) > permissions_rank(parent_permissions)
    {
        return Err(Failure::new(
            4,
            "wider_than_parent",
            format!(
                "a child can never be wider than its parent; {name} is {} with {}",
                parent_mode.as_str(),
                parent_permissions.as_str()
            ),
        ));
    }
    Ok(())
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
