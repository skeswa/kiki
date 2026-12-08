//! Reopening a closed thread: `kk reopen`. See
//! `docs/reference/book/03-threads.md#reopening`.
//!
//! The thread keeps its `thread_id`. Kiki adds a new workspace at the old
//! path, copies ignored files such as `.env` back from the trash, and
//! resumes the same agent conversation. The steps, in the operations
//! journal, are those of creating a thread, plus one:
//!
//! 1. `add_workspace` at the place in the table below;
//! 2. `create_bookmark`, only if cleanup deleted it;
//! 3. `copy_ignored` from the newest trash entry, if it is still there.
//!    A file the new workspace has is never overwritten, and the entry
//!    stays in the trash;
//! 4. `start_agent`, which resumes the newest conversation;
//! 5. `session_started`, when the agent reports in.
//!
//! | How it closed       | Where it reopens       |
//! | ------------------- | ---------------------- |
//! | kept                | its finished tip       |
//! | its work arrived    | today's trunk          |
//! | no changes          | its base               |
//! | unfinished work only| its base               |
//!
//! Folded threads come with Stage 3. If a step fails before the agent
//! reports in, the thread is `closed` again. The new folder goes to the
//! trash only if it has no edits; otherwise it stays, and `kk repair`
//! lists it.

use std::os::fd::RawFd;
use std::path::{Path, PathBuf};

use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::{Value, json};

use super::create::{self, AddWorkspace, CreateBookmark, SessionStarted, StartAgent};
use super::{rex_server, view, which};
use crate::catchup;
use crate::cleanup::trash;
use crate::config::{self};
use crate::failure::Failure;
use crate::operations::locks::Held;
use crate::operations::{self, Context, Mode, OperationKind, OperationRow, Outcome, Point, Step};
use crate::store::{Event, Store, record_event};

/// The reopen operation.
pub struct Reopen;

pub static REOPEN: Reopen = Reopen;

const STEPS: &[&str] = &[
    "add_workspace",
    "create_bookmark",
    "copy_ignored",
    "start_agent",
    "session_started",
];

/// What `kk reopen` did.
#[derive(Debug, Clone)]
pub struct Reopened {
    pub thread_id: String,
    pub name: String,
    pub workspace: PathBuf,
    /// Where the new workspace starts.
    pub start: String,
    /// How the thread had closed.
    pub how: String,
    /// The old revision ids, for the record.
    pub kept: Vec<String>,
    pub unfinished: Vec<Value>,
    /// Ignored files copied back from the trash.
    pub copied: Vec<String>,
    pub warnings: Vec<String>,
}

