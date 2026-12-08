//! Folding a helper into its parent. See
//! `docs/reference/book/07-publishing.md#folding-into-a-parent`.
//!
//! ```text
//! before                        after
//!
//! @  parent's unfinished work   @  parent's unfinished work
//! │ ○  h2  child's tip          ○  h2  the parent's new finished tip
//! │ ○  h1                       ○  h1
//! ├─╯                           ○  p1
//! ○  p1  parent's finished tip
//! ```
//!
//! The child's revisions already sit on the parent's finished tip, so jj
//! only moves the parent's unfinished part on top of the child's tip.
//! That is a base update of the parent's unfinished part, from `p1` to
//! `h2`. So a fold reuses the update's steps as they are: save, move,
//! swap, and prove ([`crate::update`]). It moves by swapping, as the owner
//! chose for every update in D-0031. Only its start and its end are
//! its own. It moves the parent's bookmark. It records the fold and the
//! parent's note in one transaction. Then the child is cleaned up.
//!
//! The operation is of kind `arrive`, on the child's row, and holds both
//! threads' locks: the parent's first, as the book's lock order asks.
//! While it runs, the parent shows `updating`: it has a `base_updates`
//! row of its own, which never changes the parent's base.

use std::os::fd::RawFd;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::{Value, json};

use super::{Arrival, Thread, db, thread};
use crate::cleanup;
use crate::failure::Failure;
use crate::operations::locks::{CATCH_UP_WAIT, COMMAND_WAIT, Held, Taken};
use crate::operations::{self, Context, Mode, OperationKind, OperationRow, Outcome, Point, Step};
use crate::store::{Event, Store, new_id, record_event};
use crate::update::moment::{self, Moment, Verdict};
use crate::update::{self, Plan};

/// The fold operation, for [`crate::operations::kind`].
pub struct Fold;

pub static FOLD: Fold = Fold;

const STEPS: &[&str] = &[
    "save",
    "prepare",
    "restore",
    "rebase",
    "swap",
    "prove",
    "drop_copy",
    "bookmark",
];

impl OperationKind for Fold {
    fn name(&self) -> &'static str {
        "arrive"
    }

    fn steps(&self) -> &'static [&'static str] {
        STEPS
    }

    /// As for an update: once jj starts to record the move, kiki only goes
    /// forward. Before that, a crash undoes the fold, nothing moved, and
    /// it starts again from the beginning.
    fn point(&self) -> Point {
        Point::StepStarted("prepare")
    }

    fn step(&self, name: &str) -> Option<&'static dyn Step> {
        match name {
            "save" => Some(&update::save::Save),
            "prepare" => Some(&update::save::Prepare),
            "restore" => Some(&update::moving::Restore),
            "rebase" => Some(&update::moving::Rebase),
            "swap" => Some(&update::moving::Swap),
            "prove" => Some(&update::prove::Prove),
            "drop_copy" => Some(&update::prove::DropCopy),
            "bookmark" => Some(&MoveBookmark),
            _ => None,
        }
    }

    /// The parent's lock, then the child's, and no others.
    fn threads(&self, op: &OperationRow) -> Vec<String> {
        let mut ids: Vec<String> = op.plan["parent_id"]
            .as_str()
            .map(str::to_string)
            .into_iter()
            .collect();
        ids.push(op.thread_id.clone());
        ids
    }

    fn finish(&self, tx: &Transaction<'_>, op: &OperationRow, now: i64) -> Result<(), Failure> {
        record(tx, op, now)
    }

    fn undone(&self, tx: &Transaction<'_>, op: &OperationRow, now: i64) -> Result<(), Failure> {
        let plan = &op.plan;
        tx.execute(
            "DELETE FROM base_updates WHERE update_id = ?1 AND state = 'updating'",
            [plan["update_id"].as_str()],
        )
        .map_err(db("drop the fold's update"))?;
        tx.execute(
            "UPDATE arrivals SET state = 'ready' WHERE arrival_id = ?1 AND state = 'moving'",
            [plan["arrival_id"].as_str()],
        )
        .map_err(db("put the arrival back"))?;
        let error: Option<String> = tx
            .query_row(
                "SELECT error FROM operations WHERE operation_id = ?1",
                [&op.operation_id],
                |row| row.get(0),
            )
            .map_err(db("read why the fold stopped"))?;
        if let Ok(plan) = Plan::of(op)
            && plan.recovery.exists()
        {
            update::keep_folder_as_trash(
                tx,
                &op.repo_id,
                &op.thread_id,
                &plan.recovery,
                plan.trash_days,
                now,
            )?;
        }
        record_event(
            tx,
            &Event {
                at: now,
                repo_id: Some(&op.repo_id),
                thread_id: Some(&op.thread_id),
                actor: "kiki",
                kind: "fold_waiting",
                level: "silent",
                detail: json!({ "arrival_id": plan["arrival_id"], "reason": error }),
            },
        )?;
        Ok(())
    }

    /// A prompt to the parent that waited 3 seconds goes first, as for
    /// any update of the parent's files.
    fn may_start(
        &self,
        tx: &Transaction<'_>,
        op: &OperationRow,
        step: &str,
        now: i64,
    ) -> Result<Option<String>, Failure> {
        let parent = op.plan["parent_id"].as_str().unwrap_or_default();
        update::gives_way(tx, &op.operation_id, parent, step, now)
    }

    /// After a crash, the steps that change the parent's files wait for
    /// the parent's safe moment.
    fn holds_back(
        &self,
        cx: &Context<'_>,
        store: &mut Store,
        op: &OperationRow,
    ) -> Result<Option<String>, Failure> {
        let parent = op.plan["parent_id"].as_str().unwrap_or_default();
        match moment::check(cx, store, parent, cx.moment())? {
            Verdict::Safe(_) => Ok(None),
            Verdict::Wait(why) => Ok(Some(why)),
        }
    }
}

