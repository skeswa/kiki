//! The first two steps of an update: save every edit, then let jj record
//! the newest save in a copy of the folder.
//! See `docs/reference/book/05-cascade.md#saving-before-moving`.
//!
//! The recovery folder holds:
//!
//! | Path           | What                                                              |
//! | -------------- | ----------------------------------------------------------------- |
//! | `files/`       | The thread's folder as it was at the save. Never changed again    |
//! | `move/`        | A second copy, where jj moves the files                           |
//! | `saved.json`   | What the save found: fresh or stale, unsaved files, and how kept  |
//! | `prepared.json`| The commit that holds the newest save, and any second copy of `@` |
//! | `swap.json`    | What jj wrote in `move/`, read before anything was swapped        |
//! | `proof.json`   | The proof's answer for each file                                  |
//! | `earlier-<n>/` | The `files/` of an earlier try, kept                              |
//!
//! With an [APFS] clone, `files/` is a whole copy of the folder, ignored
//! files included, and costs almost no disk space until files change. When
//! the disk cannot clone, kiki copies only what jj does not save in a fresh
//! folder, and every file in a stale one.
//!
//! [APFS]: https://en.wikipedia.org/wiki/Apple_File_System

use std::collections::BTreeSet;
use std::os::fd::RawFd;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use serde_json::{Value, json};

use super::{
    CHANGED, Entry, Plan, commit_of, commits, diff_paths, read_json, tree, write, write_json,
};
use crate::failure::Failure;
use crate::operations::{Context, OperationRow, Step};
use crate::outside::OutsideError;
use crate::outside::jj;

/// Takes jj's snapshot in the thread's folder and copies the folder to
/// `files/`. If this fails, nothing moves: the update waits again.
pub struct Save;

impl Step for Save {
    fn run(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
        locks: &[RawFd],
    ) -> Result<Value, Failure> {
        let plan = Plan::of(op)?;
        let root = &op.root_path;
        private_folder(&cx.state_dir.join("recovery"))?;
        private_folder(&plan.recovery)?;
        // "It saves again, because edits may be newer, and keeps the first
        // save" (`05-cascade.md#when-something-crashes`).
        if plan.files().exists() {
            let mut n = 1;
            while plan.recovery.join(format!("earlier-{n}")).exists() {
                n += 1;
            }
            std::fs::rename(plan.files(), plan.recovery.join(format!("earlier-{n}")))
                .map_err(|error| save_failed(&plan.files(), error))?;
        }
        remove_folder(&plan.moving())?;

        // A fresh folder: jj saves it. A stale one: jj refuses, and the
        // files came from the working revision at the operation jj names.
        let (fresh, files_commit, unsaved) =
            match cx.outside.jj.run(&plan.workspace, &["status"], locks) {
                Ok(out) => {
                    let unsaved =
                        jj::unsaved_files(&plan.workspace, &out.stdout_text(), &out.stderr_text())
                            .map_err(|problem| Failure::outside("jj_unreadable", problem))?;
                    let (commit, _) = commit_of(cx, root, &plan.at())?.ok_or_else(no_workspace)?;
                    (true, commit, unsaved.paths)
                }
                Err(OutsideError::Failed { stderr, .. }) if stale_since(&stderr).is_some() => {
                    let since = stale_since(&stderr).unwrap_or_default();
                    (false, files_commit_at(cx, root, &since, &plan)?, Vec::new())
                }
                Err(error) => return Err(error.into_failure("jj_failed")),
            };
        let (ws_at, _) = commit_of(cx, root, &plan.at())?.ok_or_else(no_workspace)?;

        // The clone's time is measured on the wall clock, not kiki's clock:
        // it says how slow the disk is, so a test clock would hide it. It
        // goes in the update's event, to show whether cloning the whole
        // folder stays fast enough (D-0031).
        let started = std::time::Instant::now();
        let (mode, clone_ms) = match cx
            .outside
            .files
            .clone_folder(&plan.workspace, &plan.files())
        {
            Ok(()) => ("swap", Some(started.elapsed().as_millis() as u64)),
            Err(error) if error.kind() == std::io::ErrorKind::Unsupported => ("in_place", None),
            Err(error) => return Err(save_failed(&plan.files(), error)),
        };
        // `null` means every file is in `files/`.
        let mut copied = Value::Null;
        if mode == "in_place" {
            private_folder(&plan.files())?;
            if fresh {
                // Unsaved files, and ignored files whose names the new base
                // adds (`05-cascade.md#files-that-jj-does-not-save`).
                let saved = tree(cx, root, &files_commit)?;
                let mut paths: BTreeSet<String> = unsaved.iter().cloned().collect();
                for path in diff_paths(cx, root, &plan.from_commit, &plan.to_commit)? {
                    if !saved.contains_key(&path)
                        && Entry::at(&plan.workspace.join(&path))
                            .map_err(read_failed)?
                            .exists()
                    {
                        paths.insert(path);
                    }
                }
                for path in &paths {
                    copy_checked(&plan.workspace.join(path), &plan.files().join(path))?;
                }
                copied = json!(paths);
            } else {
                // Without jj kiki cannot tell which files are ignored, so it
                // copies every one (`05-cascade.md#saving-before-moving`).
                copy_tree(&plan.workspace, &plan.files(), true)?;
            }
        }
        let saved = json!({
            "mode": mode,
            "clone_ms": clone_ms,
            "fresh": fresh,
            "files_commit": files_commit,
            "ws_at": ws_at,
            "unsaved": unsaved,
            "copied": copied,
        });
        write_json(&plan.recovery.join("saved.json"), &saved)?;
        Ok(saved)
    }

