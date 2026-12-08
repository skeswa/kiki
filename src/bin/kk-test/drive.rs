//! `kk-test drive`: runs library steps that no `kk` command reaches yet,
//! so tests can drive them end to end through the real program.
//!
//! `kk new` and `kk switch` now call the dedicated Rex server and the
//! launcher. `kk restart` starts an agent again, but only to resume a
//! conversation, and a thread made by the kit has none. So tests that
//! start a first agent on such a thread use:
//!
//! | Command                                 | What it runs                         |
//! | --------------------------------------- | ------------------------------------ |
//! | `kk-test drive server`                  | `thread::rex_server::ensure`         |
//! | `kk-test drive start <thread> [reason]` | `thread::launch::start_agent`        |
//! | `kk-test drive start <thread> <reason> <account>` | `thread::launch::start_agent_as` |
//! | `kk-test drive update <thread> <revset>` | `update::run`: a base update now |
//! | `kk-test drive due <thread>` | `update::due::run`: the watcher's step for one thread |
//! | `kk-test drive due-all` | `update::due::run_all`: the watcher's update step |
//! | `kk-test drive wakes` | `note::wake::run_all`: the watcher's wake step |
//! | `kk-test drive cleanups` | `cleanup::automatic::run_all`: the watcher's cleanup step |
//!
//! Each prints one JSON object, or a failure with `kk`'s exit codes.
//! Move a test to the real command once it exists, and remove its line.
//!
//! `update` and `due` stay although hooks, `kk sync`, and `kk watch` now
//! start updates. `update` takes any target and skips the safe-moment
//! check, so a test of one update's steps, such as a crash test, can aim
//! it exactly. `due` runs the watcher's step once, without a watcher loop
//! to wait for. Tests of when an update starts use the real commands.
//! `due-all`, `wakes`, and `cleanups` are the watcher's steps too, one pass each, so a
//! test moves the fake clock between passes and sees each one.

use std::io::Write;
use std::process::ExitCode;

use kiki::config;
use kiki::failure::Failure;
use kiki::operations::Context;
use kiki::outside::Outside;
use kiki::store::Store;
use kiki::thread::{launch, rex_server};
use serde_json::{Value, json};

pub fn main(outside: Outside, args: &[String]) -> ExitCode {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match words.as_slice() {
        ["server"] => server(&outside),
        ["start", thread] => start(&outside, thread, "new", None),
        ["start", thread, reason] => start(&outside, thread, reason, None),
        ["start", thread, reason, account] => start(&outside, thread, reason, Some(account)),
        ["update", thread, to] => update(&outside, thread, to),
        ["due", thread] => due(&outside, thread),
        ["due-all"] => steps(&outside, kiki::update::due::run_all),
        ["wakes"] => steps(&outside, kiki::note::wake::run_all),
        ["cleanups"] => steps(&outside, kiki::cleanup::automatic::run_all),
        _ => {
            eprintln!(
                "kk-test drive: use `server`, `start <thread> [reason [account]]`, \
                 `update <thread> <revset>`, `due <thread>`, `due-all`, `wakes`, or `cleanups`"
            );
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(value) => {
            let _ = writeln!(std::io::stdout().lock(), "{value}");
            ExitCode::SUCCESS
        }
        Err(failure) => {
            let _ = writeln!(
                std::io::stderr().lock(),
                "kk: {} ({})",
                failure.message,
                failure.reason
            );
            ExitCode::from(failure.code)
        }
    }
}

fn server(outside: &Outside) -> Result<Value, Failure> {
    let state_dir = config::state_dir()?;
    let mut store = Store::open(&state_dir, outside.stops.as_ref())?;
    let cx = Context::new(outside, state_dir);
    let server = rex_server::ensure(&cx, &mut store)?;
    Ok(json!({
        "instance_id": server.instance_id,
        "pid": server.pid,
        "warnings": server.warnings,
    }))
}

/// A base update of `thread` onto `to`, as the cascade will start one at
/// a safe moment. It catches up first, like any command.
fn update(outside: &Outside, thread: &str, to: &str) -> Result<Value, Failure> {
    let state_dir = config::state_dir()?;
    let mut store = Store::open(&state_dir, outside.stops.as_ref())?;
    let cx = Context::new(outside, state_dir);
    let cwd = std::env::current_dir().unwrap_or_default();
    kiki::catchup::catch_up_only(&cx, &mut store, &kiki::catchup::Scope::Command { cwd })?;
    kiki::update::run(&cx, &mut store, thread, to)
}

/// One thread's due update, as the watcher runs it at each catch-up: only
/// if the agent is idle or no harness runs, and the folder is quiet. It
/// catches up first, like any command.
fn due(outside: &Outside, thread: &str) -> Result<Value, Failure> {
    let state_dir = config::state_dir()?;
    let mut store = Store::open(&state_dir, outside.stops.as_ref())?;
    let cx = Context::new(outside, state_dir);
    let cwd = std::env::current_dir().unwrap_or_default();
    kiki::catchup::catch_up_only(&cx, &mut store, &kiki::catchup::Scope::Command { cwd })?;
    let thread_id: String = store
        .reader()
        .query_row(
            "SELECT thread_id FROM threads WHERE thread_id = ?1 OR slug = ?1
             ORDER BY created_at DESC LIMIT 1",
            [thread],
            |row| row.get(0),
        )
        .map_err(|_| Failure::new(2, "no_thread", format!("there is no thread {thread}")))?;
    Ok(
        match kiki::update::due::run(&cx, &mut store, &thread_id, None)? {
            kiki::update::due::Due::Nothing => json!({ "state": "nothing" }),
            kiki::update::due::Due::Waits(why) => json!({ "state": "waits", "why": why }),
            kiki::update::due::Due::Ran(answer) => answer,
        },
    )
}

fn start(
    outside: &Outside,
    thread: &str,
    reason: &str,
    account: Option<&str>,
) -> Result<Value, Failure> {
    let state_dir = config::state_dir()?;
    let mut store = Store::open(&state_dir, outside.stops.as_ref())?;
    let cx = Context::new(outside, state_dir);
    let started = launch::start_agent_as(&cx, &mut store, thread, reason, account, false)?;
    Ok(json!({
        "session_id": started.session_id,
        "attempt": started.attempt,
        "state": started.state,
        "rex_session": started.rex_session,
        "rex_block": started.rex_block,
        "reply_lost": started.reply_lost,
        "warnings": started.warnings,
    }))
}

/// Runs one of the watcher's steps once, as the watcher does after its
/// catch-up, and prints its warnings.
fn steps(
    outside: &Outside,
    step: impl FnOnce(&Context<'_>, &mut Store) -> Result<Vec<String>, Failure>,
) -> Result<Value, Failure> {
    let state_dir = config::state_dir()?;
    let mut store = Store::open(&state_dir, outside.stops.as_ref())?;
    let cx = Context::new(outside, state_dir);
    let warnings = step(&cx, &mut store)?;
    Ok(json!({ "warnings": warnings }))
}
