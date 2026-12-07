//! Cleanup: ends a thread's terminals and moves its folder to the trash.
//! See `docs/reference/book/03-threads.md#cleanup-and-trash`.
//!
//! This build has the cleanup operation's journal entry: its steps in
//! order, its point of no return, and what finishing or undoing it means.
//! It also has the last two steps, which forget the workspace and delete
//! the bookmark. Catch-up can therefore finish a cleanup that was cut short
//! after the rename. The steps before the rename are not built yet (Stage 1,
//! step 7 of `docs/reference/book/15-build-sequencing.md`).

use std::os::fd::RawFd;

use rusqlite::{Transaction, params};
use serde_json::{Value, json};

use crate::failure::Failure;
use crate::operations::steps::{DeleteBookmark, ForgetWorkspace};
use crate::operations::{Context, OperationKind, OperationRow, Point, Step};
use crate::store::{Event, record_event};

/// The cleanup operation.
pub struct Cleanup;

/// The one cleanup operation kind, for [`crate::operations::kind`].
pub static CLEANUP: Cleanup = Cleanup;

/// The steps, in the book's order. Checking that a rename is possible comes
/// before the operation is written, so it is not a step.
const STEPS: &[&str] = &[
    "end_terminals",
    "snapshot",
    "record_folder",
    "rename_to_trash",
    "forget_workspace",
    "delete_bookmark",
];

impl OperationKind for Cleanup {
    fn name(&self) -> &'static str {
        "cleanup"
    }

    fn steps(&self) -> &'static [&'static str] {
        STEPS
    }

    /// Once the rename into the trash begins, kiki only goes forward
    /// (`docs/reference/book/13-architecture/op-log-watcher.md#finishing-interrupted-work`).
    fn point(&self) -> Point {
        Point::StepStarted("rename_to_trash")
    }

    fn step(&self, name: &str) -> Option<&'static dyn Step> {
        match name {
            "end_terminals" => Some(&NOT_BUILT),
            "snapshot" => Some(&NOT_BUILT),
            "record_folder" => Some(&NOT_BUILT),
            "rename_to_trash" => Some(&NOT_BUILT),
            "forget_workspace" => Some(&ForgetWorkspace),
            "delete_bookmark" => Some(&DeleteBookmark),
            _ => None,
        }
    }

    /// The thread is `closed`. Its row and revisions stay.
    fn finish(&self, tx: &Transaction<'_>, op: &OperationRow, now: i64) -> Result<(), Failure> {
        let changed = tx
            .execute(
                "UPDATE threads SET lifecycle = 'closed', closed_at = ?1
                 WHERE thread_id = ?2 AND lifecycle = 'closing'",
                params![now, op.thread_id],
            )
            .map_err(db("close a thread"))?;
        if changed == 1 {
            thread_event(tx, op, now, "thread_closed")?;
        }
        Ok(())
    }

    /// Cleanup stopped before the rename, so the thread is `active` again.
    fn undone(&self, tx: &Transaction<'_>, op: &OperationRow, now: i64) -> Result<(), Failure> {
        let changed = tx
            .execute(
                "UPDATE threads SET lifecycle = 'active'
                 WHERE thread_id = ?1 AND lifecycle = 'closing'",
                params![op.thread_id],
            )
            .map_err(db("reopen a thread"))?;
        if changed == 1 {
            thread_event(tx, op, now, "cleanup_stopped")?;
        }
        Ok(())
    }
}

/// A step that this build cannot run yet. It never claims to be done, so
/// an operation that reaches it fails and, after three tries, is `stuck`.
///
/// Undoing it does nothing, which is right for the three steps before the
/// rename: an ended terminal stays ended, a snapshot only saved files, and
/// the folder record is only a plan. The cleanup slice must revisit this
/// when it builds them.
struct NotBuilt;

static NOT_BUILT: NotBuilt = NotBuilt;

impl Step for NotBuilt {
    fn needs_repo_lock(&self) -> bool {
        false
    }

    fn run(
        &self,
        _cx: &Context<'_>,
        _op: &OperationRow,
        _before: &Value,
        _locks: &[RawFd],
    ) -> Result<Value, Failure> {
        Err(Failure::failed(
            "not_built",
            "this step of cleanup is not built yet",
        ))
    }

    fn check(
        &self,
        _cx: &Context<'_>,
        _op: &OperationRow,
        _before: &Value,
    ) -> Result<Option<Value>, Failure> {
        Ok(None)
    }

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

fn thread_event(
    tx: &Transaction<'_>,
    op: &OperationRow,
    now: i64,
    kind: &str,
) -> Result<i64, Failure> {
    record_event(
        tx,
        &Event {
            at: now,
            repo_id: Some(&op.repo_id),
            thread_id: Some(&op.thread_id),
            actor: "kiki",
            kind,
            level: "silent",
            detail: json!({ "operation_id": op.operation_id }),
        },
    )
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