    fn check(
        &self,
        _cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
    ) -> Result<Option<Value>, Failure> {
        Ok(read_json(&Plan::of(op)?.recovery.join("saved.json")))
    }

    /// The copy in `files/` stays: it is a save, and saves are kept. Only
    /// the scratch copy goes.
    fn undo(
        &self,
        _cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
        _locks: &[RawFd],
    ) -> Result<(), Failure> {
        remove_folder(&Plan::of(op)?.moving())
    }
}

/// Copies `files/` to `move/` and lets jj record the newest save there. In
/// a stale folder, `jj workspace update-stale` runs, and jj puts the edits
/// in a second commit for `@`. This is where kiki stops undoing.
///
/// `prepared.json` names three things. One is the commit that holds the
/// newest save. Another is the extra commits for `@`, removed once the
/// proof passes (`copies`). The last is the commit whose edits `@` must get
/// back (`restore_from`).
pub struct Prepare;

impl Step for Prepare {
    /// Reads jj again: if the working revision changed since the save, the
    /// update lets go and starts over (`05-cascade.md#locks`).
    fn before(&self, cx: &Context<'_>, op: &OperationRow) -> Result<Value, Failure> {
        let plan = Plan::of(op)?;
        let saved = saved(&plan)?;
        let now = commit_of(cx, &op.root_path, &plan.at())?.map(|(commit, _)| commit);
        if now.as_deref() != saved["ws_at"].as_str() {
            return Err(Failure::failed(
                "changed_since_save",
                format!("the working revision {CHANGED}"),
            ));
        }
        Ok(json!({ "ws_at": now }))
    }

    fn run(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
        locks: &[RawFd],
    ) -> Result<Value, Failure> {
        let plan = Plan::of(op)?;
        let root = &op.root_path;
        let saved = saved(&plan)?;
        let dir = if saved["mode"] == "swap" {
            remove_folder(&plan.moving())?;
            cx.outside
                .files
                .clone_folder(&plan.files(), &plan.moving())
                .map_err(|error| save_failed(&plan.moving(), error))?;
            point_at_repo(&plan.workspace, &plan.moving())?;
            plan.moving()
        } else {
            plan.workspace.clone()
        };
        let mut unsaved: BTreeSet<String> = list(&saved["unsaved"]);
        // `restore_from` is the copy whose edits `@` still lacks, if any.
        let (saved_commit, copies, restore_from) = if saved["fresh"] == json!(true) {
            // jj saves the copy again: if a file changed since the save,
            // this newer save wins (`05-cascade.md#proving-nothing-was-lost`).
            let out = write(cx, &dir, &["status"], locks)?;
            unsaved.extend(unsaved_in(&dir, &out)?);
            let (commit, _) = commit_of(cx, root, &plan.at())?.ok_or_else(no_workspace)?;
            (commit, Vec::new(), None)
        } else {
            let out = write(cx, &dir, &["workspace", "update-stale"], locks)?;
            unsaved.extend(unsaved_in(&dir, &out)?);
            // jj now has two commits for `@`: the clean one, and one with
            // the edits. Which one jj makes the working revision changes
            // from run to run, and jj may snapshot it once more, so kiki
            // finds the edited one by its history (jj 0.46.0).
            //
            // The ids, times, and seeds are all fixed in the tests, so the
            // difference comes from jj itself. In runs that kept the edited
            // copy, `jj op log` showed one more "snapshot working copy"
            // operation inside `update-stale`, before the two copies were
            // joined. A likely cause is jj's check of file times, which
            // differs with timing on disk; this was seen, not proven
            // (2026-12-08).
            let (now, change) = commit_of(cx, root, &plan.at())?.ok_or_else(no_workspace)?;
            let all = commits(cx, root, &format!("change_id({change})"))?;
            let copies: Vec<String> = all
                .iter()
                .filter(|commit| **commit != now)
                .cloned()
                .collect();
            let mut edited = Vec::new();
            for commit in &all {
                if let Some(snapshot) = snapshot_of(cx, root, commit)? {
                    edited.push((commit.clone(), snapshot));
                }
            }
            match edited.as_slice() {
                [(edited, snapshot)] => {
                    let restore_from = (*edited != now).then(|| edited.clone());
                    (snapshot.clone(), copies, restore_from)
                }
                _ => (
                    saved["files_commit"]
                        .as_str()
                        .unwrap_or_default()
                        .to_string(),
                    copies,
                    None,
                ),
            }
        };
        // `@` as this step left it. In place, a later step compares it with
        // the folder, to find edits made after a crash.
        let (at_after, _) = commit_of(cx, root, &plan.at())?.ok_or_else(no_workspace)?;
        let prepared = json!({
            "dir": dir.to_string_lossy(),
            "at_after": at_after,
            "saved_commit": saved_commit,
            "copies": copies,
            "restore_from": restore_from,
            "unsaved": unsaved,
        });
        write_json(&plan.recovery.join("prepared.json"), &prepared)?;
        Ok(prepared)
    }

