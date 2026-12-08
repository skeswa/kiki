//! `kk done`, `kk sync`, and `kk set --base`: finishing work, and how a thread
//! follows its base. The rules are in `docs/reference/book/09-commands.md`.

use serde_json::{Value, json};

use super::threads::{one_view, short};
use super::{Output, Started, begin};
use crate::failure::Failure;
use crate::outside::Outside;
use crate::thread::{detach, done, done_request, sync};

/// `kk done -m <text>`: finishes the working revision.
pub(crate) fn done(
    outside: &Outside,
    thread: Option<&str>,
    message: &str,
) -> Result<Output, Failure> {
    let Started { cx, mut store, cwd } = match begin(outside) {
        Ok(started) => started,
        Err(failure) if done_request::cannot_write(&failure) && !message.trim().is_empty() => {
            return requested(&failure, message);
        }
        Err(failure) => return Err(failure),
    };
    let finished = done::done(&cx, &mut store, &cwd, thread, message)?;
    super::warn(&finished.warnings);
    let (_, view) = one_view(&cx, store.reader(), &finished.thread_id)?;
    let mut lines = vec![format!(
        "finished {}  {}",
        short(&finished.commit),
        finished.title
    )];
    if !finished.will_update.is_empty() {
        lines.push(format!("will update: {}", finished.will_update.join(", ")));
    }
    if !finished.left_out.is_empty() {
        lines.push(format!(
            "left out: {}; jj did not save {}, so {} still unfinished work",
            finished.left_out.join(", "),
            if finished.left_out.len() == 1 {
                "it"
            } else {
                "them"
            },
            if finished.left_out.len() == 1 {
                "it is"
            } else {
                "they are"
            },
        ));
    }
    let mut json = view.shape();
    json["finished"] = json!({ "commit": finished.commit, "title": finished.title });
    json["will_update"] = json!(finished.will_update);
    json["left_out"] = json!(finished.left_out);
    Ok(Output {
        json,
        text: lines.join("\n"),
    })
}

/// An agent's `kk done` that could not write kiki's state, as inside
/// Codex's sandbox, leaves a request for the `Stop` hook.
fn requested(failure: &Failure, message: &str) -> Result<Output, Failure> {
    let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("/"));
    let file = done_request::leave(&cwd, message)?;
    Ok(Output {
        json: json!({ "requested": true, "file": file, "why": failure.message }),
        text: format!(
            "kiki cannot write its state from here ({}), so it left the request in {}. \
             Kiki finishes the work when this turn ends.",
            failure.message,
            file.display()
        ),
    })
}

/// `kk sync`: brings the thread up to date with its base now.
pub(crate) fn sync(outside: &Outside, thread: Option<&str>) -> Result<Output, Failure> {
    let Started { cx, mut store, cwd } = begin(outside)?;
    let synced = sync::sync(&cx, &mut store, &cwd, thread)?;
    let (_, view) = one_view(&cx, store.reader(), &synced.thread_id)?;
    let base = synced.base_name.as_deref().unwrap_or("trunk");
    let mut json = view.shape();
    json["base"] = json!({ "thread": synced.base_name, "commit": synced.base });
    json["update"] = synced.update.clone().unwrap_or(Value::Null);
    json["folded"] = json!(synced.folded);
    let mut text = match &synced.update {
        // The output is the update's note, which the agent reads as it
        // would read one from a hook (`05-cascade.md#notes`).
        Some(update) => match update["note"]["text"].as_str() {
            Some(note) => note.to_string(),
            None if update["state"] == "recovery" => format!(
                "{} is in recovery: kiki could not prove that every edit was kept; see kk repair",
                view.name()
            ),
            None => format!(
                "{} moved to {base} {}; no file changed",
                view.name(),
                short(&synced.base)
            ),
        },
        None => format!(
            "{} is up to date with {base} {}; nothing to do",
            view.name(),
            short(&synced.base)
        ),
    };
    for folded in &synced.folded {
        text.push_str(&format!(
            "\nfolded    {}, {} revision(s), from {}",
            short(folded["tip"].as_str().unwrap_or_default()),
            folded["revisions"].as_u64().unwrap_or(0),
            folded["thread"].as_str().unwrap_or_default()
        ));
    }
    Ok(Output { json, text })
}

/// `kk set <thread> --base trunk`: the thread stops following its parent.
///
/// `trunk` is the only base a thread can move to in v1
/// (`docs/reference/book/16-roadmap.md` lists moving to another parent).
pub(crate) fn detach(outside: &Outside, thread: &str, base: &str) -> Result<Output, Failure> {
    if base != "trunk" {
        return Err(Failure::new(
            2,
            "bad_base",
            format!("a thread can only move to trunk, not to {base}; use --base trunk"),
        ));
    }
    let Started { cx, mut store, cwd } = begin(outside)?;
    let detached = detach::detach(&cx, &mut store, &cwd, Some(thread))?;
    let (_, view) = one_view(&cx, store.reader(), &detached.thread_id)?;
    let mut json = view.shape();
    json["detached_from"] = json!(detached.from);
    let mut text = format!(
        "{} no longer follows {}; its base is trunk {}",
        view.name(),
        detached.from,
        short(&detached.base)
    );
    if detached.taken_over > 0 {
        text.push_str(&format!(
            "\n{} from {} {} now its own",
            if detached.taken_over == 1 {
                "1 revision".to_string()
            } else {
                format!("{} revisions", detached.taken_over)
            },
            detached.from,
            if detached.taken_over == 1 {
                "is"
            } else {
                "are"
            }
        ));
    }
    Ok(Output { json, text })
}