/// Step 8: moves the parent's bookmark onto the child's tip, if it is
/// still where kiki put it, on the parent's old tip.
struct MoveBookmark;

impl Step for MoveBookmark {
    fn run(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
        locks: &[RawFd],
    ) -> Result<Value, Failure> {
        let plan = &op.plan;
        let (Some(name), Some(from), Some(to)) = (
            plan["parent_bookmark"].as_str(),
            plan["from_commit"].as_str(),
            plan["to_commit"].as_str(),
        ) else {
            return Ok(json!({ "moved": false }));
        };
        let at = bookmark_at(cx, &op.root_path, name)?;
        if at.as_deref() == Some(to) {
            return Ok(json!({ "moved": true }));
        }
        if at.as_deref() != Some(from) || plan["parent_bookmark_commit"].as_str() != Some(from) {
            // Someone else moved it, or it is gone: it stays as they left it.
            return Ok(json!({ "moved": false }));
        }
        crate::chain::set_bookmark(cx, &op.root_path, name, to, false, locks)?;
        Ok(json!({ "moved": true }))
    }

    fn check(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
    ) -> Result<Option<Value>, Failure> {
        let plan = &op.plan;
        let (Some(name), Some(to)) = (plan["parent_bookmark"].as_str(), plan["to_commit"].as_str())
        else {
            return Ok(Some(json!({ "moved": false })));
        };
        Ok(
            (bookmark_at(cx, &op.root_path, name)?.as_deref() == Some(to))
                .then(|| json!({ "moved": true })),
        )
    }

    fn undo(
        &self,
        _: &Context<'_>,
        _: &OperationRow,
        _: &Value,
        _: &[RawFd],
    ) -> Result<(), Failure> {
        Err(Failure::failed(
            "forward_only",
            "a fold past its point only goes forward",
        ))
    }
}

/// Where a local bookmark points, or `None` if it is gone or in conflict.
fn bookmark_at(cx: &Context<'_>, root: &Path, name: &str) -> Result<Option<String>, Failure> {
    let out = update::read(
        cx,
        root,
        &[
            "bookmark",
            "list",
            "-T",
            r#"if(!remote, name ++ "\x1f" ++ if(normal_target, normal_target.commit_id(), "") ++ "\n")"#,
        ],
    )?;
    Ok(out
        .lines()
        .filter_map(|line| line.split_once('\u{1f}'))
        .find(|(found, _)| *found == name)
        .and_then(|(_, at)| (!at.is_empty()).then(|| at.to_string())))
}

