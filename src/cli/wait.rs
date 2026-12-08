//! `kk wait` and `kk prompt`: how a script, or an agent, waits for threads
//! and gives an agent a new message. The rules are in
//! `docs/reference/book/09-commands.md#kk-wait` and `#kk-prompt`.

use serde_json::{Value, json};

use super::{Output, Started, begin};
use crate::failure::Failure;
use crate::outside::Outside;
use crate::thread::view::{self, View};
use crate::thread::wait::{self, Request};

/// `kk wait`. Returns its output and exit code: 0 when every thread got
/// there, and 6 when time ran out. Both print the same shape, with
/// `reached` saying which, so a script reads the threads either way.
pub(crate) fn wait(outside: &Outside, request: &Request) -> Result<(Output, u8), Failure> {
    let Started { cx, mut store, cwd } = begin(outside)?;
    let waited = wait::wait(&cx, &mut store, &cwd, request)?;
    let width = waited
        .views
        .iter()
        .map(|view| view.name().chars().count())
        .max()
        .unwrap_or(0);
    let mut lines: Vec<String> = waited.views.iter().map(|view| line(view, width)).collect();
    let words: Vec<&str> = waited.waited_for.iter().map(|word| word.as_str()).collect();
    if waited.views.is_empty() {
        lines.push("no children to wait for".to_string());
    }
    if !waited.reached {
        let limit = request.timeout.as_deref().unwrap_or_default();
        lines.push(format!(
            "time ran out after {limit}, before every thread was {}",
            words.join(" or ")
        ));
    }
    let threads: Vec<Value> = waited
        .views
        .iter()
        .map(|view| {
            let mut shape = view.shape();
            shape["last_message"] = view
                .row
                .result
                .get("last_message")
                .cloned()
                .unwrap_or(Value::Null);
            shape
        })
        .collect();
    let output = Output {
        json: json!({
            "reached": waited.reached,
            "waited_for": words,
            "threads": threads,
        }),
        text: lines.join("\n"),
    };
    Ok((output, if waited.reached { 0 } else { 6 }))
}

/// One thread's line, such as `cart-tests  ✓ finished  1 finished revision`.
fn line(view: &View, width: usize) -> String {
    let (glyph, word) = view::state_glyph(view);
    let revisions = match view.finished_revisions {
        1 => "1 finished revision".to_string(),
        count => format!("{count} finished revisions"),
    };
    let mut detail: Vec<String> = view
        .conditions
        .iter()
        .filter(|condition| **condition != word)
        .map(|condition| condition.to_string())
        .collect();
    detail.push(revisions);
    format!(
        "{:<width$}  {glyph} {word:<9} {}",
        view.name(),
        detail.join(", ")
    )
}

/// `kk prompt <thread> -m <text>`.
pub(crate) fn prompt(outside: &Outside, thread: &str, text: &str) -> Result<Output, Failure> {
    let Started { cx, mut store, cwd } = begin(outside)?;
    let saved = crate::thread::prompt::prompt(&cx, &mut store, &cwd, thread, text)?;
    Ok(Output {
        json: json!({
            "message_id": saved.message_id,
            "thread_id": saved.thread_id,
            "name": saved.name,
            "wake_id": saved.wake_id,
            "agent": saved.agent,
        }),
        text: format!("message {} saved for {}", saved.message_id, saved.name),
    })
}
