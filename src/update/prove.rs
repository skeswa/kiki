//! The last steps of an update: prove that no edit was lost, then remove
//! the second copy of `@` that a stale folder needed.
//! See `docs/reference/book/05-cascade.md#proving-nothing-was-lost`.
//!
//! Each saved file must be one of:
//!
//! 1. **Same**: the file on disk is the saved one, or both are missing.
//!    The "may be run as a program" setting and links count too.
//! 2. **Merged**: jj changed the file, and the disk matches the new working
//!    revision, which has no conflict there. jj's saved commit holds the
//!    saved version, and the new revision is a rewrite of it (it has the
//!    same change id). The new file must also hold both sides' changes; see
//!    `holds_both`.
//! 3. **In conflict**: jj recorded a conflict in the file, and one side of
//!    it is the saved version.
//!
//! With the swap, one more check: a file that kiki swapped out must be the
//! one it saved, or the one now in the folder. Anything else is a write
//! that came after the save and is no longer on disk.
//!
//! Any other answer is a failure, and the thread goes to `recovery`. Kiki
//! cannot tell a newer edit from a lost one, so a program that wrote a
//! saved file just after the move also gives a failure. That is a false
//! alarm, and nothing is lost.

use std::collections::{BTreeMap, BTreeSet};
use std::os::fd::RawFd;
use std::path::Path;

use serde_json::{Value, json};

use super::save::{list, prepared, read_failed, saved};
use super::{Entry, Plan, commit_of, diff_paths, fileset, read_json, tree, write_json};
use crate::failure::Failure;
use crate::operations::{Context, OperationRow, Step};

/// Proves each saved file, and writes the answer to `proof.json`.
pub struct Prove;

impl Step for Prove {
    /// It only reads.
    fn needs_repo_lock(&self) -> bool {
        false
    }

