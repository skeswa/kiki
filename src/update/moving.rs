//! The middle steps of an update: bring back a stale folder's edits, move
//! the revisions, and swap the moved files into the thread's folder.
//! See `docs/reference/book/05-cascade.md#moving`.
//!
//! jj does all of its writing in the copy, `move/`. Then each file that jj
//! changed trades places with the thread's own, in one step for each file
//! (provisional choice for issue #4). Nothing is written over: if another
//! program wrote to a file in the meantime, its bytes are now in `move/`,
//! where the proof finds them.

use std::collections::BTreeMap;
use std::os::fd::RawFd;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::save::{prepared, save_failed, saved};
use super::{
    Entry, Plan, SWAP_HALF, commit_of, commits, diff_paths, fileset, is_ancestor, moves_down,
    read_json, tree, write, write_json,
};
use crate::failure::Failure;
use crate::operations::{Context, OperationRow, Step};
use crate::outside::Files;

/// In a stale folder, brings over each path that the second commit for `@`
/// changed, with `jj restore --from <copy>`, and stays on the clean `@`.
/// Making the copy the working revision instead was measured to write over
/// a large file (`05-cascade.md#moving`). When jj itself already made the
/// edited commit the working revision, there is nothing to bring over.
pub struct Restore;

impl Step for Restore {
    fn run(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
        locks: &[RawFd],
    ) -> Result<Value, Failure> {
        let plan = Plan::of(op)?;
        let prepared = prepared(&plan)?;
        let Some(copy) = only_copy(&prepared) else {
            return Ok(json!({ "restored": [] }));
        };
        let paths = diff_paths(cx, &op.root_path, &format!("{copy}-"), &copy)?;
        if paths.is_empty() {
            return Ok(json!({ "restored": [] }));
        }
        let dir = PathBuf::from(prepared["dir"].as_str().unwrap_or_default());
        let late = late_edits(cx, op, &plan, &prepared, &paths, locks)?;
        let paths: Vec<&String> = paths.iter().filter(|path| !late.contains(*path)).collect();
        if !paths.is_empty() {
            let sets: Vec<String> = paths.iter().map(|path| fileset(path)).collect();
            let mut args = vec!["restore", "--from", &copy, "--into", "@"];
            args.extend(sets.iter().map(String::as_str));
            write(cx, &dir, &args, locks)?;
        }
        Ok(json!({ "restored": paths, "late": late }))
    }

    /// Done if `@` holds what the copy holds at each of its paths.
    fn check(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
    ) -> Result<Option<Value>, Failure> {
        let plan = Plan::of(op)?;
        let prepared = prepared(&plan)?;
        let Some(copy) = only_copy(&prepared) else {
            return Ok(Some(json!({ "restored": [] })));
        };
        let root = &op.root_path;
        let paths = diff_paths(cx, root, &format!("{copy}-"), &copy)?;
        let Some((at, _)) = commit_of(cx, root, &plan.at())? else {
            return Ok(None);
        };
        let (theirs, ours) = (tree(cx, root, &copy)?, tree(cx, root, &at)?);
        let same = paths.iter().all(|path| theirs.get(path) == ours.get(path));
        Ok(same.then(|| json!({ "restored": paths })))
    }

    fn undo(
        &self,
        _: &Context<'_>,
        _: &OperationRow,
        _: &Value,
        _: &[RawFd],
    ) -> Result<(), Failure> {
        Err(forward_only())
    }
}

/// The paths that both the copy's edits and a later edit in the thread's
/// folder changed. Only the in-place fallback can have them: it runs jj in
/// the thread's own folder, so a crash after `prepare` leaves the clean
/// files on disk, and the agent may go on and write there.
///
/// `jj restore` would first save the newer edit and then write the older
/// one over it, so the folder would lose it, and the proof would still
/// pass (the crash table in `05-cascade.md#when-something-crashes`). So
/// kiki saves the folder as it is, and brings over only the paths nobody
/// touched since. The rest are written to `late.json`, and the proof sends
/// the update to `recovery` with both versions kept: the newer one in `@`
/// and the older one in the second copy.
fn late_edits(
    cx: &Context<'_>,
    op: &OperationRow,
    plan: &Plan,
    prepared: &Value,
    paths: &std::collections::BTreeSet<String>,
    locks: &[RawFd],
) -> Result<Vec<String>, Failure> {
    if saved(plan)?["mode"] == "swap" {
        return Ok(Vec::new());
    }
    let Some(at_after) = prepared["at_after"].as_str() else {
        return Ok(Vec::new());
    };
    write(cx, &plan.workspace, &["status"], locks)?;
    let root = &op.root_path;
    let (now, _) = commit_of(cx, root, &plan.at())?.ok_or_else(|| {
        Failure::failed("no_workspace", "jj does not list the thread's workspace")
    })?;
    let late: Vec<String> = if now == at_after {
        Vec::new()
    } else {
        diff_paths(cx, root, at_after, &now)?
            .into_iter()
            .filter(|path| paths.contains(path))
            .collect()
    };
    write_json(&plan.recovery.join("late.json"), &json!(late))?;
    Ok(late)
}

