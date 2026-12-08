//! `kk switch`: shows a thread's terminals in Rex.app. See
//! `docs/reference/book/09-commands.md#kk-switch` and
//! `docs/reference/book/13-architecture/terminal-runtime.md#showing-a-thread`.
//!
//! It changes nothing about the thread. Kiki asks Rex which viewers (open
//! Rex.app windows) are attached. With exactly one, it asks that viewer to
//! show the thread's session. With none or several it prints the
//! session's label and ends with code 4, because it will not guess which
//! window you meant.
//!
//! The request shapes of `client.list` and `client.perform` are a guess
//! until the Rex.app probe runs (`15-build-sequencing.md#observations`).

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{Output, Started, begin, warn};
use crate::caller;
use crate::config::Config;
use crate::failure::Failure;
use crate::outside::rex::RexConnection;
use crate::thread::{rex_server, view, which};

/// How long kiki waits for a newly opened Rex.app to attach.
const APP_WAIT_MS: i64 = 5_000;

/// How often it looks again meanwhile.
const POLL: Duration = Duration::from_millis(20);

/// `kk switch [thread]`, also called `kk attach`.
pub(crate) fn switch(
    outside: &crate::outside::Outside,
    thread: Option<&str>,
) -> Result<Output, Failure> {
    caller::require_owner("kk switch")?;
    let Started { cx, mut store, cwd } = begin(outside)?;
    let thread_id = which::one(&store, thread, &cwd, "kk switch")?;
    let row = view::row(store.reader(), &thread_id)?
        .ok_or_else(|| Failure::new(2, "no_thread", format!("there is no thread {thread_id}")))?;
    let name = row.slug.clone();
    // A closed thread's terminals ended with it. Reopening brings them
    // back (`docs/reference/book/10-interface/spec.md#showing-a-thread-in-rexapp`).
    if row.lifecycle == "closed" {
        return Err(Failure::new(
            4,
            "thread_closed",
            format!("{name} is closed, so it has no terminals"),
        )
        .with_next(format!("kk reopen {name}")));
    }
    let restart = format!("kk restart {name}");
    let Some(session_id) = row.rex_session.clone() else {
        return Err(
            Failure::new(4, "no_session", format!("{name} has no terminals")).with_next(restart),
        );
    };
    let settings = Config::load()?.settings(None);

    let server = rex_server::ensure(&cx, &mut store)?;
    warn(&server.warnings);
    let mut connection = server.connection;

    let sessions = call(&mut connection, "session.list", json!({}))?;
    let Some(label) = sessions["sessions"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|session| session["session_id"] == session_id.as_str())
        .map(|session| session["label"].as_str().unwrap_or_default().to_string())
    else {
        return Err(
            Failure::new(4, "session_gone", format!("{name}'s terminals are gone"))
                .with_next(restart),
        );
    };

    let mut viewers = list_viewers(&mut connection)?;
    if viewers.is_empty() {
        // The deadline is set before the app opens, so a test can move
        // the fake clock past it once it sees the app open.
        let deadline = cx.now() + APP_WAIT_MS;
        let until = Instant::now() + Duration::from_millis(APP_WAIT_MS as u64);
        cx.outside
            .rex
            .open_app(&settings.rex.app)
            .map_err(|error| {
                Failure::outside(
                    "rex_app_unreachable",
                    format!(
                        "kiki could not open {}: {error}",
                        settings.rex.app.display()
                    ),
                )
            })?;
        loop {
            viewers = list_viewers(&mut connection)?;
            if !viewers.is_empty() || cx.now() >= deadline || Instant::now() >= until {
                break;
            }
            std::thread::sleep(POLL);
        }
    }

    let shown = json!({
        "thread_id": thread_id,
        "thread": name,
        "session_id": session_id,
        "label": label,
    });
    match viewers.as_slice() {
        [viewer] => {
            let client_id = viewer["client_id"].as_str().unwrap_or_default().to_string();
            call(
                &mut connection,
                "client.perform",
                json!({
                    "client_id": client_id,
                    "action": "select_session",
                    "session_id": session_id,
                }),
            )
            .map_err(|failure| {
                Failure::outside(
                    "rex_app_refused",
                    format!(
                        "Rex.app did not show {label}: {}; check that its Remote Control setting is on",
                        failure.message
                    ),
                )
            })?;
            let mut json = shown;
            json["client_id"] = json!(client_id);
            Ok(Output {
                json,
                text: format!("Showing {name} in Rex.app ({label})"),
            })
        }
        [] => Err(Failure::new(
            4,
            "no_viewer",
            format!("Rex.app did not attach; open the session {label} yourself"),
        )),
        several => Err(Failure::new(
            4,
            "several_viewers",
            format!(
                "{} Rex.app windows are attached, and kiki does not guess which one you meant; open the session {label} yourself",
                several.len()
            ),
        )),
    }
}

/// The attached viewers.
fn list_viewers(connection: &mut Box<dyn RexConnection>) -> Result<Vec<Value>, Failure> {
    let reply = call(connection, "client.list", json!({}))?;
    Ok(reply["clients"].as_array().cloned().unwrap_or_default())
}

fn call(
    connection: &mut Box<dyn RexConnection>,
    method: &str,
    payload: Value,
) -> Result<Value, Failure> {
    connection
        .call(method, payload)
        .map_err(|error| Failure::outside("rex_failed", error.to_string()))
}
