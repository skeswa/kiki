//! Cleanup: ends a thread's terminals and moves its folder to the trash.
//! See `docs/reference/book/03-threads.md#cleanup-and-trash`.
//!
//! Before the operation is written, kiki checks that a plain rename into
//! the trash is possible, on one disk ([`trash::check_same_disk`]). Then
//! the steps, each written in the operations journal before it runs:
//!
//! 1. `end_terminals`: end the harness and the other terminals, politely
//!    and then by force ([`crate::thread::ending`]).
//! 2. `snapshot`: let jj save the folder, and compare it with what the
//!    close decision covered. Anything new is a late edit.
//! 3. `record_folder`: snapshot once more, then record every file and its
//!    hash in a `trash` row.
//! 4. `forget_workspace`: `jj workspace forget`.
//! 5. `rename_to_trash`: rename the folder into the trash.
//! 6. `delete_bookmark`: delete the local bookmark, if the work arrived or
//!    there never was any, or move a kept bookmark onto the kept work.
//!    Either only if it is still where kiki put it.
//!
//! Then the thread is `closed`. Its row and its harness session id stay,
//! so `kk reopen` can bring it back.
//!
//! **Forget before rename.** The book renames first and forgets second.
//! In a colocated repo (jj and Git side by side), jj also keeps a Git
//! "worktree" record for each workspace, and removes it only while the
//! folder is still in place. Measured on jj 0.46.0: after a rename and then
//! a forget, Git kept the record, and a later `jj workspace add` at the
//! same path failed ("a missing but already registered worktree"). So
//! `kk reopen` could never use the old path. Kiki forgets first, and the
//! point after which it only goes forward is the forget.
//!
//! **A late edit** is any change that the close decision did not cover,
//! unsaved files included. Cleanup then stops before the folder moves,
//! and the thread is `active` again with a loud `cleanup_late_edit` event.

use std::collections::BTreeSet;
use std::os::fd::RawFd;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::{Value, json};

use crate::failure::Failure;
use crate::operations::locks::{COMMAND_WAIT, Held};
use crate::operations::steps::{DeleteBookmark, ForgetWorkspace};
use crate::operations::{self, Context, Mode, OperationKind, OperationRow, Outcome, Point, Step};
use crate::store::{Event, Store, record_event};
use crate::thread::{ending, unsaved};

pub mod automatic;
pub mod children;
pub mod restore;
pub mod trash;

/// The cleanup operation.
pub struct Cleanup;

/// A thread's row, as cleanup reads it: repo, workspace name and path,
/// bookmark, and the commit kiki put the bookmark at.
type ThreadRow = (String, String, String, Option<String>, Option<String>);

/// The one cleanup operation kind, for [`crate::operations::kind`].
pub static CLEANUP: Cleanup = Cleanup;

/// The steps, in order. Checking that a rename is possible comes before
/// the operation is written, so it is not a step.
const STEPS: &[&str] = &[
    "end_terminals",
    "snapshot",
    "record_folder",
    "forget_workspace",
    "rename_to_trash",
    "delete_bookmark",
];

/// What a cleanup is for, saved in its plan.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    /// `kept`, `no_changes`, `unfinished_only`, `arrived`, or `failed`.
    pub how: String,
    /// The `@` commit that the decision covered. A different one later is
    /// a late edit. `None` when the folder is missing.
    pub covered_head: Option<String>,
    /// The finished tip, or `None` when it is the base.
    pub tip: Option<String>,
    /// Finished revisions that stay in jj: commit ids, newest first.
    pub kept: Vec<String>,
    /// Unfinished revisions that stay in jj, as `{commit, change}`.
    pub unfinished: Vec<Value>,
    /// Whether the bookmark goes: the work arrived, or there never was any.
    pub delete_bookmark: bool,
    /// The folder was gone before cleanup began.
    pub folder_missing: bool,
    /// The lifecycle to return to if cleanup stops before the rename.
    pub from: String,
}