/// Moves the thread's own revisions onto the new base, if they are not on
/// it already: `jj rebase -s <first own revision> -d <new base>`.
pub struct Rebase;

impl Step for Rebase {
    fn run(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
        locks: &[RawFd],
    ) -> Result<Value, Failure> {
        let plan = Plan::of(op)?;
        let root = &op.root_path;
        let at = plan.at();
        if is_ancestor(cx, root, &plan.to_commit, &at)?
            && !moves_down(cx, root, &plan.from_commit, &plan.to_commit, &at)?
        {
            return Ok(json!({ "rebased": false }));
        }
        // The old base, or the commit it became if someone rewrote it.
        let mut base = format!("present({})", plan.from_commit);
        if !plan.base_change.is_empty() && plan.base_change.chars().all(|c| c.is_ascii_lowercase())
        {
            base.push_str(&format!(
                " | (present(change_id({})) & ::{at})",
                plan.base_change
            ));
        }
        let roots = commits(cx, root, &format!("roots(::{at} ~ ::({base}))"))?;
        let [first] = roots.as_slice() else {
            return Err(Failure::failed(
                "jj_unexpected",
                format!(
                    "the thread's own revisions start at {} places, not one",
                    roots.len()
                ),
            ));
        };
        let prepared = prepared(&plan)?;
        let dir = PathBuf::from(prepared["dir"].as_str().unwrap_or_default());
        write(
            cx,
            &dir,
            &["rebase", "-s", first, "-d", &plan.to_commit],
            locks,
        )?;
        Ok(json!({ "rebased": true, "first": first }))
    }

    fn check(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
    ) -> Result<Option<Value>, Failure> {
        let plan = Plan::of(op)?;
        let (root, at) = (&op.root_path, plan.at());
        let done = is_ancestor(cx, root, &plan.to_commit, &at)?
            && !moves_down(cx, root, &plan.from_commit, &plan.to_commit, &at)?;
        Ok(done.then(|| json!({ "rebased": true })))
    }

    fn undo(
        &self,
        _: &Context<'_>,
        _: &OperationRow,
        _: &Value,
        _: &[RawFd],
    ) -> Result<(), Failure> {
        Err(forward_only())
    }
}

/// Swaps each file that jj changed in `move/` into the thread's folder,
/// then jj's record of the files (`.jj/working_copy`).
///
/// It can be run again after a crash in the middle. Before the first swap,
/// it writes down what jj wrote at each path (`swap.json`). A path whose
/// file already matches that is done, and is skipped.
pub struct Swap;