    fn check(
        &self,
        _cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
    ) -> Result<Option<Value>, Failure> {
        Ok(read_json(&Plan::of(op)?.recovery.join("prepared.json")))
    }

    fn undo(
        &self,
        _cx: &Context<'_>,
        _op: &OperationRow,
        _before: &Value,
        _locks: &[RawFd],
    ) -> Result<(), Failure> {
        Err(Failure::failed(
            "cannot_undo",
            "once jj records the move, an update only goes forward",
        ))
    }
}

/// What the save step wrote.
pub(crate) fn saved(plan: &Plan) -> Result<Value, Failure> {
    read_json(&plan.recovery.join("saved.json")).ok_or_else(|| {
        Failure::failed(
            "save_missing",
            format!("the save in {} is missing", plan.recovery.display()),
        )
    })
}

/// What the prepare step wrote.
pub(crate) fn prepared(plan: &Plan) -> Result<Value, Failure> {
    read_json(&plan.recovery.join("prepared.json")).ok_or_else(|| {
        Failure::failed(
            "save_missing",
            format!(
                "the prepared move in {} is missing",
                plan.recovery.display()
            ),
        )
    })
}

/// A JSON list of text as a set.
pub(crate) fn list(value: &Value) -> BTreeSet<String> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// The files that one jj run said it did not save.
fn unsaved_in(dir: &Path, out: &crate::outside::ProgramOutput) -> Result<Vec<String>, Failure> {
    jj::unsaved_files(dir, &out.stdout_text(), &out.stderr_text())
        .map(|found| found.paths)
        .map_err(|problem| Failure::outside("jj_unreadable", problem))
}

/// The operation that jj names when it says a folder is stale, as in
/// "The working copy is stale (not updated since operation 2cfbb6e45aad)."
/// (jj 0.46.0).
fn stale_since(stderr: &str) -> Option<String> {
    let (_, rest) = stderr.split_once("working copy is stale (not updated since operation ")?;
    let id: String = rest.chars().take_while(char::is_ascii_hexdigit).collect();
    (!id.is_empty()).then_some(id)
}

/// The commit the stale folder's files came from: its working revision as
/// jj saw it at operation `since`.
fn files_commit_at(
    cx: &Context<'_>,
    root: &Path,
    since: &str,
    plan: &Plan,
) -> Result<String, Failure> {
    let out = cx
        .outside
        .jj
        .read_at(
            root,
            since,
            &["log", "--no-graph", "-r", &plan.at(), "-T", "commit_id"],
        )
        .map_err(|error| error.into_failure("jj_failed"))?;
    let commit = out.stdout_text().trim().to_string();
    if commit.is_empty() {
        // The book would copy every file and go on. Kiki stops instead, so
        // a change in jj's wording cannot lead to a guess.
        return Err(Failure::failed(
            "save_failed",
            "kiki cannot tell which commit the stale folder's files came from",
        ));
    }
    Ok(commit)
}

/// The commit that jj's snapshot of the stale folder made, before jj moved
/// it onto the new base, if `commit` came from one.
///
/// The edited commit's history, newest first, reads like this (jj 0.46.0).
/// The first line is there only when jj snapshots the folder once more:
///
/// ```text
/// <commit> snapshot working copy
/// <commit> reconcile divergent operations
/// <K0>     snapshot working copy          <- this one
/// <commit> commit ...                     (the clean working revision)
/// ```
fn snapshot_of(cx: &Context<'_>, root: &Path, commit: &str) -> Result<Option<String>, Failure> {
    let out = super::read(
        cx,
        root,
        &[
            "evolog",
            "--no-graph",
            "-r",
            commit,
            "-T",
            r#"commit.commit_id() ++ "\x1f" ++ operation.description() ++ "\n""#,
        ],
    )?;
    let entries: Vec<(&str, &str)> = out
        .lines()
        .filter_map(|line| line.split_once('\u{1f}'))
        .collect();
    let found = entries
        .iter()
        .position(|(_, what)| what.starts_with("reconcile divergent operations"))
        .and_then(|at| entries.get(at + 1))
        .filter(|(_, what)| what.starts_with("snapshot working copy"))
        .map(|(snapshot, _)| snapshot.to_string());
    Ok(found)
}