/// Writes a cleanup operation for a thread, and moves the thread from
/// `plan.from` to `closing`, in the caller's transaction. Returns the
/// operation's id, or `None` if the thread was no longer in `plan.from`.
///
/// The caller has already checked the disk with
/// [`trash::check_same_disk`].
pub fn begin(
    tx: &Transaction<'_>,
    thread_id: &str,
    actor: &str,
    plan: &Plan,
    trash_dir: &Path,
    trash_days: u32,
    now: i64,
) -> Result<Option<String>, Failure> {
    let row: Option<ThreadRow> = tx
        .query_row(
            "SELECT repo_id, workspace_name, workspace_path, bookmark, bookmark_commit
             FROM threads WHERE thread_id = ?1",
            [thread_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .optional()
        .map_err(db("read the thread"))?;
    let Some((repo_id, workspace_name, workspace_path, bookmark, bookmark_commit)) = row else {
        return Ok(None);
    };
    // Another operation on the thread may have begun since the caller
    // looked. Checked again here, in the same transaction that writes this
    // one, so two can never both begin.
    let busy: bool = tx
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM operations WHERE thread_id = ?1
               AND state IN ('running','undoing','stuck'))",
            [thread_id],
            |found| found.get(0),
        )
        .map_err(db("look for a running operation"))?;
    if busy {
        return Ok(None);
    }
    let changed = tx
        .execute(
            "UPDATE threads SET lifecycle = 'closing', touched_at = ?1
             WHERE thread_id = ?2 AND lifecycle = ?3",
            params![now, thread_id, plan.from],
        )
        .map_err(db("start closing the thread"))?;
    if changed == 0 {
        return Ok(None);
    }
    let entry_id = crate::store::new_id();
    let trash_path = trash::entry_path(trash_dir, &entry_id, Path::new(&workspace_path));
    let value = json!({
        "how": plan.how,
        "from": plan.from,
        "workspace_name": workspace_name,
        "workspace_path": workspace_path,
        "bookmark": if plan.delete_bookmark { bookmark.clone() } else { None },
        "bookmark_commit": bookmark_commit,
        "kept_bookmark": if plan.delete_bookmark { None } else { bookmark },
        "covered_head": plan.covered_head,
        "tip": plan.tip,
        "kept": plan.kept,
        "unfinished": plan.unfinished,
        "folder_missing": plan.folder_missing,
        "entry_id": entry_id,
        "trash_dir": trash_dir,
        "trash_path": trash_path,
        "trash_days": trash_days,
    });
    let id = operations::begin(tx, &CLEANUP, &repo_id, thread_id, actor, &value, now)?;
    Ok(Some(id))
}

/// Runs a cleanup until it ends, holding the thread's lock in `held`, and
/// trying again while the repo lock is busy, for up to [`COMMAND_WAIT`].
pub fn drive(
    cx: &Context<'_>,
    store: &mut Store,
    operation_id: &str,
    held: &mut Held,
) -> Result<Outcome, Failure> {
    let started = Instant::now();
    loop {
        match operations::drive(cx, store, operation_id, held, Mode::Live)? {
            Outcome::Busy if started.elapsed() < COMMAND_WAIT => {
                std::thread::sleep(Duration::from_millis(20));
            }
            outcome => return Ok(outcome),
        }
    }
}

