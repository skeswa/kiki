//! Restoring a folder from the trash: `kk trash restore`, and the repair
//! choice that puts a late-edited entry beside its workspace. See
//! `docs/reference/book/09-commands.md#kk-trash`.
//!
//! The steps, in the operations journal:
//!
//! 1. `claim`: move the entry from `held` to `restoring`, so a deletion
//!    cannot run at the same time.
//! 2. `rename_back`: rename the folder out of the trash.
//!
//! A rename happens whole or not at all, so the folder is either in the
//! trash or at its new path, never split. Once the rename begins, kiki
//! only goes forward.

use std::os::fd::RawFd;
use std::path::{Path, PathBuf};

use rusqlite::Transaction;
use serde_json::{Value, json};

use crate::failure::Failure;
use crate::operations::{self, Context, OperationKind, OperationRow, Point, Step};
use crate::store::{Event, Store, record_event};

use super::trash::Entry;

/// The restore operation.
pub struct Restore;

pub static RESTORE: Restore = Restore;

const STEPS: &[&str] = &["claim", "rename_back"];

/// Writes a restore of `entry` to `to`, in the caller's transaction.
pub fn begin(
    tx: &Transaction<'_>,
    entry: &Entry,
    to: &Path,
    actor: &str,
    now: i64,
) -> Result<String, Failure> {
    let plan = json!({
        "entry_id": entry.entry_id,
        "from": entry.trash_path,
        "to": to,
    });
    operations::begin(
        tx,
        &RESTORE,
        &entry.repo_id,
        &entry.thread_id,
        actor,
        &plan,
        now,
    )
}

impl OperationKind for Restore {
    fn name(&self) -> &'static str {
        "trash_restore"
    }

    fn steps(&self) -> &'static [&'static str] {
        STEPS
    }

    fn point(&self) -> Point {
        Point::StepStarted("rename_back")
    }

    fn step(&self, name: &str) -> Option<&'static dyn Step> {
        match name {
            "claim" => Some(&Claim),
            "rename_back" => Some(&RenameBack),
            _ => None,
        }
    }

    fn finish(&self, tx: &Transaction<'_>, op: &OperationRow, now: i64) -> Result<(), Failure> {
        let changed = tx
            .execute(
                "UPDATE trash SET state = 'restored' WHERE entry_id = ?1
                 AND state = 'restoring'",
                [op.plan["entry_id"].as_str()],
            )
            .map_err(db("mark the entry restored"))?;
        if changed == 1 {
            record_event(
                tx,
                &Event {
                    at: now,
                    repo_id: Some(&op.repo_id),
                    thread_id: Some(&op.thread_id),
                    actor: &op.actor,
                    kind: "trash_restored",
                    level: "silent",
                    detail: json!({
                        "entry_id": op.plan["entry_id"],
                        "from": op.plan["from"],
                        "to": op.plan["to"],
                    }),
                },
            )?;
        }
        Ok(())
    }

    fn undone(&self, _tx: &Transaction<'_>, _op: &OperationRow, _now: i64) -> Result<(), Failure> {
        Ok(())
    }
}

/// Step 1: `held` to `restoring`.
struct Claim;

impl Step for Claim {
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
        let mut store = Store::open(&cx.state_dir, cx.outside.stops.as_ref())?;
        let changed = store.write(|tx| {
            tx.execute(
                "UPDATE trash SET state = 'restoring' WHERE entry_id = ?1 AND state = 'held'",
                [op.plan["entry_id"].as_str()],
            )
            .map_err(db("claim the entry"))
        })?;
        if changed == 0 {
            return Err(Failure::new(
                4,
                "entry_busy",
                "the trash entry is being deleted or restored by someone else",
            ));
        }
        Ok(json!({}))
    }

    fn check(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
    ) -> Result<Option<Value>, Failure> {
        let store = Store::open(&cx.state_dir, cx.outside.stops.as_ref())?;
        let state: Option<String> = store
            .reader()
            .query_row(
                "SELECT state FROM trash WHERE entry_id = ?1",
                [op.plan["entry_id"].as_str()],
                |row| row.get(0),
            )
            .map_err(db("read the entry"))?;
        Ok((state.as_deref() == Some("restoring")).then(|| json!({})))
    }

    fn undo(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
        _locks: &[RawFd],
    ) -> Result<(), Failure> {
        let mut store = Store::open(&cx.state_dir, cx.outside.stops.as_ref())?;
        store.write(|tx| {
            tx.execute(
                "UPDATE trash SET state = 'held' WHERE entry_id = ?1 AND state = 'restoring'",
                [op.plan["entry_id"].as_str()],
            )
            .map_err(db("give the entry back"))
        })?;
        Ok(())
    }
}

/// Step 2: the rename. Already done if only the new path exists.
struct RenameBack;

impl Step for RenameBack {
    fn needs_repo_lock(&self) -> bool {
        false
    }

    fn run(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        before: &Value,
        _locks: &[RawFd],
    ) -> Result<Value, Failure> {
        if let Some(done) = self.check(cx, op, before)? {
            return Ok(done);
        }
        let (from, to) = paths(op);
        if to.symlink_metadata().is_ok() {
            return Err(Failure::new(
                4,
                "path_taken",
                format!("{} is taken", to.display()),
            ));
        }
        super::trash::rename(&from, &to)?;
        Ok(json!({ "to": to }))
    }

    fn check(
        &self,
        _cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
    ) -> Result<Option<Value>, Failure> {
        let (from, to) = paths(op);
        Ok(
            (from.symlink_metadata().is_err() && to.symlink_metadata().is_ok())
                .then(|| json!({ "to": to })),
        )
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
            "a restored folder is not moved back by an undo",
        ))
    }
}

fn paths(op: &OperationRow) -> (PathBuf, PathBuf) {
    (
        PathBuf::from(op.plan["from"].as_str().unwrap_or_default()),
        PathBuf::from(op.plan["to"].as_str().unwrap_or_default()),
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
