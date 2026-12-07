//! `kk watch`: runs the watcher, or reports on it, or stops it. See
//! `docs/reference/book/09-commands.md#kk-watch`.

use std::path::PathBuf;

use serde_json::json;

use super::{Output, warn};
use crate::caller;
use crate::catchup::{Scope, catch_up_only};
use crate::config;
use crate::failure::Failure;
use crate::operations::Context;
use crate::outside::Outside;
use crate::store::Store;
use crate::watch::{self, Ran};

/// `kk watch`: runs the watcher here until something ends it. It does not
/// catch up first as a command: it catches up as the watcher.
pub(super) fn run(outside: &Outside) -> Result<Output, Failure> {
    let state_dir = config::state_dir()?;
    match watch::run(outside, state_dir)? {
        Ran::AlreadyRunning(pid) => {
            let text = match pid {
                Some(pid) => format!("a watcher is already running, process {pid}"),
                None => "a watcher is already running".to_string(),
            };
            Ok(Output {
                json: json!({"already_running": true, "pid": pid}),
                text,
            })
        }
        Ran::Ended(reason) => Ok(Output {
            json: json!({"ended": reason}),
            text: format!("the watcher ended because {reason}"),
        }),
    }
}

/// Catches up as a command does, without starting the watcher.
fn begin_quietly(outside: &Outside) -> Result<(Context<'_>, Store), Failure> {
    let state_dir = config::state_dir()?;
    let mut store = Store::open(&state_dir, outside.stops.as_ref())?;
    let cx = Context::new(outside, state_dir);
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    let report = catch_up_only(&cx, &mut store, &Scope::Command { cwd })?;
    warn(&report.warnings);
    Ok((cx, store))
}

/// `kk watch --status`.
pub(super) fn status(outside: &Outside) -> Result<Output, Failure> {
    let (cx, store) = begin_quietly(outside)?;
    let found = watch::status(&cx, store.reader())?;
    Ok(Output {
        json: status_json(&found),
        text: watch::status_text(&found, cx.now()),
    })
}

/// The watcher's part of `--json` output, for `kk watch --status` and
/// `kk status`.
pub(super) fn status_json(found: &watch::Status) -> serde_json::Value {
    use crate::outside::clock::utc_text;
    json!({
        "running": found.running,
        "pid": found.pid,
        "since": found.since.map(utc_text),
        "last_catch_up": found.last["at"].as_i64().map(utc_text),
        "last": found.last,
        "ended": found.ended,
    })
}

/// `kk watch --stop`. Only the owner may stop it.
pub(super) fn stop(outside: &Outside) -> Result<Output, Failure> {
    caller::require_owner("kk watch --stop")?;
    let (cx, store) = begin_quietly(outside)?;
    let stopped = watch::stop(&cx, store.reader())?;
    Ok(Output {
        json: json!({"stopped": stopped.is_some(), "pid": stopped}),
        text: match stopped {
            Some(pid) => format!("stopped the watcher, process {pid}"),
            None => "no watcher was running".to_string(),
        },
    })
}