    fn run(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
        _locks: &[RawFd],
    ) -> Result<Value, Failure> {
        let plan = Plan::of(op)?;
        let root = &op.root_path;
        let saved_json = saved(&plan)?;
        let prepared = prepared(&plan)?;
        let swap = saved_json["mode"] == "swap";
        let live = &plan.workspace;
        let files = plan.files();

        let (final_commit, final_change) = commit_of(cx, root, &plan.at())?.ok_or_else(|| {
            Failure::failed("no_workspace", "jj does not list the thread's workspace")
        })?;
        let saved_commit = prepared["saved_commit"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let saved_change = commit_of(cx, root, &saved_commit)?.map(|(_, change)| change);
        let saved_tree = tree(cx, root, &saved_commit)?;
        let final_tree = tree(cx, root, &final_commit)?;
        let changed = diff_paths(cx, root, &saved_commit, &final_commit)?;
        let from_tree = tree(cx, root, &plan.from_commit)?;
        let to_tree = tree(cx, root, &plan.to_commit)?;

        // Which files `files/` holds: all of them, or the ones listed.
        let copied: Option<BTreeSet<String>> = match &saved_json["copied"] {
            Value::Null => None,
            other => Some(list(other)),
        };
        let in_copy = |path: &str| swap || copied.as_ref().is_none_or(|set| set.contains(path));
        let saved_entry = |path: &str| -> Result<Entry, Failure> {
            if in_copy(path) {
                Entry::at(&files.join(path)).map_err(read_failed)
            } else {
                Ok(saved_tree.get(path).cloned().unwrap_or(Entry::Missing))
            }
        };

        // The saved files are the thread's own work since its old base and
        // the files jj does not save. They also include any file jj did not
        // track whose name the move touched, such as an ignored `.env`.
        let mut checked: BTreeSet<String> = diff_paths(cx, root, &plan.from_commit, &saved_commit)?;
        checked.extend(list(&prepared["unsaved"]));
        if saved_json["fresh"] == json!(false) {
            // A stale folder's edits were in no commit when kiki saved it,
            // so every file it had, and every file jj had for it, is
            // checked. This does not trust kiki's reading of jj's history.
            let files_commit = saved_json["files_commit"].as_str().unwrap_or_default();
            checked.extend(tree(cx, root, files_commit)?.into_keys());
            checked.extend(paths_in(&files).map_err(|error| read_failed(error.to_string()))?);
        }
        let mut untracked_touched = BTreeSet::new();
        for path in &changed {
            if !saved_tree.contains_key(path) && in_copy(path) && saved_entry(path)?.exists() {
                untracked_touched.insert(path.clone());
            }
        }
        checked.extend(untracked_touched.iter().cloned());

        let mut failures: Vec<Value> = Vec::new();
        let copies = prepared["copies"].as_array().map_or(0, Vec::len);
        if copies > 1 {
            failures.push(json!({
                "path": "",
                "why": format!("jj made {copies} copies that may hold the edits, and kiki does not choose"),
            }));
        }
        for path in &checked {
            let was = saved_entry(path)?;
            let now = Entry::at(&live.join(path)).map_err(read_failed)?;
            if now == was {
                continue;
            }
            let why = match final_tree.get(path) {
                Some(Entry::Conflict) => {
                    let wanted = if in_copy(path) {
                        super::entry::bytes(&files.join(path))
                            .map_err(|error| read_failed(error.to_string()))?
                    } else {
                        show(cx, root, &saved_commit, path)?
                    };
                    let sides = conflict_sides(&show_conflict(cx, root, &final_commit, path)?);
                    if sides.is_some_and(|sides| sides.contains(&wanted)) {
                        continue;
                    }
                    "jj recorded a conflict here, but neither side is the saved version"
                }
                found => {
                    let found = found.cloned().unwrap_or(Entry::Missing);
                    let merged = changed.contains(path)
                        && found == now
                        && saved_tree.get(path).cloned().unwrap_or(Entry::Missing) == was
                        && saved_change.as_deref() == Some(final_change.as_str())
                        && holds_both(&from_tree, &to_tree, path, &was, &now);
                    if merged {
                        continue;
                    }
                    if changed.contains(path) {
                        "the file on disk is neither the saved version nor jj's merge of it"
                    } else {
                        "the file changed after the save"
                    }
                }
            };
            failures.push(json!({ "path": path, "why": why }));
        }
        // In place, an edit made after a crash met an edit the copy still
        // held. Kiki kept both and cannot tell which is wanted.
        if let Some(late) = super::read_json(&plan.recovery.join("late.json")) {
            for path in list(&late) {
                failures.push(json!({
                    "path": path,
                    "why": "the file changed after the move began; both versions are kept",
                }));
            }
        }
        if let Some(kept) = super::read_json(&plan.recovery.join("kept.json")) {
            for path in list(&kept) {
                failures.push(json!({
                    "path": path,
                    "why": "a folder here holds files jj does not track, and the new base has something else; kiki left the folder in place",
                }));
            }
        }
        if swap {
            let moving = plan.moving();
            for path in &changed {
                let out = Entry::at(&moving.join(path)).map_err(read_failed)?;
                let kept = Entry::at(&files.join(path)).map_err(read_failed)?;
                let now = Entry::at(&live.join(path)).map_err(read_failed)?;
                if out != kept && out != now {
                    failures.push(json!({
                        "path": path,
                        "why": format!(
                            "a write after the save was swapped out of the folder; it is kept in {}",
                            moving.join(path).display()
                        ),
                    }));
                }
            }
        }

        // jj left these alone because the folder has its own file there
        // (`05-cascade.md#files-that-jj-does-not-save`).
        let mut skipped = Vec::new();
        for path in &untracked_touched {
            if Entry::at(&live.join(path)).map_err(read_failed)? == saved_entry(path)? {
                skipped.push(path.clone());
            }
        }
        let moved: Vec<&String> = changed
            .iter()
            .filter(|path| !skipped.contains(path))
            .collect();
        let conflicts: Vec<&String> = final_tree
            .iter()
            .filter(|(_, entry)| **entry == Entry::Conflict)
            .map(|(path, _)| path)
            .collect();
        // The thread's own revisions below `@` that now hold a conflict,
        // newest first, so the note can name where each fix belongs. A
        // conflict only in `@` needs no squash (`05-cascade.md#conflicts`).
        let conflicted_revisions = if conflicts.is_empty() {
            Vec::new()
        } else {
            super::commits(
                cx,
                root,
                &format!(
                    "conflicts() & ({}..{}) ~ {}",
                    plan.to_commit, final_commit, final_commit
                ),
            )?
        };
        let copy = match prepared["copies"].as_array().map(Vec::as_slice) {
            Some([copy]) => copy.clone(),
            _ => Value::Null,
        };
        let proof = json!({
            "proven": failures.is_empty(),
            "failures": failures,
            "changed": moved,
            "conflicts": conflicts,
            "conflicted_revisions": conflicted_revisions,
            "skipped": skipped,
            "saved_commit": saved_commit,
            "copy": copy,
        });
        write_json(&plan.recovery.join("proof.json"), &proof)?;
        Ok(proof)
    }

    /// A proof that was not recorded runs again
    /// (`05-cascade.md#when-something-crashes`).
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
        Ok(())
    }
}