/// Records a finished fold, in the transaction that marks the operation
/// done: the arrival, both threads, the parent's note, and the events.
fn record(tx: &Transaction<'_>, op: &OperationRow, now: i64) -> Result<(), Failure> {
    let plan = Plan::of(op)?;
    let extra = &op.plan;
    let arrival_id = extra["arrival_id"].as_str().unwrap_or_default();
    let parent_id = extra["parent_id"].as_str().unwrap_or_default();
    let child_slug = extra["child_slug"].as_str().unwrap_or_default();
    let proof: Value = tx
        .query_row(
            "SELECT result FROM operation_steps WHERE operation_id = ?1 AND kind = 'prove'",
            [&op.operation_id],
            |row| row.get::<_, Option<String>>(0),
        )
        .map_err(db("read the proof"))?
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null);
    let moved: bool = tx
        .query_row(
            "SELECT COALESCE(json_extract(result, '$.moved'), 0) FROM operation_steps
             WHERE operation_id = ?1 AND kind = 'bookmark'",
            [&op.operation_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("read the bookmark step"))?
        .unwrap_or(false);
    let proven = proof["proven"] == json!(true);
    tx.execute(
        "UPDATE base_updates SET state = ?1, saved_commit = ?2, recovery_path = ?3,
           changed_paths = ?4, conflicts = ?5, skipped_paths = ?6, ended_at = ?7
         WHERE update_id = ?8 AND state = 'updating'",
        params![
            if proven { "done" } else { "recovery" },
            proof["saved_commit"].as_str(),
            plan.recovery.to_string_lossy(),
            proof["changed"].to_string(),
            proof["conflicts"].to_string(),
            proof["skipped"].to_string(),
            now,
            plan.update_id
        ],
    )
    .map_err(db("record the parent's move"))?;
    let record = json!({
        "operation_id": op.operation_id,
        "parent_old_tip": plan.from_commit,
        "child_tip": plan.to_commit,
        "jj_operations": proof["jj_operations"],
    });
    let changed = tx
        .execute(
            "UPDATE arrivals SET state = 'arrived', fold_record = ?1, ended_at = ?2
             WHERE arrival_id = ?3 AND state = 'moving'",
            params![record.to_string(), now, arrival_id],
        )
        .map_err(db("record the fold"))?;
    if changed == 0 {
        return Ok(());
    }
    let how = update::record_how_files_moved(tx, op, now)?;
    tx.execute(
        "UPDATE threads SET lifecycle = 'arrived', arrived_how = 'folded', touched_at = ?1
         WHERE thread_id = ?2 AND lifecycle IN ('proposed','active')",
        params![now, op.thread_id],
    )
    .map_err(db("mark the helper folded"))?;
    tx.execute(
        "UPDATE threads SET tip_commit = ?1, tip_change = ?2, touched_at = ?3,
           bookmark_commit = CASE WHEN ?4 THEN ?1 ELSE bookmark_commit END
         WHERE thread_id = ?5",
        params![plan.to_commit, plan.to_change, now, moved, parent_id],
    )
    .map_err(db("record the parent's new tip"))?;
    // Its work arrived, so an update that waits for it has nothing to do.
    tx.execute(
        "DELETE FROM base_updates WHERE thread_id = ?1 AND state = 'waiting'",
        [&op.thread_id],
    )
    .map_err(db("drop the helper's waiting update"))?;
    // The helper's own children now sit on the parent's new tip, which
    // already holds what they sat on (`03-threads.md#closing-a-thread`).
    tx.execute(
        "UPDATE threads SET parent_id = ?1 WHERE parent_id = ?2",
        params![parent_id, op.thread_id],
    )
    .map_err(db("move the helper's children"))?;
    tx.execute(
        "DELETE FROM meta WHERE key = ?1",
        [format!("quiet.{parent_id}")],
    )
    .map_err(db("forget the folder's look"))?;

    let event = |thread: &str, kind: &str, level: &str, detail: Value| {
        record_event(
            tx,
            &Event {
                at: now,
                repo_id: Some(&op.repo_id),
                thread_id: Some(thread),
                actor: "kiki",
                kind,
                level,
                detail,
            },
        )
    };
    let list = |key: &str| -> Vec<String> {
        proof[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect()
    };
    let conflicts = list("conflicts");
    event(
        &op.thread_id,
        "folded",
        "silent",
        json!({
            "arrival_id": arrival_id,
            "into": parent_id,
            "parent_old_tip": plan.from_commit,
            "tip": plan.to_commit,
            "mode": how["mode"],
            "clone_ms": how["clone_ms"],
        }),
    )?;
    if !proven {
        event(
            parent_id,
            "recovery",
            "loud",
            json!({
                "update_id": plan.update_id,
                "failures": proof["failures"],
                "recovery_path": plan.recovery.to_string_lossy(),
            }),
        )?;
        crate::note::store(
            tx,
            parent_id,
            "recovery",
            &plan.update_id,
            &update::recovery_note(&plan, &proof),
            now,
        )?;
        return Ok(());
    }
    if !conflicts.is_empty() {
        event(
            parent_id,
            "conflicted",
            "loud",
            json!({ "update_id": plan.update_id, "to": plan.to_commit, "conflicts": conflicts }),
        )?;
    }
    update::keep_folder_as_trash(
        tx,
        &op.repo_id,
        parent_id,
        &plan.recovery,
        plan.trash_days,
        now,
    )?;
    let note_id = new_id();
    let mut text = format!(
        "[kiki note {note_id}] Your helper {child_slug} folded into this thread: {} revision(s). \
         Your finished tip is now {}, and your unfinished work sits on top of it.",
        extra["revisions"].as_u64().unwrap_or(0),
        crate::chain::short(&plan.to_commit)
    );
    let changed = list("changed");
    if !changed.is_empty() {
        text.push_str(&format!(
            " Files that changed here: {}.",
            changed.join(", ")
        ));
    }
    if !conflicts.is_empty() {
        text.push_str(&format!(
            " Your unfinished work now has conflicts in: {}. Fix them before you finish it.",
            conflicts.join(", ")
        ));
    }
    if conflicts.is_empty() {
        crate::note::store_with_id(tx, &note_id, parent_id, "folded", arrival_id, &text, now)?;
    } else {
        // A fold that leaves conflicts is told as after any update with
        // conflicts: an autonomous parent's turn goes on at `Stop`, or an
        // idle one is woken (`05-cascade.md#conflicts`).
        crate::note::store_with_id(
            tx,
            &note_id,
            parent_id,
            "conflict",
            &format!("fold:{arrival_id}"),
            &text,
            now,
        )?;
        crate::note::wake::conflict_in(tx, &note_id, now)?;
    }
    // If this was the last helper on its way, the parent is woken with the
    // news (reason 2 in `harness-adapter.md#starting-a-turn`).
    crate::note::children::settle(tx, parent_id, now)?;
    Ok(())
}

/// What [`fold`] did.
#[derive(Debug)]
pub enum Folded {
    /// The fold finished. The value says what happened.
    Done(Value),
    /// It waits, for this reason. Nothing moved.
    Waits(String),
    /// The arrival or its threads changed since it was read, so it must
    /// be judged again. Nothing moved.
    Changed,
}

/// Why the parent cannot take a fold now, if it cannot
/// (`07-publishing.md#folding-into-a-parent`).
fn parent_refuses(store: &Store, parent: &Thread) -> Result<Option<String>, Failure> {
    if parent.lifecycle != "active" {
        return Ok(Some(format!("{} is {}", parent.slug, parent.lifecycle)));
    }
    if let Some(why) = &parent.diverged {
        return Ok(Some(format!("{} is diverged ({why})", parent.slug)));
    }
    let update: Option<String> = store
        .reader()
        .query_row(
            "SELECT state FROM base_updates WHERE thread_id = ?1
               AND state IN ('updating','recovery')",
            [&parent.thread_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("read the parent's updates"))?;
    if let Some(state) = update {
        return Ok(Some(format!("{} is {state}", parent.slug)));
    }
    if parent.workspace.symlink_metadata().is_err() {
        return Ok(Some(format!("{} has no workspace", parent.slug)));
    }
    let busy: bool = store
        .reader()
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM operations WHERE thread_id = ?1
               AND state IN ('running','undoing','stuck'))",
            [&parent.thread_id],
            |row| row.get(0),
        )
        .map_err(db("look for a running operation"))?;
    if busy {
        return Ok(Some(format!(
            "another operation on {} has not ended",
            parent.slug
        )));
    }
    Ok(None)
}

