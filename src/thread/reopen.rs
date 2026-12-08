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
//! | folded              | its parent's finished tip ([`folded_start`]) |
//! | landed              | today's trunk          |
//! | no changes          | its base               |
//! | unfinished work only| its base               |
//!
//! The `thread_reopened` event names the old revisions, including those
//! that a landing or a fold carried away. If a step fails before the agent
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

    crate::caller::require_owner_flag(over_limit, "--over-limit")?;
    crate::caller::require_descendant(store, &thread_id, "kk reopen")?;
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
    let trunk = || {
        seen.trunk
            .clone()
            .ok_or_else(|| Failure::new(4, "no_trunk", "kiki cannot read trunk in this repo"))
    };
    // `parent` is `Some` when the reopened thread gets a new parent:
    // `Some(None)` makes it a root thread.
    let (start, synced_base, parent) = match how.as_str() {
        "arrived" if row.arrived_how.as_deref() == Some("folded") => {
            folded_start(store.reader(), &thread_id, &trunk()?)?
        }
        "arrived" => {
            let trunk = trunk()?;
            (trunk.clone(), trunk, Some(None))
        }
        "kept" => match closed["tip"].as_str() {
            Some(tip) => (tip.to_string(), row.synced_base.clone(), None),
            None => (row.synced_base.clone(), row.synced_base.clone(), None),
        },
        _ => (row.synced_base.clone(), row.synced_base.clone(), None),
    };
    // The event list names the old revisions (`03-threads.md#reopening`).
    // For work that arrived, they are the ones its arrival carried, which
    // a landing or a fold put somewhere else.
    let old_revisions = match how.as_str() {
        "arrived" => arrived_revisions(cx, store.reader(), &repo.root_path, &thread_id)?,
        _ => Vec::new(),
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
        "over_limit": over_limit,
        "min_attempt": min_attempt,
        "trash_entry": entry.as_ref().map(|entry| &entry.entry_id),
        "old_kept": closed["kept"],
        "old_unfinished": closed["unfinished"],
        "old_revisions": old_revisions,
        "set_parent": parent.is_some(),
        "parent_id": parent.flatten(),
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
                    error.as_deref().unwrap_or("an unknown error"),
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
            return Err(super::launch::as_cap_refusal(failure, error.as_deref()));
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

/// Where a folded thread reopens: its parent's finished tip
/// (`03-threads.md#reopening`). Returns the start, the base, and the new
/// parent.
///
/// If the parent has closed too, kiki follows the thread that the parent
/// folded into. A kept parent gives its finished tip, as plain revisions
/// of a root thread, like detaching does. Any other closed parent gives
/// the trunk commit beneath it: today's `trunk` for one that landed.
fn folded_start(
    conn: &rusqlite::Connection,
    thread_id: &str,
    trunk: &str,
) -> Result<(String, String, Option<Option<String>>), Failure> {
    let mut target = fold_target(conn, thread_id)?;
    // A chain of folds is short; the limit only guards against a loop.
    for _ in 0..32 {
        let Some(id) = target else { break };
        let Some(parent) = parent_row(conn, &id)? else {
            break;
        };
        if !matches!(parent.lifecycle.as_str(), "closed" | "failed") {
            let tip = parent.tip_commit.unwrap_or(parent.synced_base);
            return Ok((tip.clone(), tip, Some(Some(id))));
        }
        match parent.arrived_how.as_deref() {
            Some("folded") => {
                target = fold_target(conn, &id)?;
                continue;
            }
            Some("landed") => {
                return Ok((trunk.to_string(), trunk.to_string(), Some(None)));
            }
            _ => {}
        }
        let beneath = trunk_beneath(conn, &id, trunk)?;
        return Ok(match (parent.how.as_deref(), parent.tip_commit) {
            (Some("kept"), Some(tip)) => (tip, beneath, Some(None)),
            _ => (beneath.clone(), beneath, Some(None)),
        });
    }
    Ok((trunk.to_string(), trunk.to_string(), Some(None)))
}

/// A parent's row, as [`folded_start`] reads it, with how its cleanup
/// closed it.
struct ParentRow {
    lifecycle: String,
    arrived_how: Option<String>,
    tip_commit: Option<String>,
    synced_base: String,
    how: Option<String>,
}

fn parent_row(conn: &rusqlite::Connection, thread_id: &str) -> Result<Option<ParentRow>, Failure> {
    conn.query_row(
        "SELECT t.lifecycle, t.arrived_how, t.tip_commit, t.synced_base,
           (SELECT json_extract(o.plan, '$.how') FROM operations o
             WHERE o.thread_id = t.thread_id AND o.kind = 'cleanup' AND o.state = 'done'
             ORDER BY o.operation_id DESC LIMIT 1)
         FROM threads t WHERE t.thread_id = ?1",
        [thread_id],
        |found| {
            Ok(ParentRow {
                lifecycle: found.get(0)?,
                arrived_how: found.get(1)?,
                tip_commit: found.get(2)?,
                synced_base: found.get(3)?,
                how: found.get(4)?,
            })
        },
    )
    .optional()
    .map_err(db("read the parent"))
}

/// The thread a folded thread's newest arrival went into.
fn fold_target(conn: &rusqlite::Connection, thread_id: &str) -> Result<Option<String>, Failure> {
    conn.query_row(
        "SELECT target_id FROM arrivals WHERE thread_id = ?1 AND state = 'arrived'
           AND target_id IS NOT NULL
         ORDER BY ended_at DESC, created_at DESC LIMIT 1",
        [thread_id],
        |found| found.get(0),
    )
    .optional()
    .map_err(db("read where the thread folded"))
}

/// The trunk commit beneath a thread: the base of the root thread under
/// it, or today's `trunk` if that root landed.
fn trunk_beneath(
    conn: &rusqlite::Connection,
    thread_id: &str,
    trunk: &str,
) -> Result<String, Failure> {
    let mut id = thread_id.to_string();
    for _ in 0..32 {
        let (parent, base, landed): (Option<String>, String, bool) = conn
            .query_row(
                "SELECT parent_id, synced_base, COALESCE(arrived_how = 'landed', 0)
                 FROM threads WHERE thread_id = ?1",
                [&id],
                |found| Ok((found.get(0)?, found.get(1)?, found.get(2)?)),
            )
            .map_err(db("read the thread beneath"))?;
        match parent {
            Some(parent) => id = parent,
            None if landed => return Ok(trunk.to_string()),
            None => return Ok(base),
        }
    }
    Ok(trunk.to_string())
}

/// The revisions that the thread's newest arrival carried, newest first:
/// those from its base up to its tip. Empty if jj no longer has them.
fn arrived_revisions(
    cx: &Context<'_>,
    conn: &rusqlite::Connection,
    root: &Path,
    thread_id: &str,
) -> Result<Vec<String>, Failure> {
    let found: Option<(String, Option<String>)> = conn
        .query_row(
            "SELECT tip, base FROM arrivals WHERE thread_id = ?1 AND state = 'arrived'
             ORDER BY ended_at DESC, created_at DESC LIMIT 1",
            [thread_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(db("read the thread's arrival"))?;
    let Some((tip, base)) = found else {
        return Ok(Vec::new());
    };
    let is_id = |text: &str| !text.is_empty() && text.chars().all(|c| c.is_ascii_hexdigit());
    if !is_id(&tip) {
        return Ok(Vec::new());
    }
    let revset = match base.filter(|base| is_id(base)) {
        Some(base) => format!("present({base})..present({tip})"),
        None => format!("present({tip})"),
    };
    crate::update::commits(cx, root, &revset)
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
                   synced_base = ?3, base_change = ?4, touched_at = ?5,
                   parent_id = CASE WHEN ?7 THEN ?8 ELSE parent_id END
                 WHERE thread_id = ?6 AND lifecycle = 'creating'",
                params![
                    made,
                    op.plan["bookmark_commit"].as_str(),
                    op.plan["synced_base"].as_str(),
                    op.plan["base_change"].as_str(),
                    now,
                    op.thread_id,
                    op.plan["set_parent"].as_bool().unwrap_or(false),
                    op.plan["parent_id"].as_str(),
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
                        "old_revisions": op.plan["old_revisions"],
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