/// Whether `now` can be jj's clean merge of the saved version `was` with
/// the new base, by what each side changed since the old base:
///
/// - If the new base did not change the file, jj had no reason to, so no.
/// - If the thread did not change it, `now` must be the new base's.
/// - If both did, `now` must differ from each base. That rules out a file
///   that jj put back to the old or new base's version and so lost the
///   thread's edit.
fn holds_both(
    from: &BTreeMap<String, Entry>,
    to: &BTreeMap<String, Entry>,
    path: &str,
    was: &Entry,
    now: &Entry,
) -> bool {
    let old = from.get(path).cloned().unwrap_or(Entry::Missing);
    let new = to.get(path).cloned().unwrap_or(Entry::Missing);
    if old == new {
        return false;
    }
    if *was == old {
        return *now == new;
    }
    *now != old && *now != new
}

/// Every file and link under `dir`, without jj's and Git's own records at
/// its top.
fn paths_in(dir: &Path) -> std::io::Result<BTreeSet<String>> {
    let mut found = BTreeSet::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder)? {
            let entry = entry?;
            let name = entry.file_name();
            if folder == dir && (name == ".jj" || name == ".git") {
                continue;
            }
            if entry.file_type()?.is_dir() {
                folders.push(entry.path());
            } else if let Ok(path) = entry.path().strip_prefix(dir) {
                found.insert(path.to_string_lossy().into_owned());
            }
        }
    }
    Ok(found)
}

/// Removes the second copy of `@` that `update-stale` made, once the proof
/// has passed. In `recovery` it stays, as one of the choices in
/// `kk repair`.
pub struct DropCopy;

impl Step for DropCopy {
    fn run(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
        locks: &[RawFd],
    ) -> Result<Value, Failure> {
        let plan = Plan::of(op)?;
        let Some(copy) = droppable(&plan) else {
            return Ok(json!({ "dropped": false }));
        };
        cx.outside
            .jj
            .run(
                &op.root_path,
                &["--ignore-working-copy", "abandon", &copy],
                locks,
            )
            .map_err(|error| error.into_failure("jj_failed"))?;
        Ok(json!({ "dropped": copy }))
    }

    fn check(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
    ) -> Result<Option<Value>, Failure> {
        let plan = Plan::of(op)?;
        let Some(copy) = droppable(&plan) else {
            return Ok(Some(json!({ "dropped": false })));
        };
        let hidden = super::read(
            cx,
            &op.root_path,
            &["log", "--no-graph", "-r", &copy, "-T", "hidden"],
        )?;
        Ok((hidden.trim() == "true").then(|| json!({ "dropped": copy })))
    }

    fn undo(
        &self,
        _: &Context<'_>,
        _: &OperationRow,
        _: &Value,
        _: &[RawFd],
    ) -> Result<(), Failure> {
        Ok(())
    }
}

/// The copy to remove: only after a proof that passed.
fn droppable(plan: &Plan) -> Option<String> {
    let proof = read_json(&plan.recovery.join("proof.json"))?;
    if proof["proven"] != json!(true) {
        return None;
    }
    proof["copy"].as_str().map(str::to_string)
}

/// The bytes of one file in a commit.
fn show(cx: &Context<'_>, root: &Path, commit: &str, path: &str) -> Result<Vec<u8>, Failure> {
    raw(cx, root, &["file", "show", "-r", commit, &fileset(path)])
}

/// A conflicted file in jj's "snapshot" style, which lists each side in
/// full ([conflict markers]).
///
/// [conflict markers]: https://docs.jj-vcs.dev/latest/conflicts/#conflict-markers
fn show_conflict(
    cx: &Context<'_>,
    root: &Path,
    commit: &str,
    path: &str,
) -> Result<Vec<u8>, Failure> {
    raw(
        cx,
        root,
        &[
            "--config",
            "ui.conflict-marker-style=snapshot",
            "file",
            "show",
            "-r",
            commit,
            &fileset(path),
        ],
    )
}

fn raw(cx: &Context<'_>, root: &Path, args: &[&str]) -> Result<Vec<u8>, Failure> {
    let mut all = vec!["--ignore-working-copy"];
    all.extend_from_slice(args);
    cx.outside
        .jj
        .run(root, &all, &[])
        .map(|out| out.stdout)
        .map_err(|error| error.into_failure("jj_failed"))
}