/// Folds a `ready` arrival into its parent, at the parent's `moment`, if
/// everything still holds once both locks are taken. With `clean`, the
/// child is cleaned up right after, which ends its terminals.
pub fn fold(
    cx: &Context<'_>,
    store: &mut Store,
    arrival: &Arrival,
    moment: Option<Moment>,
    clean: bool,
) -> Result<Folded, Failure> {
    let Some(parent_id) = arrival.target_id.clone() else {
        return Ok(Folded::Waits("it goes to trunk".to_string()));
    };
    let (Some(child), Some(parent)) = (
        thread(store.reader(), &arrival.thread_id)?,
        thread(store.reader(), &parent_id)?,
    ) else {
        return Ok(Folded::Waits("a thread is gone".to_string()));
    };
    if let Some(why) = parent_refuses(store, &parent)? {
        return waits(store, arrival, why);
    }
    if let Verdict::Wait(why) = moment::check(cx, store, &parent_id, moment)? {
        return waits(
            store,
            arrival,
            format!("the fold waits for a safe moment of {}: {why}", parent.slug),
        );
    }
    let wait = match moment {
        Some(Moment::Sync | Moment::OwnerSync) => COMMAND_WAIT,
        _ => CATCH_UP_WAIT,
    };
    let mut held = Held::new(&cx.locks);
    for id in [&parent_id, &arrival.thread_id] {
        let depth = operations::depth(store, id)?;
        match held.thread(id, depth, wait) {
            Ok(()) => {}
            Err(Taken::Busy) => {
                return Ok(Folded::Waits("another kk holds a lock".to_string()));
            }
            Err(Taken::Failed(failure)) => return Err(failure),
        }
    }
    // Step 1 ends with a catch-up, and step 2 checks everything again.
    crate::catchup::look_again(cx, store, &child.repo_id)?;
    let (Some(arrival), Some(child), Some(parent)) = (
        super::load(store, &arrival.arrival_id)?,
        thread(store.reader(), &arrival.thread_id)?,
        thread(store.reader(), &parent_id)?,
    ) else {
        return Ok(Folded::Waits("a thread is gone".to_string()));
    };
    if arrival.state != "ready" || child.tip_commit.as_deref() != Some(arrival.tip.as_str()) {
        return Ok(Folded::Changed);
    }
    let parent_tip = parent
        .tip_commit
        .clone()
        .unwrap_or(parent.synced_base.clone());
    if child.synced_base != arrival.base || parent_tip != arrival.base {
        // The parent finished something new. The child's base update
        // must end before a new fold begins.
        return Ok(Folded::Changed);
    }
    if let Some(why) = parent_refuses(store, &parent)? {
        return waits(store, &arrival, why);
    }
    if let Verdict::Wait(why) = moment::check(cx, store, &parent_id, moment)? {
        return waits(
            store,
            &arrival,
            format!("the fold waits for a safe moment of {}: {why}", parent.slug),
        );
    }
    match held.repo(&child.repo_id, COMMAND_WAIT) {
        Ok(()) => {}
        Err(Taken::Busy) => return Ok(Folded::Waits("the repo lock is busy".into())),
        Err(Taken::Failed(failure)) => return Err(failure),
    }
    let guard = crate::thread::unsaved::guard(
        cx,
        store,
        &child.thread_id,
        crate::thread::unsaved::Action::Fold,
        &held.fds(),
    );
    let base = update::commit_of(cx, &child.root, &arrival.base);
    let tip = update::commit_of(cx, &child.root, &arrival.tip);
    let revisions = update::commits(
        cx,
        &child.root,
        &format!("{}..{}", arrival.base, arrival.tip),
    );
    held.release_repo();
    if let Err(failure) = guard {
        return waits(store, &arrival, failure.message);
    }
    let base_change = base?.map(|(_, change)| change).unwrap_or_default();
    let Some((_, tip_change)) = tip? else {
        return waits(store, &arrival, "its tip is gone from jj".to_string());
    };
    let revisions = revisions?.len();

    let now = cx.now();
    let trash_days = crate::config::Config::read()
        .map(|config| config.settings(Some(&child.root)).cleanup.trash_days)
        .unwrap_or(7);
    let update_id = new_id();
    let plan = json!({
        "update_id": update_id,
        "workspace": parent.workspace.to_string_lossy(),
        "workspace_name": parent.workspace_name,
        "recovery": cx.state_dir.join("recovery").join(new_id()).to_string_lossy(),
        "from_commit": arrival.base,
        "to_commit": arrival.tip,
        "to_change": tip_change,
        "base_change": base_change,
        "trash_days": trash_days,
        "arrival_id": arrival.arrival_id,
        "parent_id": parent.thread_id,
        "parent_slug": parent.slug,
        "child_slug": child.slug,
        "parent_bookmark": parent.bookmark,
        "parent_bookmark_commit": parent.bookmark_commit,
        "revisions": revisions,
    });
    let actor = crate::thread::create::caller_name();
    let operation_id = store.write(|tx| {
        let started = tx
            .execute(
                "UPDATE arrivals SET state = 'moving' WHERE arrival_id = ?1 AND state = 'ready'",
                [&arrival.arrival_id],
            )
            .map_err(db("start the fold"))?;
        if started == 0 {
            return Ok(None);
        }
        tx.execute(
            "INSERT INTO base_updates (update_id, thread_id, shape, from_commit, to_commit,
               state, started_at, created_at)
             VALUES (?1, ?2, 'move', ?3, ?4, 'updating', ?5, ?5)",
            params![update_id, parent.thread_id, arrival.base, arrival.tip, now],
        )
        .map_err(db("start the parent's move"))?;
        operations::begin(
            tx,
            &FOLD,
            &child.repo_id,
            &child.thread_id,
            &actor,
            &plan,
            now,
        )
        .map(Some)
    })?;
    let Some(operation_id) = operation_id else {
        return Ok(Folded::Waits("its arrival changed".into()));
    };
    let started = Instant::now();
    let outcome = loop {
        match operations::drive(cx, store, &operation_id, &mut held, Mode::Live)? {
            Outcome::Busy if started.elapsed() < Duration::from_secs(5) => {
                std::thread::sleep(Duration::from_millis(20));
            }
            outcome => break outcome,
        }
    };
    match outcome {
        Outcome::Done => {}
        Outcome::Undone => {
            let error: Option<String> = store
                .reader()
                .query_row(
                    "SELECT error FROM operations WHERE operation_id = ?1",
                    [&operation_id],
                    |row| row.get(0),
                )
                .map_err(db("read the fold's error"))?;
            return Ok(Folded::Waits(error.unwrap_or_default()));
        }
        Outcome::Waiting | Outcome::Busy => {
            return Ok(Folded::Waits(
                "the fold was cut short and waits for catch-up".into(),
            ));
        }
        Outcome::Stuck => {
            return Err(Failure::failed(
                "fold_stuck",
                format!("the fold of {} into {} is stuck", child.slug, parent.slug),
            )
            .with_next(format!("kk repair {}", parent.slug)));
        }
        Outcome::Failed(failure) => return Err(failure),
    }
    let mut answer = json!({
        "arrival_id": arrival.arrival_id,
        "thread": child.slug,
        "into": parent.slug,
        "tip": arrival.tip,
        "parent_old_tip": arrival.base,
        "revisions": revisions,
        "operation_id": operation_id,
    });
    if clean {
        let cleaned = clean_up(cx, store, &child.thread_id, &mut held)?;
        answer["trash_path"] = cleaned
            .as_ref()
            .map_or(Value::Null, |done| done["trash_path"].clone());
    }
    Ok(Folded::Done(answer))
}

