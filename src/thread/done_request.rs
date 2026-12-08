//! The sandbox fallback for `kk done`
//! (`docs/reference/book/03-threads.md#finishing-work` and
//! `docs/reference/book/13-architecture/harness-adapter.md#finishing-work-in-the-sandbox`).
//!
//! Codex's `workspace-write` sandbox lets an agent write only in its own
//! folder. Then `kk done` cannot write kiki's database or commit with jj.
//! So it leaves a request file in the workspace instead, like a note left
//! on a desk, and the `Stop` hook carries it out when the turn ends. That
//! works only if hooks run outside the sandbox, which observation 8 of
//! `15-build-sequencing.md` tests.
//!
//! The repo's own exclude file lists the request file, so jj never puts
//! it in a commit. The hook also takes the file away before it finishes
//! the work.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::done::{self, Finished};
use crate::failure::Failure;
use crate::operations::Context;
use crate::store::{Event, Store, record_event};

/// The request file, at the top of the workspace.
pub const FILE: &str = ".kk-request.json";

/// The line in the repo's exclude file. The `*` also covers the file
/// written first and then renamed into place.
const PATTERN: &str = "/.kk-request.json*";

/// Whether `failure` means kiki could not write its own state, as inside
/// a sandbox. Only an agent leaves a request; the owner sees the error.
pub fn cannot_write(failure: &Failure) -> bool {
    if std::env::var_os("KIKI_THREAD").is_none() {
        return false;
    }
    let message = failure.message.to_lowercase();
    [
        "readonly",
        "read-only",
        "permission denied",
        "operation not permitted",
    ]
    .iter()
    .any(|sign| message.contains(sign))
}

/// Leaves a request to finish the work of `KIKI_THREAD` with `message`,
/// in the workspace that holds `cwd`. Returns the file.
pub fn leave(cwd: &Path, message: &str) -> Result<PathBuf, Failure> {
    let thread_id = std::env::var("KIKI_THREAD").unwrap_or_default();
    let workspace = cwd
        .ancestors()
        .find(|dir| dir.join(".jj").is_dir())
        .ok_or_else(|| {
            Failure::new(
                2,
                "not_in_workspace",
                "kk done must run inside the thread's workspace",
            )
        })?;
    let file = workspace.join(FILE);
    let draft = workspace.join(format!("{FILE}.new"));
    let request = json!({ "command": "done", "thread_id": thread_id, "message": message });
    let written = std::fs::write(&draft, request.to_string() + "\n")
        .and_then(|()| std::fs::rename(&draft, &file));
    written.map_err(|error| {
        Failure::failed(
            "request_not_written",
            format!("could not leave a request in {}: {error}", file.display()),
        )
    })?;
    Ok(file)
}

/// At the main agent's `Stop`: carries out a request left in the
/// workspace, if there is one. The file goes first, so it can never be in
/// the commit. Returns what `kk done` did, if a request was there.
pub fn carry_out(
    cx: &Context<'_>,
    store: &mut Store,
    thread_id: &str,
    workspace: &Path,
) -> Option<Result<Finished, Failure>> {
    let file = workspace.join(FILE);
    let text = std::fs::read_to_string(&file).ok()?;
    let _ = std::fs::remove_file(&file);
    let request: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let result = if request["command"] != "done" || request["thread_id"] != thread_id {
        Err(Failure::new(
            2,
            "bad_request",
            "the request file was not a kk done request for this thread",
        ))
    } else {
        done::done(
            cx,
            store,
            workspace,
            Some(thread_id),
            request["message"].as_str().unwrap_or_default(),
        )
    };
    let now = cx.now();
    let detail = match &result {
        Ok(finished) => json!({ "commit": finished.commit, "title": finished.title }),
        Err(failure) => json!({ "reason": failure.reason, "message": failure.message }),
    };
    let _ = store.write(|tx| {
        record_event(
            tx,
            &Event {
                at: now,
                repo_id: None,
                thread_id: Some(thread_id),
                actor: "kiki",
                kind: "done_request",
                level: if result.is_ok() { "silent" } else { "loud" },
                detail,
            },
        )
    });
    Some(result)
}

/// Adds the request file to the repo's own exclude file, if it is not
/// there yet. Kiki runs this outside any sandbox: when it makes a thread,
/// and at each `Stop` that carries out a request.
pub fn exclude(root: &Path) -> Result<(), Failure> {
    let Some(file) = exclude_file(root) else {
        return Ok(());
    };
    let now = std::fs::read_to_string(&file).unwrap_or_default();
    if now.lines().any(|line| line.trim() == PATTERN) {
        return Ok(());
    }
    let mut text = now;
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(PATTERN);
    text.push('\n');
    let written = file
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&file, text));
    written.map_err(|error| {
        Failure::failed(
            "exclude_not_written",
            format!(
                "could not add the request file to {}: {error}",
                file.display()
            ),
        )
    })
}

/// The Git exclude file that jj reads for this repo: `.git/info/exclude`
/// in a colocated repo, or the one in jj's own Git folder.
fn exclude_file(root: &Path) -> Option<PathBuf> {
    let colocated = root.join(".git");
    if colocated.is_dir() {
        return Some(colocated.join("info/exclude"));
    }
    let store = root.join(".jj/repo/store");
    let target = std::fs::read_to_string(store.join("git_target")).ok()?;
    Some(store.join(target.trim()).join("info/exclude"))
}