/// Reopens a closed thread, as `kk reopen` does.
pub fn reopen(
    cx: &Context<'_>,
    store: &mut Store,
    cwd: &Path,
    word: &str,
    over_limit: bool,
) -> Result<Reopened, Failure> {
    let thread_id = which::one(store, Some(word), cwd, "kk reopen")?;
    let row = view::row(store.reader(), &thread_id)?
        .ok_or_else(|| Failure::new(2, "no_thread", format!("there is no thread {word}")))?;
    let repo = super::close::repo_of(store, &row.repo_id)?;
    let settings = config::Config::load()?.settings(Some(&repo.root_path));

    if let Some(agent) = std::env::var("KIKI_THREAD")
        .ok()
        .filter(|id| !id.is_empty())
    {
        if over_limit {
            return Err(Failure::new(
                3,
                "owner_only",
                "only the owner may pass --over-limit",
            ));
        }
        if !super::close::in_reach(store, &agent, &thread_id)? {
            return Err(Failure::new(
                3,
                "not_in_reach",
                format!(
                    "{} is not a thread that this agent, or one below it, created",
                    row.slug
                ),
            ));
        }
    }
    if row.lifecycle != "closed" {
        return Err(Failure::new(
            4,
            "not_closed",
            format!("{} is {}, not closed", row.slug, row.lifecycle),
        ));
    }
    create::check_cap(store, &repo, &settings, over_limit)?;
    if row.workspace.symlink_metadata().is_ok() {
        return Err(Failure::new(
            4,
            "path_taken",
            format!("something else is at {}", row.workspace.display()),
        )
        .with_next(format!("kk repair {}", row.slug)));
    }
    if create::workspace_names(cx, &repo.root_path)?.contains(&row.workspace_name) {
        return Err(Failure::new(
            4,
            "workspace_taken",
            format!("jj already has a workspace named {}", row.workspace_name),
        ));
    }

    // Where it reopens, from how cleanup closed it.
    let cleanup: Option<String> = store
        .reader()
        .query_row(
            "SELECT plan FROM operations WHERE thread_id = ?1 AND kind = 'cleanup'
               AND state = 'done' ORDER BY operation_id DESC LIMIT 1",
            [&thread_id],
            |found| found.get(0),
        )
        .optional()
        .map_err(db("read how the thread closed"))?;
    let closed: Value = cleanup
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null);
    let how = closed["how"].as_str().unwrap_or("no_changes").to_string();
    let seen = catchup::seen(store, &repo.repo_id)?;
    let Some(op) = seen.op_heads.first().cloned() else {
        return Err(Failure::new(
            4,
            "no_trunk",
            "kiki has not read this repo yet",
        ));
    };
    let (start, synced_base) = match how.as_str() {
        "arrived" => {
            let trunk = seen.trunk.clone().ok_or_else(|| {
                Failure::new(4, "no_trunk", "kiki cannot read trunk in this repo")
            })?;
            (trunk.clone(), trunk)
        }
        "kept" => match closed["tip"].as_str() {
            Some(tip) => (tip.to_string(), row.synced_base.clone()),
            None => (row.synced_base.clone(), row.synced_base.clone()),
        },
        _ => (row.synced_base.clone(), row.synced_base.clone()),
    };
    let base_change = create::change_of(cx, &repo.root_path, &op, &synced_base)?;
    // The start commit must still be there; jj names it or fails.
    create::change_of(cx, &repo.root_path, &op, &start).map_err(|_| {
        Failure::new(
            4,
            "start_missing",
            format!(
                "the commit {} that {} reopens at is gone",
                super::close::short(&start),
                row.slug
            ),
        )
    })?;

    if !cx.outside.harness(harness_kind(&row.harness)?).installed() {
        return Err(Failure::outside(
            "harness_missing",
            format!("{} is not installed", row.harness),
        ));
    }
    let server = rex_server::ensure(cx, store)?;
    let mut warnings = server.warnings.clone();
    drop(server);

    let entry = trash::newest_of(store.reader(), &thread_id)?;
    let now = cx.now();
    let min_attempt: i64 = store
        .reader()
        .query_row(
            "SELECT COALESCE(MAX(attempt), 0) + 1 FROM sessions WHERE thread_id = ?1",
            [&thread_id],
            |found| found.get(0),
        )
        .map_err(db("read the attempts"))?;
    let plan = json!({
        "name": row.slug,
        "how": how,
        "workspace_name": row.workspace_name,
        "workspace_path": row.workspace,
        "base_commit": start,
        "bookmark": if row.bookmark.is_none() { Some(&row.slug) } else { None },
        "bookmark_commit": start,
        "synced_base": synced_base,
        "base_change": base_change,
        "reason": "reopen",
        "deadline": now + create::REPORT_DEADLINE_MS,
        "min_attempt": min_attempt,
        "trash_entry": entry.as_ref().map(|entry| &entry.entry_id),
        "old_kept": closed["kept"],
        "old_unfinished": closed["unfinished"],
    });
    let actor = create::caller_name();
    // Hold the thread's lock while the operation is written, so it never
    // starts while another kk, such as a close, works on the thread. The
    // lock is let go before the wait for the agent: catch-up leaves the
    // operation alone until its deadline.
    let depth = operations::depth(store, &thread_id)?;
    let mut begin_lock = Held::new(&cx.locks);
    super::close::lock_thread(&mut begin_lock, &thread_id, depth)?;
    let operation_id = store.write(|tx| {
        let changed = tx.execute(
            "UPDATE threads SET lifecycle = 'creating', touched_at = ?1
             WHERE thread_id = ?2 AND lifecycle = 'closed'",
            params![now, thread_id],
        );
        match changed {
            Ok(1) => {}
            Ok(_) => {
                return Err(Failure::new(
                    4,
                    "thread_changed",
                    "the thread changed; try again",
                ));
            }
            Err(rusqlite::Error::SqliteFailure(error, _))
                if error.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                return Err(Failure::new(
                    4,
                    "name_taken",
                    format!("another open thread is named {}", row.slug),
                ));
            }
            Err(error) => return Err(db("reserve the name")(error)),
        }
        let taken: bool = tx
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM threads WHERE workspace_path = ?1
                   AND thread_id <> ?2 AND lifecycle NOT IN ('closed','failed'))",
                params![row.workspace.to_string_lossy(), thread_id],
                |found| found.get(0),
            )
            .map_err(db("check the path"))?;
        if taken {
            return Err(Failure::new(
                4,
                "path_taken",
                format!("another thread uses {}", row.workspace.display()),
            ));
        }
        let id = operations::begin(tx, &REOPEN, &row.repo_id, &thread_id, &actor, &plan, now)?;
        // Catch-up leaves it to this command until the agent's deadline.
        tx.execute(
            "UPDATE operations SET deadline = ?1 WHERE operation_id = ?2",
            params![now + create::REPORT_DEADLINE_MS, id],
        )
        .map_err(db("set the operation's deadline"))?;
        Ok(id)
    })?;
    drop(begin_lock);

    let outcome = drive(cx, store, &operation_id)?;
    let (error, copied) = result(store, &operation_id)?;
    match outcome {
        Outcome::Done => {}
        Outcome::Failed(failure) => return Err(failure),
        Outcome::Waiting | Outcome::Busy => {
            return Err(Failure::new(
                6,
                "repo_lock_busy",
                "another kk kept the repo lock for too long; catch-up finishes this reopen",
            ));
        }
        Outcome::Undone | Outcome::Stuck => {
            let left = row.workspace.symlink_metadata().is_ok();
            let mut failure = Failure::failed(
                "reopen_failed",
                format!(
                    "{} was not reopened, and is closed: {}{}",
                    row.slug,
                    error.unwrap_or_else(|| "an unknown error".to_string()),
                    if left {
                        ". The new folder had edits, so it was kept"
                    } else {
                        ""
                    }
                ),
            );
            if left {
                failure = failure.with_next(format!("kk repair {}", row.slug));
            }
            return Err(failure);
        }
    }
    let unfinished: Vec<Value> = closed["unfinished"].as_array().cloned().unwrap_or_default();
    if let Some(newest) = unfinished.first().and_then(|rev| rev["commit"].as_str()) {
        warnings.push(format!(
            "close kept unfinished work in {}; bring it back in the thread's folder with: jj restore --from {}",
            super::close::short(newest),
            newest
        ));
    }
    Ok(Reopened {
        thread_id,
        name: row.slug.clone(),
        workspace: row.workspace.clone(),
        start,
        how,
        kept: closed["kept"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|c| c.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
        unfinished,
        copied,
        warnings,
    })
}