impl OperationKind for Cleanup {
    fn name(&self) -> &'static str {
        "cleanup"
    }

    fn steps(&self) -> &'static [&'static str] {
        STEPS
    }

    /// Once the forget begins, kiki only goes forward. See the module's
    /// note on why the forget comes before the rename.
    fn point(&self) -> Point {
        Point::StepStarted("forget_workspace")
    }

    fn step(&self, name: &str) -> Option<&'static dyn Step> {
        match name {
            "end_terminals" => Some(&EndTerminals),
            "snapshot" => Some(&Snapshot),
            "record_folder" => Some(&RecordFolder),
            "forget_workspace" => Some(&ForgetWorkspace),
            "rename_to_trash" => Some(&RenameToTrash),
            "delete_bookmark" => Some(&DeleteBookmark),
            _ => None,
        }
    }

    /// The thread is `closed`. Its row and revisions stay.
    fn finish(&self, tx: &Transaction<'_>, op: &OperationRow, now: i64) -> Result<(), Failure> {
        let deleted: bool = tx
            .query_row(
                "SELECT COALESCE(json_extract(result, '$.deleted'), 0) FROM operation_steps
                 WHERE operation_id = ?1 AND kind = 'delete_bookmark'",
                [&op.operation_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(db("read the bookmark step"))?
            .unwrap_or(false);
        let moved_to: Option<String> = tx
            .query_row(
                "SELECT json_extract(result, '$.moved_to') FROM operation_steps
                 WHERE operation_id = ?1 AND kind = 'delete_bookmark'",
                [&op.operation_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(db("read the bookmark step"))?
            .flatten();
        let changed = tx
            .execute(
                "UPDATE threads SET lifecycle = 'closed', closed_at = ?1,
                   tip_commit = COALESCE(?2, tip_commit), rex_session = NULL,
                   bookmark = CASE WHEN ?3 THEN NULL ELSE bookmark END,
                   bookmark_commit = CASE WHEN ?3 THEN NULL
                     ELSE COALESCE(?5, bookmark_commit) END
                 WHERE thread_id = ?4 AND lifecycle = 'closing'",
                params![
                    now,
                    op.plan["tip"].as_str(),
                    deleted,
                    op.thread_id,
                    moved_to
                ],
            )
            .map_err(db("close a thread"))?;
        if changed == 1 {
            record_event(
                tx,
                &Event {
                    at: now,
                    repo_id: Some(&op.repo_id),
                    thread_id: Some(&op.thread_id),
                    actor: &op.actor,
                    kind: "thread_closed",
                    level: "silent",
                    detail: json!({
                        "operation_id": op.operation_id,
                        "how": op.plan["how"],
                        "tip": op.plan["tip"],
                        "kept": op.plan["kept"],
                        "unfinished": op.plan["unfinished"],
                        "bookmark_deleted": deleted,
                        "trash_path": op.plan["trash_path"],
                    }),
                },
            )?;
            // Good news for the owner, as a soft notification: work landed
            // and its thread is put away (`12-observability.md`).
            let landed: bool = tx
                .query_row(
                    "SELECT arrived_how = 'landed' FROM threads WHERE thread_id = ?1",
                    [&op.thread_id],
                    |row| Ok(row.get::<_, Option<bool>>(0)?.unwrap_or(false)),
                )
                .map_err(db("read how the thread arrived"))?;
            if landed && op.plan["from"] == "arrived" {
                record_event(
                    tx,
                    &Event {
                        at: now,
                        repo_id: Some(&op.repo_id),
                        thread_id: Some(&op.thread_id),
                        actor: &op.actor,
                        kind: "landed",
                        level: "soft",
                        detail: json!({
                            "operation_id": op.operation_id,
                            "tip": op.plan["tip"],
                            "trash_path": op.plan["trash_path"],
                        }),
                    },
                )?;
            }
        }
        Ok(())
    }

    /// Cleanup stopped before the folder moved, so the thread goes back to
    /// where it was, usually `active`. A late edit is new work, so an
    /// `arrived` thread goes back to `active` then
    /// (`03-threads.md#cleanup-and-trash`). Any other stop, such as a crash,
    /// leaves it `arrived`, and the cleanup can run again.
    fn undone(&self, tx: &Transaction<'_>, op: &OperationRow, now: i64) -> Result<(), Failure> {
        let error: Option<String> = tx
            .query_row(
                "SELECT error FROM operations WHERE operation_id = ?1",
                [&op.operation_id],
                |row| row.get(0),
            )
            .map_err(db("read the operation's error"))?;
        let late_edit = error
            .as_deref()
            .is_some_and(|error| error.contains("late edit"));
        let from = match op.plan["from"].as_str().unwrap_or("active") {
            "arrived" if late_edit => "active",
            from => from,
        };
        let changed = tx
            .execute(
                // Work that came back after it arrived did not arrive,
                // so a thread that goes back to `active` is no longer
                // `folded` or `landed`.
                "UPDATE threads SET lifecycle = ?1, touched_at = ?2,
                   arrived_how = CASE WHEN ?1 = 'arrived' THEN arrived_how ELSE NULL END
                 WHERE thread_id = ?3 AND lifecycle = 'closing'",
                params![from, now, op.thread_id],
            )
            .map_err(db("reopen a thread"))?;
        if changed == 1 {
            record_event(
                tx,
                &Event {
                    at: now,
                    repo_id: Some(&op.repo_id),
                    thread_id: Some(&op.thread_id),
                    actor: "kiki",
                    kind: "cleanup_stopped",
                    level: "silent",
                    detail: json!({ "operation_id": op.operation_id, "error": error }),
                },
            )?;
        }
        Ok(())
    }
}

/// Step 1: ends the harness and every terminal of the thread's session.
struct EndTerminals;

impl Step for EndTerminals {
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
        let ended = ending::end_terminals(
            cx,
            &op.thread_id,
            ending::Which::Session,
            "ended",
            "the thread is closing",
        )?;
        Ok(json!({
            "sessions": ended.sessions,
            "forced": ended.forced,
            "left_in_folder": ended.left_in_folder.iter().map(|(pid, _)| pid).collect::<Vec<_>>(),
        }))
    }

    /// Already done if no harness of the thread is live.
    fn check(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
    ) -> Result<Option<Value>, Failure> {
        let store = Store::open(&cx.state_dir, cx.outside.stops.as_ref())?;
        let live = ending::live_runs(cx, &store, &op.thread_id)?;
        Ok(live.is_empty().then(|| json!({ "sessions": [] })))
    }

    /// An ended terminal stays ended.
    fn undo(
        &self,
        _cx: &Context<'_>,
        _op: &OperationRow,
        _before: &Value,
        _locks: &[RawFd],
    ) -> Result<(), Failure> {
        Ok(())
    }
}

/// Step 2: lets jj save the folder, and looks for a late edit.
struct Snapshot;

impl Step for Snapshot {
    fn run(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
        locks: &[RawFd],
    ) -> Result<Value, Failure> {
        if op.plan["folder_missing"] == true {
            return Ok(json!({ "skipped": true }));
        }
        let head = saved_head(cx, op, locks)?;
        Ok(json!({ "head": head }))
    }

    fn check(
        &self,
        _cx: &Context<'_>,
        _op: &OperationRow,
        _before: &Value,
    ) -> Result<Option<Value>, Failure> {
        Ok(None)
    }

    /// A snapshot only saved files.
    fn undo(
        &self,
        _cx: &Context<'_>,
        _op: &OperationRow,
        _before: &Value,
        _locks: &[RawFd],
    ) -> Result<(), Failure> {
        Ok(())
    }
}

/// Step 3: records every file and its hash in a `planned` trash row.
struct RecordFolder;

impl Step for RecordFolder {
    fn run(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
        locks: &[RawFd],
    ) -> Result<Value, Failure> {
        if op.plan["folder_missing"] == true {
            return Ok(json!({ "skipped": true }));
        }
        // A program may have written since step 2, so save and compare
        // once more, just before the record.
        let head = saved_head(cx, op, locks)?;
        let folder = folder(op)?;
        let tracked = tracked_files(cx, &folder, locks)?;
        let record = trash::record(&folder, Some(&tracked));
        // The record counts every file jj does not track as ignored. A file
        // written after the snapshot is not tracked either, but it is not
        // ignored: it is a late edit. So save once more; a file like that
        // changes the head, and the close stops.
        let again = saved_head(cx, op, locks)?;
        if again != head {
            return Err(Failure::new(
                4,
                "late_edit",
                "late edit: the folder changed while kiki recorded it; the thread is active again",
            ));
        }
        let entry_id = text(&op.plan, "entry_id")?;
        let mut store = Store::open(&cx.state_dir, cx.outside.stops.as_ref())?;
        let now = cx.now();
        store.write(|tx| {
            trash::plan(
                tx,
                &entry_id,
                &op.repo_id,
                &op.thread_id,
                &folder,
                Path::new(&text(&op.plan, "trash_path")?),
                &record,
                Some(&head),
                now,
            )
        })?;
        Ok(json!({ "entry_id": entry_id, "head": head }))
    }

    /// Already done if the record is saved.
    fn check(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
    ) -> Result<Option<Value>, Failure> {
        let entry_id = text(&op.plan, "entry_id")?;
        let store = Store::open(&cx.state_dir, cx.outside.stops.as_ref())?;
        let saved: bool = store
            .reader()
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM trash WHERE entry_id = ?1
                   AND file_record IS NOT NULL)",
                [&entry_id],
                |row| row.get(0),
            )
            .map_err(db("look for the record"))?;
        Ok(saved.then(|| json!({ "entry_id": entry_id })))
    }

    /// The row was only a plan; the folder never moved.
    fn undo(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
        _locks: &[RawFd],
    ) -> Result<(), Failure> {
        let entry_id = text(&op.plan, "entry_id")?;
        let mut store = Store::open(&cx.state_dir, cx.outside.stops.as_ref())?;
        store.write(|tx| {
            tx.execute(
                "DELETE FROM trash WHERE entry_id = ?1 AND state = 'planned'",
                [&entry_id],
            )
            .map_err(db("drop a planned trash entry"))
        })?;
        Ok(())
    }
}