/// Writes down why a ready fold waits, for `kk status`, and says so.
fn waits(store: &mut Store, arrival: &Arrival, why: String) -> Result<Folded, Failure> {
    let key = format!("fold_waits.{}", arrival.thread_id);
    if crate::store::meta(store.reader(), &key)?.as_deref() != Some(why.as_str()) {
        store.write(|tx| crate::store::set_meta(tx, &key, &why))?;
    }
    Ok(Folded::Waits(why))
}

/// Starts and runs the cleanup of every folded helper that still has its
/// folder, or only `only`. A helper whose parent is in `recovery` waits,
/// as the book's crash table says.
pub fn clean_up_folded(
    cx: &Context<'_>,
    store: &mut Store,
    only: Option<&str>,
) -> Result<(), Failure> {
    let ids: Vec<String> = {
        let mut statement = store
            .reader()
            .prepare(
                "SELECT thread_id FROM threads WHERE lifecycle = 'arrived'
                   AND arrived_how = 'folded' AND (?1 IS NULL OR thread_id = ?1)
                 ORDER BY created_at",
            )
            .map_err(db("list folded threads"))?;
        statement
            .query_map([only], |row| row.get(0))
            .map_err(db("list folded threads"))?
            .collect::<Result<_, _>>()
            .map_err(db("list folded threads"))?
    };
    for thread_id in ids {
        let depth = operations::depth(store, &thread_id)?;
        let mut held = Held::new(&cx.locks);
        if held.thread(&thread_id, depth, CATCH_UP_WAIT).is_err() {
            continue;
        }
        clean_up(cx, store, &thread_id, &mut held)?;
    }
    Ok(())
}