impl Step for Swap {
    fn run(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
        _locks: &[RawFd],
    ) -> Result<Value, Failure> {
        let plan = Plan::of(op)?;
        if saved(&plan)?["mode"] != "swap" {
            return Ok(json!({ "swapped": false }));
        }
        let root = &op.root_path;
        let prepared = prepared(&plan)?;
        let saved_commit = prepared["saved_commit"].as_str().unwrap_or_default();
        let (now_at, _) = commit_of(cx, root, &plan.at())?.ok_or_else(|| {
            Failure::failed("no_workspace", "jj does not list the thread's workspace")
        })?;
        let changed = diff_paths(cx, root, saved_commit, &now_at)?;
        let (live, moving) = (plan.workspace.clone(), plan.moving());

        let record_path = plan.recovery.join("swap.json");
        let written: Value = match read_json(&record_path) {
            Some(value) => value,
            None => {
                let mut files = BTreeMap::new();
                for path in &changed {
                    files.insert(path.clone(), entry(&moving.join(path))?);
                }
                let value = json!({ "files": files, "record": record(&moving)? });
                write_json(&record_path, &value)?;
                value
            }
        };

        let mut first = true;
        // Folders in the thread's folder that the copy has as something
        // else. Trading one away would carry off every file inside it that
        // jj does not track, such as an ignored `.env`, and an update must
        // never move those (`02-invariants.md#the-one-limit`). jj 0.46.0
        // leaves such a folder alone in the copy too, so this is a second
        // guard. A folder kept here sends the update to recovery.
        let mut kept: Vec<String> = Vec::new();
        for path in &changed {
            if kept
                .iter()
                .any(|folder| path.starts_with(&format!("{folder}/")))
            {
                continue;
            }
            let wanted: Entry =
                serde_json::from_value(written["files"][path].clone()).unwrap_or(Entry::Missing);
            let here = entry(&live.join(path))?;
            if here == wanted {
                continue;
            }
            if here == Entry::Folder {
                kept.push(path.clone());
                continue;
            }
            exchange(cx.outside.files.as_ref(), &live, &moving, path)?;
            if first {
                cx.stop(SWAP_HALF);
                first = false;
            }
        }
        if record(&live)? != written["record"] {
            let (ours, theirs) = (working_copy(&live), working_copy(&moving));
            cx.outside
                .files
                .exchange(&ours, &theirs)
                .map_err(|error| save_failed(&ours, error))?;
        }
        write_json(&plan.recovery.join("kept.json"), &json!(kept))?;
        Ok(json!({ "swapped": true, "changed": changed, "kept": kept }))
    }

    /// Always runs again: it skips what is already done.
    fn check(
        &self,
        _: &Context<'_>,
        _: &OperationRow,
        _: &Value,
    ) -> Result<Option<Value>, Failure> {
        Ok(None)
    }

    fn undo(
        &self,
        _: &Context<'_>,
        _: &OperationRow,
        _: &Value,
        _: &[RawFd],
    ) -> Result<(), Failure> {
        Err(forward_only())
    }
}

/// Trades `path` between the thread's folder and the copy. When only one
/// side has it, it moves to the other, and a folder it leaves empty in the
/// thread's folder goes, as jj would remove it.
///
/// Another program may add or remove the file at the same moment, so a
/// try that finds the world changed is made again, a few times.
fn exchange(files: &dyn Files, live: &Path, moving: &Path, path: &str) -> Result<(), Failure> {
    let (ours, theirs) = (live.join(path), moving.join(path));
    let mut last = None;
    for _ in 0..20 {
        let here = |p: &Path| std::fs::symlink_metadata(p).is_ok();
        let result = match (here(&ours), here(&theirs)) {
            (true, true) => files.exchange(&ours, &theirs),
            (false, true) => parent_of(&ours).and_then(|()| files.move_new(&theirs, &ours)),
            (true, false) => parent_of(&theirs)
                .and_then(|()| files.move_new(&ours, &theirs))
                .map(|()| prune(&ours, live)),
            (false, false) => Ok(()),
        };
        match result {
            Ok(()) => return Ok(()),
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::AlreadyExists
                ) =>
            {
                last = Some(error);
            }
            Err(error) => return Err(save_failed(&ours, error)),
        }
    }
    Err(save_failed(
        &ours,
        last.unwrap_or_else(|| std::io::Error::other("it kept changing")),
    ))
}

fn parent_of(path: &Path) -> std::io::Result<()> {
    match path.parent() {
        Some(parent) => std::fs::create_dir_all(parent),
        None => Ok(()),
    }
}

/// Removes the empty folders above `path`, up to `top`.
fn prune(path: &Path, top: &Path) {
    let mut dir = path.parent();
    while let Some(folder) = dir {
        if folder == top || std::fs::remove_dir(folder).is_err() {
            break;
        }
        dir = folder.parent();
    }
}

fn working_copy(folder: &Path) -> PathBuf {
    folder.join(".jj").join("working_copy")
}

/// A fingerprint of jj's record of a folder's files.
fn record(folder: &Path) -> Result<Value, Failure> {
    let dir = working_copy(folder);
    Ok(json!({
        "checkout": entry(&dir.join("checkout"))?,
        "tree_state": entry(&dir.join("tree_state"))?,
    }))
}

fn entry(path: &Path) -> Result<Entry, Failure> {
    Entry::at(path).map_err(super::save::read_failed)
}

fn only_copy(prepared: &Value) -> Option<String> {
    prepared["restore_from"].as_str().map(str::to_string)
}

fn forward_only() -> Failure {
    Failure::failed(
        "cannot_undo",
        "once jj records the move, an update only goes forward",
    )
}