/// Step 5: renames the folder into the trash. Already done if only the
/// trash path exists. Both or neither: stop, and `kk repair` lists it.
struct RenameToTrash;

impl Step for RenameToTrash {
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
        if op.plan["folder_missing"] == true {
            prune_worktrees(cx, op);
            return Ok(json!({ "skipped": true }));
        }
        let folder = folder(op)?;
        let target = PathBuf::from(text(&op.plan, "trash_path")?);
        let place = folder.symlink_metadata().is_ok();
        let in_trash = target.symlink_metadata().is_ok();
        match (place, in_trash) {
            (true, false) => {
                trash::make_trash(Path::new(&text(&op.plan, "trash_dir")?))?;
                trash::rename(&folder, &target)?;
            }
            (false, true) => {}
            (true, true) => {
                return Err(Failure::failed(
                    "both_present",
                    format!(
                        "{} is both in place and in the trash at {}",
                        folder.display(),
                        target.display()
                    ),
                ));
            }
            (false, false) => {
                return Err(Failure::failed(
                    "folder_missing",
                    format!("{} is neither in place nor in the trash", folder.display()),
                ));
            }
        }
        hold(cx, op)?;
        Ok(json!({ "trash_path": target }))
    }

    fn check(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
    ) -> Result<Option<Value>, Failure> {
        if op.plan["folder_missing"] == true {
            return Ok(Some(json!({ "skipped": true })));
        }
        let folder = folder(op)?;
        let target = PathBuf::from(text(&op.plan, "trash_path")?);
        if folder.symlink_metadata().is_err() && target.symlink_metadata().is_ok() {
            hold(cx, op)?;
            return Ok(Some(json!({ "trash_path": target })));
        }
        Ok(None)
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
            "a folder in the trash is not moved back by an undo; use kk trash restore",
        ))
    }
}

