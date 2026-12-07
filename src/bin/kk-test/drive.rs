//! `kk-test drive`: runs library steps that no `kk` command reaches yet,
//! so tests can drive them end to end through the real program.
//!
//! `kk new` and `kk switch` now call the dedicated Rex server and the
//! launcher. `kk restart`, which starts an agent again on an existing
//! thread, does not exist yet (Stage 1 of
//! `docs/reference/book/15-build-sequencing.md`). Until it does, tests
//! that start an agent on a thread made by the kit use:
//!
//! | Command                                 | What it runs                         |
//! | --------------------------------------- | ------------------------------------ |
//! | `kk-test drive server`                  | `thread::rex_server::ensure`         |
//! | `kk-test drive start <thread> [reason]` | `thread::launch::start_agent`        |
//! | `kk-test drive start <thread> <reason> <account>` | `thread::launch::start_agent_as` |
//!
//! Each prints one JSON object, or a failure with `kk`'s exit codes.
//! Move a test to the real command once it exists, and remove its line.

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
        _ => {
            eprintln!("kk-test drive: use `server` or `start <thread> [reason [account]]`");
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

fn start(
    outside: &Outside,
    thread: &str,
    reason: &str,
    account: Option<&str>,
) -> Result<Value, Failure> {
    let state_dir = config::state_dir()?;
    let mut store = Store::open(&state_dir, outside.stops.as_ref())?;
    let cx = Context::new(outside, state_dir);
    let started = launch::start_agent_as(&cx, &mut store, thread, reason, account)?;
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