/// A copy of a workspace folder finds its repo through `.jj/repo`, which
/// jj writes as a path relative to the folder. In a copy elsewhere that
/// path would lead nowhere, so kiki writes the full path instead.
fn point_at_repo(workspace: &Path, copy: &Path) -> Result<(), Failure> {
    let pointer = workspace.join(".jj").join("repo");
    let repo = if pointer.is_dir() {
        pointer
    } else {
        let text = std::fs::read_to_string(&pointer).map_err(read_failed_at(&pointer))?;
        workspace.join(".jj").join(text.trim_end_matches('\n'))
    };
    let repo = std::fs::canonicalize(&repo).map_err(read_failed_at(&repo))?;
    let target = copy.join(".jj").join("repo");
    if target.is_dir() {
        // The main folder holds the repo itself. Its copy must use the
        // real one, not a copy of it.
        std::fs::remove_dir_all(&target).map_err(|error| save_failed(&target, error))?;
    }
    std::fs::write(&target, repo.as_os_str().as_encoded_bytes())
        .map_err(|error| save_failed(&target, error))
}

/// Makes a folder that only its owner may read, if it is missing.
pub(crate) fn private_folder(path: &Path) -> Result<(), Failure> {
    std::fs::create_dir_all(path)
        .and_then(|()| std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)))
        .map_err(|error| save_failed(path, error))
}

pub(crate) fn remove_folder(path: &Path) -> Result<(), Failure> {
    match std::fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        // Missing, or a file stands where a folder above it should be.
        Err(error)
            if error.kind() == std::io::ErrorKind::NotFound
                || error.raw_os_error() == Some(libc::ENOTDIR) =>
        {
            Ok(())
        }
        Err(error) => Err(save_failed(path, error)),
    }
}

/// Copies one file or link, then checks that the copy reads the same
/// (`05-cascade.md#saving-before-moving`, step 3).
pub(crate) fn copy_checked(from: &Path, to: &Path) -> Result<(), Failure> {
    let entry = Entry::at(from).map_err(read_failed)?;
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(|error| save_failed(parent, error))?;
    }
    match &entry {
        Entry::Missing => return Ok(()),
        Entry::Link { .. } => {
            let target = std::fs::read_link(from).map_err(|error| save_failed(from, error))?;
            std::os::unix::fs::symlink(target, to).map_err(|error| save_failed(to, error))?;
        }
        Entry::Folder => return copy_tree(from, to, false),
        _ => {
            // `std::fs::copy` keeps the "may be run" setting.
            std::fs::copy(from, to).map_err(|error| save_failed(to, error))?;
        }
    }
    if Entry::at(to).map_err(read_failed)? != entry {
        return Err(Failure::failed(
            "save_failed",
            format!(
                "the copy of {} does not match it; it may have changed while kiki copied it",
                from.display()
            ),
        ));
    }
    Ok(())
}

/// Copies a folder, file by file. At the top of a workspace, jj's and
/// Git's own records (`.jj`, `.git`) are left out.
pub(crate) fn copy_tree(from: &Path, to: &Path, top: bool) -> Result<(), Failure> {
    std::fs::create_dir_all(to).map_err(|error| save_failed(to, error))?;
    let entries = std::fs::read_dir(from).map_err(read_failed_at(from))?;
    for entry in entries {
        let entry = entry.map_err(read_failed_at(from))?;
        let name = entry.file_name();
        if top && (name == ".jj" || name == ".git") {
            continue;
        }
        copy_checked(&entry.path(), &to.join(&name))?;
    }
    Ok(())
}

fn no_workspace() -> Failure {
    Failure::failed("no_workspace", "jj does not list the thread's workspace")
}

pub(crate) fn save_failed(path: &Path, error: std::io::Error) -> Failure {
    Failure::failed(
        "save_failed",
        format!("could not save to {}: {error}", path.display()),
    )
}

pub(crate) fn read_failed(problem: String) -> Failure {
    Failure::failed("read_failed", problem)
}

fn read_failed_at(path: &Path) -> impl Fn(std::io::Error) -> Failure + '_ {
    move |error| {
        Failure::failed(
            "read_failed",
            format!("could not read {}: {error}", path.display()),
        )
    }
}