/// Drops Git's record of worktrees whose folders are gone. In a colocated
/// repo, Git keeps a "worktree" record for each jj workspace, and jj
/// removes it only while the folder is still there. Without this, Git
/// would refuse the same path when `kk reopen` adds the workspace again.
/// jj runs `git worktree prune` for kiki. In a repo with no Git beside
/// it, this fails, which changes nothing.
pub fn prune_worktrees(cx: &Context<'_>, op: &OperationRow) {
    let _ = cx.outside.jj.run(
        &op.root_path,
        &[
            "--ignore-working-copy",
            "util",
            "exec",
            "--",
            "git",
            "worktree",
            "prune",
        ],
        &[],
    );
}

/// Marks the planned trash row `held`, with its day of deletion.
fn hold(cx: &Context<'_>, op: &OperationRow) -> Result<(), Failure> {
    let entry_id = text(&op.plan, "entry_id")?;
    let days = op.plan["trash_days"].as_u64().unwrap_or(7) as u32;
    let mut store = Store::open(&cx.state_dir, cx.outside.stops.as_ref())?;
    let now = cx.now();
    store.write(|tx| trash::hold(tx, &entry_id, &op.actor, days, now))?;
    Ok(())
}

/// Saves the folder with jj and returns `@`'s commit. Fails with a late
/// edit if jj left a file unsaved, or if `@` is not the commit that the
/// close decision covered.
fn saved_head(cx: &Context<'_>, op: &OperationRow, locks: &[RawFd]) -> Result<String, Failure> {
    let folder = folder(op)?;
    let found = unsaved::snapshot(cx, &folder, locks)?;
    let mut store = Store::open(&cx.state_dir, cx.outside.stops.as_ref())?;
    let now = cx.now();
    store.write(|tx| unsaved::record(tx, &op.thread_id, &found.paths, now))?;
    let head = head_of(cx, &folder, locks)?;
    let covered = op.plan["covered_head"].as_str();
    let what = if !found.paths.is_empty() {
        Some(format!("jj did not save {}", found.paths.join(", ")))
    } else if covered.is_some_and(|covered| covered != head) {
        Some("the folder changed after the close was decided".to_string())
    } else {
        None
    };
    if let Some(what) = what {
        store.write(|tx| {
            record_event(
                tx,
                &Event {
                    at: now,
                    repo_id: Some(&op.repo_id),
                    thread_id: Some(&op.thread_id),
                    actor: "kiki",
                    kind: "cleanup_late_edit",
                    level: "loud",
                    detail: json!({ "operation_id": op.operation_id, "what": what }),
                },
            )
        })?;
        return Err(Failure::new(
            4,
            "late_edit",
            format!("late edit: {what}; the thread is active again"),
        ));
    }
    Ok(head)
}