fn harness_kind(name: &str) -> Result<crate::outside::HarnessKind, Failure> {
    crate::outside::HarnessKind::parse(name)
        .ok_or_else(|| Failure::failed("bad_harness", format!("there is no harness {name}")))
}

/// Runs the operation until it ends, trying again while the repo lock is
/// busy. Like creating, it holds no thread lock while it waits for the
/// agent: catch-up leaves the operation alone until its deadline.
fn drive(cx: &Context<'_>, store: &mut Store, operation_id: &str) -> Result<Outcome, Failure> {
    let started = std::time::Instant::now();
    loop {
        let mut held = Held::new(&cx.locks);
        match operations::drive(cx, store, operation_id, &mut held, Mode::Live)? {
            Outcome::Busy if started.elapsed() < operations::locks::COMMAND_WAIT => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            outcome => return Ok(outcome),
        }
    }
}

/// The operation's error, and the files `copy_ignored` brought back.
fn result(store: &Store, operation_id: &str) -> Result<(Option<String>, Vec<String>), Failure> {
    let error: Option<String> = store
        .reader()
        .query_row(
            "SELECT error FROM operations WHERE operation_id = ?1",
            [operation_id],
            |found| found.get(0),
        )
        .map_err(db("read the operation"))?;
    let copied: Option<String> = store
        .reader()
        .query_row(
            "SELECT result FROM operation_steps WHERE operation_id = ?1 AND kind = 'copy_ignored'",
            [operation_id],
            |found| found.get(0),
        )
        .optional()
        .map_err(db("read the operation"))?
        .flatten();
    let copied: Value = copied
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null);
    Ok((
        error,
        copied["copied"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|p| p.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
    ))
}