/// Cleans up a folded helper: its terminals end, its folder goes to the
/// trash, and its bookmark is deleted if it is still where kiki put it.
/// The caller holds the helper's lock. Returns the cleanup's plan, or
/// `None` if it did not run.
///
/// It starts from `active`, so that a late edit leaves the helper
/// `active` with that work, as `03-threads.md#cleanup-and-trash` asks,
/// rather than `arrived` with work that did not arrive.
fn clean_up(
    cx: &Context<'_>,
    store: &mut Store,
    thread_id: &str,
    held: &mut Held,
) -> Result<Option<Value>, Failure> {
    let Some(child) = thread(store.reader(), thread_id)? else {
        return Ok(None);
    };
    if child.lifecycle != "arrived" {
        return Ok(None);
    }
    // Ending its terminals would cut off a turn: wait until it ends.
    if crate::thread::view::in_a_turn(store.reader(), thread_id)? {
        return Ok(None);
    }
    let arrival: Option<(String, String, Option<String>)> = store
        .reader()
        .query_row(
            "SELECT arrival_id, tip, target_id FROM arrivals
             WHERE thread_id = ?1 AND state = 'arrived'
             ORDER BY ended_at DESC LIMIT 1",
            [thread_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(db("read the arrival"))?;
    let (arrival_id, tip, target) = arrival.unwrap_or((
        String::new(),
        child.tip_commit.clone().unwrap_or_default(),
        None,
    ));
    if let Some(target) = &target {
        let recovery: bool = store
            .reader()
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM base_updates WHERE thread_id = ?1
                   AND state = 'recovery')",
                [target],
                |row| row.get(0),
            )
            .map_err(db("read the parent's updates"))?;
        if recovery {
            return Ok(None);
        }
    }
    let settings = crate::config::Config::read()
        .map(|config| config.settings(Some(&child.root)))
        .map_err(|failure| failure.with_next("kk config show"))?;
    let trash_dir = settings.paths.trash_dir.clone();
    if child.workspace.symlink_metadata().is_ok()
        && cleanup::trash::check_same_disk(&child.workspace, &trash_dir).is_err()
    {
        return Ok(None);
    }
    let folder_missing = child.workspace.symlink_metadata().is_err();
    let covered = match folder_missing {
        true => Some(Covered::default()),
        false => covered(cx, store, &child, &tip, &arrival_id)?,
    };
    let Some(covered) = covered else {
        did_not_arrive(cx, store, &child, &tip, None, "arrived")?;
        return Ok(None);
    };
    let plan = cleanup::Plan {
        how: "arrived".to_string(),
        covered_head: covered.head,
        tip: Some(tip),
        kept: Vec::new(),
        unfinished: covered.unfinished,
        delete_bookmark: true,
        folder_missing,
        from: "active".to_string(),
    };
    start_cleanup(
        cx,
        store,
        &child,
        &plan,
        (&trash_dir, settings.cleanup.trash_days),
        "arrived",
        None,
        held,
    )
}

