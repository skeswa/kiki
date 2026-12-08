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

/// `kk prompt <threads> -m <text>`: gives each named agent the message.
///
/// A thread named by itself prints one object. Any other selector prints
/// `messages`, a list of the same objects. Every thread is tried; if any refused, the command ends
/// with the first refusal's code after listing what was saved.
pub(crate) fn prompt(outside: &Outside, threads: &[String], text: &str) -> Result<Output, Failure> {
    let Started { cx, mut store, cwd } = begin(outside)?;
    let ids = crate::thread::select::select(&cx, &store, &cwd, threads, "kk prompt")?;
    let one = crate::thread::select::names_one(&store, &cwd, threads);
    if ids.is_empty() {
        return Err(no_match("kk prompt", threads));
    }
    let mut saved = Vec::new();
    let mut refused: Vec<(String, Failure)> = Vec::new();
    for id in &ids {
        match crate::thread::prompt::prompt(&cx, &mut store, &cwd, id, text) {
            Ok(done) => saved.push(done),
            // A lone thread fails as it always did, with its own advice.
            Err(failure) if one => return Err(failure),
            Err(failure) => {
                let name = view::row(store.reader(), id)
                    .ok()
                    .flatten()
                    .map_or_else(|| id.clone(), |row| row.slug);
                refused.push((name, failure));
            }
        }
    }
    let shape = |done: &crate::thread::prompt::Prompted| {
        json!({
            "message_id": done.message_id,
            "thread_id": done.thread_id,
            "name": done.name,
            "wake_id": done.wake_id,
            "agent": done.agent,
        })
    };
    let mut lines: Vec<String> = saved
        .iter()
        .map(|done| format!("message {} saved for {}", done.message_id, done.name))
        .collect();
    if let Some((_, first)) = refused.first() {
        lines.extend(
            refused
                .iter()
                .map(|(name, failure)| format!("refused   {name}: {}", failure.message)),
        );
        return Err(Failure::new(first.code, first.reason, lines.join("\n")));
    }
    let json = match saved.as_slice() {
        [only] if one => shape(only),
        all => json!({ "messages": all.iter().map(shape).collect::<Vec<_>>() }),
    };
    Ok(Output {
        json,
        text: lines.join("\n"),
    })
}

/// The refusal for a selector that names no thread right now.
pub(crate) fn no_match(command: &str, words: &[String]) -> Failure {
    Failure::new(
        4,
        "no_match",
        format!("{command}: no thread matches {} now", words.join(" ")),
    )
    .with_next("kk ls")
}