impl OperationKind for Reopen {
    fn name(&self) -> &'static str {
        "reopen"
    }

    fn steps(&self) -> &'static [&'static str] {
        STEPS
    }

    /// Undone until the session-start hook has reported in, as creating is.
    fn point(&self) -> Point {
        Point::StepDone("session_started")
    }

    fn step(&self, name: &str) -> Option<&'static dyn Step> {
        match name {
            "add_workspace" => Some(&AddWorkspace),
            "create_bookmark" => Some(&ReopenBookmark),
            "copy_ignored" => Some(&CopyIgnored),
            "start_agent" => Some(&StartAgent),
            "session_started" => Some(&SessionStarted),
            _ => None,
        }
    }

    /// The thread is `active` again, at its new start.
    fn finish(&self, tx: &Transaction<'_>, op: &OperationRow, now: i64) -> Result<(), Failure> {
        let made: Option<String> = tx
            .query_row(
                "SELECT json_extract(result, '$.bookmark') FROM operation_steps
                 WHERE operation_id = ?1 AND kind = 'create_bookmark'",
                [&op.operation_id],
                |found| found.get(0),
            )
            .optional()
            .map_err(db("read the bookmark step"))?
            .flatten();
        let changed = tx
            .execute(
                "UPDATE threads SET lifecycle = 'active', arrived_how = NULL, closed_at = NULL,
                   bookmark = COALESCE(?1, bookmark),
                   bookmark_commit = CASE WHEN ?1 IS NULL THEN bookmark_commit ELSE ?2 END,
                   synced_base = ?3, base_change = ?4, touched_at = ?5
                 WHERE thread_id = ?6 AND lifecycle = 'creating'",
                params![
                    made,
                    op.plan["bookmark_commit"].as_str(),
                    op.plan["synced_base"].as_str(),
                    op.plan["base_change"].as_str(),
                    now,
                    op.thread_id
                ],
            )
            .map_err(db("make the thread active"))?;
        if changed == 1 {
            record_event(
                tx,
                &Event {
                    at: now,
                    repo_id: Some(&op.repo_id),
                    thread_id: Some(&op.thread_id),
                    actor: &op.actor,
                    kind: "thread_reopened",
                    level: "silent",
                    detail: json!({
                        "how": op.plan["how"],
                        "start": op.plan["base_commit"],
                        "old_kept": op.plan["old_kept"],
                        "old_unfinished": op.plan["old_unfinished"],
                    }),
                },
            )?;
        }
        Ok(())
    }

    /// The thread is `closed` again.
    fn undone(&self, tx: &Transaction<'_>, op: &OperationRow, now: i64) -> Result<(), Failure> {
        let changed = tx
            .execute(
                "UPDATE threads SET lifecycle = 'closed', touched_at = ?1
                 WHERE thread_id = ?2 AND lifecycle = 'creating'",
                params![now, op.thread_id],
            )
            .map_err(db("close the thread again"))?;
        if changed == 1 {
            let error: Option<String> = tx
                .query_row(
                    "SELECT error FROM operations WHERE operation_id = ?1",
                    [&op.operation_id],
                    |found| found.get(0),
                )
                .map_err(db("read the operation's error"))?;
            let left = Path::new(op.plan["workspace_path"].as_str().unwrap_or_default())
                .symlink_metadata()
                .is_ok();
            record_event(
                tx,
                &Event {
                    at: now,
                    repo_id: Some(&op.repo_id),
                    thread_id: Some(&op.thread_id),
                    actor: "kiki",
                    kind: "reopen_failed",
                    level: "silent",
                    detail: json!({ "error": error, "left_folder": left }),
                },
            )?;
        }
        Ok(())
    }
}

/// Step 2: the bookmark again, at the start, only if cleanup deleted it.
/// A kept thread still has its own, which stays as it is.
struct ReopenBookmark;

impl Step for ReopenBookmark {
    fn before(&self, cx: &Context<'_>, op: &OperationRow) -> Result<Value, Failure> {
        CreateBookmark.before(cx, op)
    }

    fn run(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        before: &Value,
        locks: &[RawFd],
    ) -> Result<Value, Failure> {
        if op.plan["bookmark"].is_null() {
            return Ok(json!({ "bookmark": null, "kept": true }));
        }
        CreateBookmark.run(cx, op, before, locks)
    }

    fn check(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        before: &Value,
    ) -> Result<Option<Value>, Failure> {
        if op.plan["bookmark"].is_null() {
            return Ok(Some(json!({ "bookmark": null, "kept": true })));
        }
        CreateBookmark.check(cx, op, before)
    }

    fn undo(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        before: &Value,
        locks: &[RawFd],
    ) -> Result<(), Failure> {
        if op.plan["bookmark"].is_null() {
            return Ok(());
        }
        CreateBookmark.undo(cx, op, before, locks)
    }
}

/// Step 3: copies ignored files back from the trash. It never overwrites,
/// so running it again changes nothing.
struct CopyIgnored;

impl Step for CopyIgnored {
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
        let Some(entry_id) = op.plan["trash_entry"].as_str() else {
            return Ok(json!({ "copied": [] }));
        };
        let store = Store::open(&cx.state_dir, cx.outside.stops.as_ref())?;
        let entry = trash::entries(store.reader(), None)?
            .into_iter()
            .find(|entry| entry.entry_id == entry_id && entry.state == "held");
        let Some(entry) = entry else {
            return Ok(json!({ "copied": [], "entry_gone": true }));
        };
        let folder = PathBuf::from(op.plan["workspace_path"].as_str().unwrap_or_default());
        let copied = trash::copy_ignored(&entry, &folder)?;
        Ok(json!({ "copied": copied, "entry_id": entry_id }))
    }

    fn check(
        &self,
        _cx: &Context<'_>,
        _op: &OperationRow,
        _before: &Value,
    ) -> Result<Option<Value>, Failure> {
        Ok(None)
    }

    /// The copies are ignored files, so they leave with the folder.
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

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