/// Keeps a root thread whose trunk gates passed, for you to land: its
/// revisions and bookmark stay, and it is cleaned up, as `kk close --keep`
/// does (`07-publishing.md#landing-on-trunk`). The arrival ends as
/// `returned`, with the reason `kept`, since the work has not landed.
pub fn keep_for_trunk(
    cx: &Context<'_>,
    store: &mut Store,
    arrival: &Arrival,
    thread: &Thread,
) -> Result<Option<Value>, Failure> {
    // Ending its terminals would cut off a turn: wait until it ends.
    if crate::thread::view::in_a_turn(store.reader(), &thread.thread_id)? {
        return Ok(None);
    }
    let settings = crate::config::Config::read()
        .map(|config| config.settings(Some(&thread.root)))
        .map_err(|failure| failure.with_next("kk config show"))?;
    let trash_dir = settings.paths.trash_dir.clone();
    if cleanup::trash::check_same_disk(&thread.workspace, &trash_dir).is_err() {
        return Ok(None);
    }
    let Some(covered) = covered(cx, store, thread, &arrival.tip, &arrival.arrival_id)? else {
        did_not_arrive(
            cx,
            store,
            thread,
            &arrival.tip,
            Some(&arrival.arrival_id),
            "proposed",
        )?;
        return Ok(None);
    };
    let kept = update::commits(
        cx,
        &thread.root,
        &format!("({}..{}) ~ empty()", arrival.base, arrival.tip),
    )?;
    let depth = operations::depth(store, &thread.thread_id)?;
    let mut held = Held::new(&cx.locks);
    if held
        .thread(&thread.thread_id, depth, CATCH_UP_WAIT)
        .is_err()
    {
        return Ok(None);
    }
    let plan = cleanup::Plan {
        how: "kept".to_string(),
        covered_head: covered.head,
        tip: Some(arrival.tip.clone()),
        kept,
        unfinished: covered.unfinished,
        delete_bookmark: false,
        folder_missing: false,
        from: "active".to_string(),
    };
    // Children sit on the kept work: they move off it first, and the
    // thread is `closing` until they have (`03-threads.md#closing-a-thread`).
    let children = cleanup::children::left(store.reader(), &thread.thread_id)?;
    if !children.is_empty() {
        let now = cx.now();
        let actor = crate::thread::create::caller_name();
        store.write(|tx| {
            tx.execute(
                "UPDATE arrivals SET state = 'returned', reason = 'kept', ended_at = ?1
                 WHERE arrival_id = ?2 AND state = 'ready'",
                params![now, arrival.arrival_id],
            )
            .map_err(db("end the arrival"))?;
            cleanup::children::begin(
                tx,
                &thread.thread_id,
                "proposed",
                &plan,
                &arrival.base,
                &actor,
                &children,
                now,
            )
        })?;
        return Ok(None);
    }
    start_cleanup(
        cx,
        store,
        thread,
        &plan,
        (&trash_dir, settings.cleanup.trash_days),
        "proposed",
        Some(&arrival.arrival_id),
        &mut held,
    )
}

/// What a cleanup after an arrival covers: the `@` it expects, and the
/// unfinished revisions that `kk close --unfinished` kept.
#[derive(Debug, Default)]
struct Covered {
    head: Option<String>,
    unfinished: Vec<Value>,
}

/// The `meta` key where a close with `--unfinished` keeps what it kept
/// for the arrival `arrival_id`, until the cleanup.
pub fn unfinished_key(arrival_id: &str) -> String {
    format!("arrive_unfinished.{arrival_id}")
}

/// Whether the work in the thread's folder is the work that arrived at
/// `tip`, and what the cleanup should expect if so.
///
/// Only the arrived tip, with an empty `@` on it, is covered. Unfinished
/// work that came after the close never arrives with that tip
/// (`07-publishing.md#proposed-work`), so it is not covered, and the
/// thread stays open with it. The one exception is the unfinished work
/// that `kk close --unfinished` chose to keep: the close recorded it.
///
/// Comparing with the head that catch-up last saw instead would take a
/// late edit, once jj saved it, for work that arrived.
fn covered(
    cx: &Context<'_>,
    store: &Store,
    thread: &Thread,
    tip: &str,
    arrival_id: &str,
) -> Result<Option<Covered>, Failure> {
    if let Some(text) = crate::store::meta(store.reader(), &unfinished_key(arrival_id))?
        && let Ok(kept) = serde_json::from_str::<Value>(&text)
    {
        return Ok(Some(Covered {
            head: kept["covered_head"].as_str().map(str::to_string),
            unfinished: kept["unfinished"].as_array().cloned().unwrap_or_default(),
        }));
    }
    let head = cleanup::head_of(cx, &thread.workspace, &[])?;
    let above = update::read(
        cx,
        &thread.workspace,
        &[
            "log",
            "--no-graph",
            "-r",
            &format!("({tip}..@) ~ empty()"),
            "-T",
            r#"commit_id ++ "\n""#,
        ],
    )?;
    Ok(above.trim().is_empty().then_some(Covered {
        head: Some(head),
        unfinished: Vec::new(),
    }))
}