/// The commit of `@` in a workspace, as jj last saved it.
pub fn head_of(cx: &Context<'_>, folder: &Path, locks: &[RawFd]) -> Result<String, Failure> {
    let output = cx
        .outside
        .jj
        .run(
            folder,
            &[
                "--ignore-working-copy",
                "log",
                "--no-graph",
                "-r",
                "@",
                "-T",
                r#"commit_id ++ "\n""#,
            ],
            locks,
        )
        .map_err(|error| error.into_failure("jj_failed"))?;
    output
        .stdout_text()
        .lines()
        .next()
        .map(str::to_string)
        .ok_or_else(|| Failure::failed("jj_unreadable", "jj named no working revision"))
}

/// The files jj saved in the workspace's `@`, relative to its folder.
pub fn tracked_files(
    cx: &Context<'_>,
    folder: &Path,
    locks: &[RawFd],
) -> Result<BTreeSet<String>, Failure> {
    let output = cx
        .outside
        .jj
        .run(folder, &["--ignore-working-copy", "file", "list"], locks)
        .map_err(|error| error.into_failure("jj_failed"))?;
    Ok(output.stdout_text().lines().map(str::to_string).collect())
}

fn folder(op: &OperationRow) -> Result<PathBuf, Failure> {
    Ok(PathBuf::from(text(&op.plan, "workspace_path")?))
}

fn text(value: &Value, key: &str) -> Result<String, Failure> {
    value[key]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| Failure::failed("bad_plan", format!("the operation's plan has no {key}")))
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