/// Each side of a conflicted file written in jj's "snapshot" style, in
/// full, or `None` if the text is not one.
///
/// In that style a conflict looks like this. Text outside the markers is
/// the same on every side.
///
/// ```text
/// <<<<<<< conflict 1 of 1
/// +++++++ side one
/// A1
/// ------- the base both sides started from
/// l1
/// +++++++ side two
/// C1
/// >>>>>>> conflict 1 of 1 ends
/// ```
///
/// jj makes the markers longer than 7 characters when the file holds a
/// line that looks like one, so the length of the opening marker counts.
/// A section whose header ends with "(no terminating newline)" got a line
/// break added at its end, which is not part of the side.
pub fn conflict_sides(text: &[u8]) -> Option<Vec<Vec<u8>>> {
    let marker = |line: &[u8], byte: u8, length: usize| {
        line.len() >= length
            && line[..length].iter().all(|b| *b == byte)
            && matches!(line.get(length), None | Some(b' ') | Some(b'\n'))
    };
    let mut common: Vec<u8> = Vec::new();
    let mut sides: Option<Vec<Vec<u8>>> = None;
    // Inside a conflict: its marker length and its sections so far.
    let mut open: Option<(usize, Vec<Section>)> = None;
    for line in text.split_inclusive(|b| *b == b'\n') {
        match &mut open {
            None => {
                let length = line.iter().take_while(|b| **b == b'<').count();
                if length >= 7 && marker(line, b'<', length) {
                    open = Some((length, Vec::new()));
                    continue;
                }
                match &mut sides {
                    Some(sides) => sides
                        .iter_mut()
                        .for_each(|side| side.extend_from_slice(line)),
                    None => common.extend_from_slice(line),
                }
            }
            Some((length, sections)) => {
                let length = *length;
                let no_newline = line
                    .windows(b"(no terminating newline)".len())
                    .any(|w| w == b"(no terminating newline)");
                let section = |side| Section {
                    side,
                    cut: no_newline,
                    body: Vec::new(),
                };
                if marker(line, b'+', length) {
                    sections.push(section(true));
                } else if marker(line, b'-', length) {
                    sections.push(section(false));
                } else if marker(line, b'>', length) {
                    let found: Vec<Vec<u8>> = sections
                        .drain(..)
                        .filter(|section| section.side)
                        .map(|mut section| {
                            if section.cut && section.body.last() == Some(&b'\n') {
                                section.body.pop();
                            }
                            section.body
                        })
                        .collect();
                    let all = sides.get_or_insert_with(|| vec![common.clone(); found.len()]);
                    if all.len() != found.len() || found.is_empty() {
                        return None;
                    }
                    for (side, body) in all.iter_mut().zip(found) {
                        side.extend_from_slice(&body);
                    }
                    open = None;
                } else {
                    sections.last_mut()?.body.extend_from_slice(line);
                }
            }
        }
    }
    if open.is_some() { None } else { sides }
}

/// One section of a conflict: a side, or a base when `side` is false.
/// `cut` means jj added a line break at its end that is not in the file.
struct Section {
    side: bool,
    cut: bool,
    body: Vec<u8>,
}

#[cfg(test)]
mod tests {
    // jj's conflict text has markers of changing length, sides that end
    // without a line break, and several conflicts in one file. Each
    // combination changes which bytes belong to a side, and a mistake
    // would make a lost edit look kept. The end-to-end tests in
    // `tests/update.rs` run one real conflict; these cover the rest.
    use super::conflict_sides;

    #[test]
    fn rebuilds_each_side_of_two_conflicts_with_long_markers_and_no_last_newline() {
        let text = b"top\n\
<<<<<<<<< conflict 1 of 2\n\
+++++++++ side one\n\
A1\n\
--------- base\n\
<<<<<<< not a marker here\n\
+++++++++ side two\n\
C1\n\
>>>>>>>>> conflict 1 of 2 ends\n\
middle\n\
<<<<<<<<< conflict 2 of 2\n\
+++++++++ side one (no terminating newline)\n\
end-a\n\
--------- base\n\
end\n\
+++++++++ side two (no terminating newline)\n\
end-c\n\
>>>>>>>>> conflict 2 of 2 ends\n";
        let sides = conflict_sides(text).unwrap();
        assert_eq!(sides[0], b"top\nA1\nmiddle\nend-a");
        assert_eq!(sides[1], b"top\nC1\nmiddle\nend-c");
        // A deleted side is empty, and a text with no conflict is none.
        let deleted = b"<<<<<<< conflict 1 of 1\n+++++++ e\nchanged\n------- b\nkeep\n+++++++ d\n>>>>>>> conflict 1 of 1 ends\n";
        assert_eq!(conflict_sides(deleted).unwrap()[1], b"");
        assert_eq!(conflict_sides(b"plain\n"), None);
        assert_eq!(
            conflict_sides(b"<<<<<<< conflict 1 of 1\n+++++++ a\nx\n"),
            None
        );
    }
}