/// The thread has work above the tip that arrived, so it is not cleaned
/// up. It is `active` again with that work, the owner hears of it, and
/// its agent gets a note (`03-threads.md#cleanup-and-trash`). For a trunk
/// thread, its arrival ends too: what passed the gates stays in jj.
fn did_not_arrive(
    cx: &Context<'_>,
    store: &mut Store,
    thread: &Thread,
    tip: &str,
    arrival_id: Option<&str>,
    was: &str,
) -> Result<(), Failure> {
    let now = cx.now();
    store.write(|tx| {
        let changed = tx
            .execute(
                "UPDATE threads SET lifecycle = 'active', arrived_how = NULL, touched_at = ?1
                 WHERE thread_id = ?2 AND lifecycle = ?3",
                params![now, thread.thread_id, was],
            )
            .map_err(db("make the thread active again"))?;
        if changed == 0 {
            return Ok(());
        }
        if let Some(arrival_id) = arrival_id {
            tx.execute(
                "UPDATE arrivals SET state = 'returned', ended_at = ?1,
                   reason = 'new unfinished work came after its tip'
                 WHERE arrival_id = ?2 AND state = 'ready'",
                params![now, arrival_id],
            )
            .map_err(db("end the arrival"))?;
        }
        let what = format!(
            "work above {} did not arrive with it, so the thread stays open",
            crate::chain::short(tip)
        );
        record_event(
            tx,
            &Event {
                at: now,
                repo_id: Some(&thread.repo_id),
                thread_id: Some(&thread.thread_id),
                actor: "kiki",
                kind: "cleanup_late_edit",
                level: "loud",
                detail: json!({ "what": what, "tip": tip }),
            },
        )?;
        let note_id = new_id();
        crate::note::store_with_id(
            tx,
            &note_id,
            &thread.thread_id,
            "returned",
            &format!("late:{tip}"),
            &format!(
                "[kiki note {note_id}] Your work up to {} arrived, but your newer unfinished \
                 work did not, so this thread stays open. Finish it with `kk done`, then \
                 close the thread again.",
                crate::chain::short(tip)
            ),
            now,
        )?;
        Ok(())
    })
}

/// Moves the thread from `was` to `active` and begins its cleanup in one
/// transaction, which also ends `arrival` as kept, if one is given. Then
/// it runs the cleanup.
#[allow(clippy::too_many_arguments)]
fn start_cleanup(
    cx: &Context<'_>,
    store: &mut Store,
    thread: &Thread,
    plan: &cleanup::Plan,
    (trash_dir, trash_days): (&PathBuf, u32),
    was: &str,
    arrival: Option<&str>,
    held: &mut Held,
) -> Result<Option<Value>, Failure> {
    let now = cx.now();
    let actor = crate::thread::create::caller_name();
    let began = store.write(|tx| {
        if let Some(arrival) = arrival {
            tx.execute(
                "UPDATE arrivals SET state = 'returned', reason = 'kept', ended_at = ?1
                 WHERE arrival_id = ?2 AND state = 'ready'",
                params![now, arrival],
            )
            .map_err(db("end the arrival"))?;
        }
        let changed = tx
            .execute(
                "UPDATE threads SET lifecycle = 'active' WHERE thread_id = ?1 AND lifecycle = ?2",
                params![thread.thread_id, was],
            )
            .map_err(db("start the cleanup"))?;
        if changed == 0 {
            return Err(Failure::new(4, "thread_changed", "the thread changed"));
        }
        cleanup::begin(
            tx,
            &thread.thread_id,
            &actor,
            plan,
            trash_dir,
            trash_days,
            now,
        )?
        .ok_or_else(|| Failure::new(4, "thread_changed", "the thread changed"))
    });
    let operation_id = match began {
        Ok(id) => id,
        Err(failure) if failure.reason == "thread_changed" => return Ok(None),
        Err(failure) => return Err(failure),
    };
    cleanup::drive(cx, store, &operation_id, held)?;
    let plan: Option<String> = store
        .reader()
        .query_row(
            "SELECT plan FROM operations WHERE operation_id = ?1 AND state = 'done'",
            [&operation_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("read the cleanup"))?;
    Ok(plan.and_then(|text| serde_json::from_str(&text).ok()))
}
