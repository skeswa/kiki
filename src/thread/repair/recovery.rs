//! The choices for a thread in `recovery`: a base update could not prove
//! that every edit was kept, so kiki holds more than one version of some
//! files. See `docs/reference/book/05-cascade.md#proving-nothing-was-lost`
//! and `docs/reference/book/03-threads.md#repair`.
//!
//! Like a teacher handed two copies of one essay, kiki does not pick. It
//! lists two kinds of choice:
//!
//! - `restore` puts the saved version of each file the proof failed on in
//!   a new revision on top of `@`. What `@` holds stays in the revision
//!   below, so nothing is discarded, and an agent may choose it.
//! - `keep-<commit>` uses one copy of the working revision and sets the
//!   others aside. Only the owner may choose it, because the other
//!   versions leave the folder and jj's visible history. They stay in a
//!   recovery folder for as long as trash does.
//!
//! The "copies" are the commits jj holds for `@`. After an update of a
//! stale folder there can be two: the clean one kiki stayed on, and the one
//! with the folder's edits. After any other update there is one: the
//! folder as it is.
//!
//! Each choice is one `repair` operation with four steps: `save`,
//! `check_still_true`, `apply`, and `prove`. The save copies the whole
//! folder to a new recovery folder first. The check then compares what the
//! person was shown with what is true now, and stops with exit code 4 if it
//! changed. Bringing a copy's edits into `@` uses `jj restore` for each
//! path, both paths of a rename included. Making the copy the working
//! revision instead was measured to write over a large file
//! (`journal/investigations/2026/2026-11-30-cascade-probe.md`).

use std::collections::{BTreeMap, BTreeSet};
use std::os::fd::RawFd;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};

use super::{Choice, Problem, close, db, view};
use crate::chain;
use crate::failure::Failure;
use crate::operations::locks::Held;
use crate::operations::{self, Context, OperationRow, Outcome, Step};
use crate::outside::OutsideError;
use crate::store::{Event, Store, new_id, record_event};
use crate::update::moment::{self, Verdict};
use crate::update::save::{copy_checked, copy_tree, list, private_folder, remove_folder};
use crate::update::{
    Entry, commit_at, commit_of, commits, commits_at, diff_paths, fileset, keep_folder_as_trash,
    read_json, tree, write_json,
};

/// What a thread in recovery holds right now.
#[derive(Debug, Clone)]
pub(super) struct Recovery {
    pub update_id: String,
    /// The update's recovery folder, with the saved files in `files/`.
    pub folder: PathBuf,
    /// The paths the proof failed on.
    pub failed: Vec<String>,
    /// Failures that name no one path, such as "jj made 2 copies".
    pub reasons: Vec<String>,
    /// The working revision's commit now.
    pub here: String,
    /// The other visible commits for `@`, sorted.
    pub copies: Vec<String>,
    /// What was shown, as one string: the copies, the failed paths, and a
    /// fingerprint of the folder. If any of them changes, so does the key.
    pub key: String,
}

/// Reads the recovery of `row`, or `None` if it is not in recovery or jj
/// no longer lists its workspace. It only reads: jj runs with
/// `--ignore-working-copy`, so looking changes nothing.
///
/// `listing` is true for `kk repair` with no thread, which only shows
/// things. It then reads jj at the operation that catch-up saved, so it
/// cannot join operation heads (`02-invariants.md#looking-changes-nothing`).
/// A repair that applies a choice holds the locks, and reads jj as it is.
pub(super) fn look(
    cx: &Context<'_>,
    conn: &Connection,
    row: &view::Row,
    listing: bool,
) -> Result<Option<Recovery>, Failure> {
    let found: Option<(String, Option<String>, String, String)> = conn
        .query_row(
            "SELECT u.update_id, u.recovery_path, r.root_path, r.repo_id
             FROM base_updates u JOIN threads t USING (thread_id) JOIN repos r USING (repo_id)
             WHERE u.thread_id = ?1 AND u.state = 'recovery'",
            [&row.thread_id],
            |found| Ok((found.get(0)?, found.get(1)?, found.get(2)?, found.get(3)?)),
        )
        .optional()
        .map_err(db("read the thread's update"))?;
    let Some((update_id, Some(folder), root, repo_id)) = found else {
        return Ok(None);
    };
    let op = if listing {
        match crate::catchup::seen_with(conn, &repo_id)?
            .op_heads
            .as_slice()
        {
            [op] => Some(op.clone()),
            _ => {
                return Err(Failure::outside(
                    "several_heads",
                    "jj has several operation heads right now; run kk repair again",
                ));
            }
        }
    } else {
        None
    };
    let op = op.as_deref();
    let (folder, root) = (PathBuf::from(folder), PathBuf::from(root));
    let proof = read_json(&folder.join("proof.json")).unwrap_or(Value::Null);
    let mut failed = BTreeSet::new();
    let mut reasons = Vec::new();
    for failure in proof["failures"].as_array().into_iter().flatten() {
        match failure["path"].as_str() {
            Some(path) if !path.is_empty() => {
                failed.insert(path.to_string());
            }
            _ => reasons.push(failure["why"].as_str().unwrap_or("?").to_string()),
        }
    }
    let at = format!("{}@", chain::quote(&row.workspace_name));
    let Some((here, change)) = commit_at(cx, &root, op, &at)? else {
        return Ok(None);
    };
    let mut copies = BTreeSet::new();
    let prepared = read_json(&folder.join("prepared.json")).unwrap_or(Value::Null);
    for copy in list(&prepared["copies"]) {
        if copy != here && visible_at(cx, &root, op, &copy)? {
            copies.insert(copy);
        }
    }
    copies.extend(commits_at(
        cx,
        &root,
        op,
        &format!("change_id({change}) ~ {here}"),
    )?);
    let copies: Vec<String> = copies.into_iter().collect();
    let failed: Vec<String> = failed.into_iter().collect();

    let mut hash = Sha1::new();
    for part in copies.iter().chain(["|".to_string()].iter()).chain(&failed) {
        hash.update(part.as_bytes());
        hash.update(b"\n");
    }
    hash.update(moment::fingerprint(&row.workspace).as_bytes());
    let digest: String = hash.finalize()[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok(Some(Recovery {
        key: format!("recovery:{update_id}:{digest}"),
        update_id,
        folder,
        failed,
        reasons,
        here,
        copies,
    }))
}

/// The problem and its choices, as `kk repair` lists them.
pub(super) fn problem(rec: &Recovery, row: &view::Row) -> Problem {
    let what = if rec.failed.is_empty() {
        format!(
            "recovery: an update could not prove that every edit was kept: {}",
            rec.reasons.join("; ")
        )
    } else {
        format!(
            "recovery: an update could not prove that {} {} kept",
            names(&rec.failed),
            if rec.failed.len() == 1 { "was" } else { "were" }
        )
    };
    let n = rec.failed.len();
    let mut choices = vec![Choice {
        name: "restore".to_string(),
        text: format!(
            "put the {n} saved file{} in a new revision",
            if n == 1 { "" } else { "s" }
        ),
        owner_only: false,
    }];
    let all: Vec<&String> = std::iter::once(&rec.here).chain(&rec.copies).collect();
    for copy in &all {
        let others: Vec<&str> = all
            .iter()
            .filter(|other| *other != copy)
            .map(|other| chain::short(other))
            .collect();
        let here = if **copy == rec.here {
            ", the folder as it is"
        } else {
            ""
        };
        let aside = if others.is_empty() {
            "the saved files stay in the recovery copy".to_string()
        } else {
            format!("set {} aside", others.join(" and "))
        };
        choices.push(Choice {
            name: format!("keep-{}", chain::short(copy)),
            text: format!("use copy {}{here}; {aside}", chain::short(copy)),
            owner_only: true,
        });
    }
    Problem {
        key: rec.key.clone(),
        kind: "recovery",
        thread_id: Some(row.thread_id.clone()),
        thread_name: Some(row.slug.clone()),
        what,
        choices,
        advice: vec![format!(
            "the saved files are in {}",
            rec.folder.join("files").display()
        )],
    }
}

/// What a choice name means: `restore`, `here` for the working revision as
/// it is, or the full commit of another copy.
fn target(rec: &Recovery, name: &str) -> Option<String> {
    if name == "restore" {
        return Some("restore".to_string());
    }
    let short = name.strip_prefix("keep-")?;
    if chain::short(&rec.here) == short {
        return Some("here".to_string());
    }
    rec.copies
        .iter()
        .find(|copy| chain::short(copy) == short)
        .cloned()
}

/// The longest a repair waits for a safe moment, by kiki's clock.
const MOMENT_WAIT_MS: i64 = 30_000;

/// How long it waits by the real clock at most. A test that never moves
/// its fake clock then fails slowly instead of hanging.
const SAFETY_NET: Duration = Duration::from_secs(30);

/// How often it looks again while it waits.
const POLL: Duration = Duration::from_millis(100);

/// Applies one recovery choice as a `repair` operation, and returns what
/// it did, in words.
pub(super) fn apply(
    cx: &Context<'_>,
    store: &mut Store,
    row: &view::Row,
    shown: &Problem,
    name: &str,
    actor: &str,
) -> Result<String, Failure> {
    let changed = || {
        Failure::new(
            4,
            "changed",
            "what kk repair showed is no longer true, so nothing was done",
        )
    };
    let rec = look(cx, store.reader(), row, false)?.ok_or_else(changed)?;
    let target = target(&rec, name).ok_or_else(changed)?;
    if rec.key != shown.key {
        return Err(changed());
    }
    let repo = close::repo_of(store, &row.repo_id)?;
    let trash_days = crate::config::Config::load()
        .map(|config| config.settings(Some(&repo.root_path)).cleanup.trash_days)
        .unwrap_or(7);
    let depth = operations::depth(store, &row.thread_id)?;
    let mut held = wait_for_moment(cx, store, row, depth)?;
    let now = cx.now();
    let save = cx.state_dir.join("recovery").join(new_id());
    let plan = json!({
        "problem": "recovery",
        "choice": name,
        "target": target,
        "key": shown.key,
        "update_id": rec.update_id,
        "recovery": rec.folder,
        "save": save,
        "workspace_name": row.workspace_name,
        "workspace_path": row.workspace,
        "trash_days": trash_days,
    });
    let operation_id = store.write(|tx| {
        let busy: bool = tx
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM operations WHERE thread_id = ?1
                   AND state IN ('running','undoing','stuck') AND kind <> 'check')",
                [&row.thread_id],
                |found| found.get(0),
            )
            .map_err(db("look for a running operation"))?;
        if busy {
            return Err(Failure::new(
                4,
                "operation_running",
                format!("another operation on {} has not ended", row.slug),
            ));
        }
        let id = operations::begin(
            tx,
            &super::REPAIR,
            &row.repo_id,
            &row.thread_id,
            actor,
            &plan,
            now,
        )?;
        super::repair_event(tx, &row.thread_id, &shown.key, name, actor, now)?;
        Ok(id)
    })?;
    let started = Instant::now();
    loop {
        match operations::drive(cx, store, &operation_id, &mut held, operations::Mode::Live)? {
            Outcome::Done => {
                let proof = step_result(store, &operation_id, "prove")?;
                return Ok(proof["message"].as_str().unwrap_or("done").to_string());
            }
            Outcome::Busy if started.elapsed() < operations::locks::COMMAND_WAIT => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Outcome::Failed(failure) => return Err(failure),
            Outcome::Undone => {
                let error = operation_error(store, &operation_id)?;
                if error.contains(NO_LONGER) {
                    return Err(changed());
                }
                return Err(Failure::failed(
                    "repair_failed",
                    format!("the repair was undone: {error}"),
                ));
            }
            _ => {
                return Err(Failure::failed(
                    "repair_failed",
                    format!(
                        "the repair did not finish: {}",
                        operation_error(store, &operation_id)?
                    ),
                ));
            }
        }
    }
}

/// Waits for a safe moment to change the thread's files, then takes its
/// lock and checks once more, as an update does
/// (`docs/reference/book/05-cascade.md#safe-moments`). It holds no lock
/// while it waits, so the agent's own hooks can run and end its turn.
///
/// It tells the clock that it waits, as `repair`, so a test can see it
/// wait before it ends the agent's turn.
fn wait_for_moment(
    cx: &Context<'_>,
    store: &mut Store,
    row: &view::Row,
    depth: usize,
) -> Result<Held, Failure> {
    let until = cx.now() + MOMENT_WAIT_MS;
    let started = Instant::now();
    let mut told = false;
    let result = loop {
        let why = match moment::check(cx, store, &row.thread_id, cx.moment())? {
            Verdict::Safe(_) => {
                let mut held = Held::new(&cx.locks);
                close::lock_thread(&mut held, &row.thread_id, depth)?;
                match moment::check(cx, store, &row.thread_id, cx.moment())? {
                    Verdict::Safe(_) => break Ok(held),
                    Verdict::Wait(why) => why,
                }
            }
            Verdict::Wait(why) => why,
        };
        if cx.now() >= until || started.elapsed() >= SAFETY_NET {
            break Err(Failure::new(
                4,
                "repair_waiting",
                format!(
                    "the repair of {} waits for a safe moment: {why}; nothing was done",
                    row.slug
                ),
            ));
        }
        if !told {
            cx.outside.clock.waiting("repair", Some(until));
            told = true;
        }
        std::thread::sleep(cx.outside.clock.recheck_every().unwrap_or(POLL).min(POLL));
    };
    if told {
        cx.outside.clock.waiting("repair", None);
    }
    result
}

/// The words in a step failure when what was shown changed.
const NO_LONGER: &str = "no longer true";

/// Whether an operation is a recovery choice.
pub(super) fn is_recovery(op: &OperationRow) -> bool {
    op.plan["problem"] == "recovery"
}

/// What every step reads from the operation's plan.
struct Plan {
    choice: String,
    target: String,
    key: String,
    update_id: String,
    /// The update's recovery folder.
    recovery: PathBuf,
    /// This repair's own recovery folder.
    save: PathBuf,
    workspace: PathBuf,
    workspace_name: String,
    trash_days: u32,
}

impl Plan {
    fn of(op: &OperationRow) -> Plan {
        let text = |key: &str| op.plan[key].as_str().unwrap_or_default().to_string();
        Plan {
            choice: text("choice"),
            target: text("target"),
            key: text("key"),
            update_id: text("update_id"),
            recovery: PathBuf::from(text("recovery")),
            save: PathBuf::from(text("save")),
            workspace: PathBuf::from(text("workspace_path")),
            workspace_name: text("workspace_name"),
            trash_days: op.plan["trash_days"].as_u64().unwrap_or(7) as u32,
        }
    }

    fn at(&self) -> String {
        format!("{}@", chain::quote(&self.workspace_name))
    }

    /// The commit a copy choice uses, or `None` for `restore` and `here`.
    fn copy(&self) -> Option<&str> {
        (self.target != "restore" && self.target != "here").then_some(self.target.as_str())
    }
}

/// Step 1: jj takes a snapshot of the folder, and kiki copies the whole
/// folder to this repair's own recovery folder, `files/`. If a crash comes
/// before the change begins, this copy is kept as trash.
pub(super) struct Save;

impl Step for Save {
    fn run(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
        locks: &[RawFd],
    ) -> Result<Value, Failure> {
        let plan = Plan::of(op);
        private_folder(&cx.state_dir.join("recovery"))?;
        private_folder(&plan.save)?;
        let files = plan.save.join("files");
        // A second try keeps the first save, as an update's does.
        if files.exists() {
            let mut n = 1;
            while plan.save.join(format!("earlier-{n}")).exists() {
                n += 1;
            }
            std::fs::rename(&files, plan.save.join(format!("earlier-{n}")))
                .map_err(|error| failed_at(&files, error))?;
        }
        // A stale folder cannot take a snapshot. Its files are still
        // copied below, which is the save that matters.
        let fresh = match cx.outside.jj.run(&plan.workspace, &["status"], locks) {
            Ok(_) => true,
            Err(OutsideError::Failed { stderr, .. }) if stderr.contains("stale") => false,
            Err(error) => return Err(error.into_failure("jj_failed")),
        };
        let (at, _) = commit_of(cx, &op.root_path, &plan.at())?.ok_or_else(no_workspace)?;
        match cx.outside.files.clone_folder(&plan.workspace, &files) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::Unsupported => {
                copy_tree(&plan.workspace, &files, true)?;
            }
            Err(error) => return Err(failed_at(&files, error)),
        }
        let saved = json!({ "at": at, "fresh": fresh });
        write_json(&plan.save.join("saved.json"), &saved)?;
        Ok(saved)
    }

    fn check(
        &self,
        _cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
    ) -> Result<Option<Value>, Failure> {
        Ok(read_json(&Plan::of(op).save.join("saved.json")))
    }

    /// The copy stays: it is a save, and saves are kept.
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

/// Step 2: what was shown is still true. The key covers the copies, the
/// failed paths, and the folder's files, so an edit since the list stops
/// the repair before anything changes.
pub(super) struct StillTrue;

impl Step for StillTrue {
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
        let plan = Plan::of(op);
        let store = Store::open(&cx.state_dir, cx.outside.stops.as_ref())?;
        let row = view::row(store.reader(), &op.thread_id)?.ok_or_else(no_workspace)?;
        let now = look(cx, store.reader(), &row, false)?;
        // The save's snapshot may give `@` a new commit, so the working
        // revision is matched by being `@`, and only the other copies by
        // their commits.
        let same = now.as_ref().is_some_and(|rec| {
            rec.key == plan.key
                && plan
                    .copy()
                    .is_none_or(|copy| rec.copies.iter().any(|c| c == copy))
        });
        if !same {
            return Err(Failure::new(
                4,
                "changed",
                format!("what kk repair showed is {NO_LONGER}, so nothing was done"),
            ));
        }
        Ok(json!({}))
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

/// Step 3: applies the choice. From here on, kiki only goes forward.
///
/// - `restore`: `jj new`, then each saved file goes into the folder, and
///   jj takes a snapshot, so the new revision holds them.
/// - a copy: `jj restore --from <copy> --into @` for each path where the
///   two differ.
///
/// Then each other copy is set aside: its files go to `set-aside/` in this
/// repair's recovery folder, and `jj abandon` hides it.
pub(super) struct Apply;

impl Step for Apply {
    /// What to change, worked out once, so a second try after a crash does
    /// the same: the paths, and the copies to set aside.
    fn before(&self, cx: &Context<'_>, op: &OperationRow) -> Result<Value, Failure> {
        let plan = Plan::of(op);
        let root = &op.root_path;
        let saved = read_json(&plan.save.join("saved.json")).unwrap_or(Value::Null);
        let (here, change) = commit_of(cx, root, &plan.at())?.ok_or_else(no_workspace)?;
        let paths: BTreeSet<String> = match plan.copy() {
            // Every path where `@` and the copy differ, so `@` ends up
            // holding what the copy holds. A rename gives both its paths.
            Some(copy) => diff_paths(cx, root, &here, copy)?,
            None if plan.target == "restore" => {
                let proof = read_json(&plan.recovery.join("proof.json")).unwrap_or(Value::Null);
                proof["failures"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|failure| failure["path"].as_str())
                    .filter(|path| !path.is_empty())
                    .map(str::to_string)
                    .collect()
            }
            None => BTreeSet::new(),
        };
        let mut aside: BTreeSet<String> =
            commits(cx, root, &format!("change_id({change}) ~ {here}"))?
                .into_iter()
                .collect();
        let prepared = read_json(&plan.recovery.join("prepared.json")).unwrap_or(Value::Null);
        for copy in list(&prepared["copies"]) {
            if copy != here && visible(cx, root, &copy)? {
                aside.insert(copy);
            }
        }
        Ok(json!({
            "paths": paths,
            "aside": aside,
            "saved_at": saved["at"],
        }))
    }

    fn run(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        before: &Value,
        locks: &[RawFd],
    ) -> Result<Value, Failure> {
        let plan = Plan::of(op);
        let root = &op.root_path;
        write_json(&plan.save.join("apply.json"), before)?;
        let paths = list(&before["paths"]);
        if plan.target == "restore" {
            restore_saved(cx, op, &plan, &paths, before, locks)?;
        } else if let Some(copy) = plan.copy()
            && !paths.is_empty()
            && !holds(cx, root, &plan.at(), copy, &paths)?
        {
            let sets: Vec<String> = paths.iter().map(|path| fileset(path)).collect();
            let mut args = vec!["restore", "--from", copy, "--into", "@"];
            args.extend(sets.iter().map(String::as_str));
            jj(cx, &plan.workspace, &args, locks)?;
        }
        for copy in list(&before["aside"]) {
            set_aside(cx, root, &plan.save, &copy, locks)?;
        }
        Ok(before.clone())
    }

    /// After a crash this step always runs again: each part skips what is
    /// already done.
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
        Err(Failure::failed(
            "cannot_undo",
            "once a repair changes files, it only goes forward",
        ))
    }
}

/// Step 4: proves the choice was applied and nothing was lost. Each copy
/// that was set aside is hidden, and its files are in `set-aside/`. Each
/// path holds what the choice put there. After `restore`, the revision
/// below `@` is the one the save recorded.
pub(super) struct Prove;

impl Step for Prove {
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
        let plan = Plan::of(op);
        let root = &op.root_path;
        let applied = read_json(&plan.save.join("apply.json")).ok_or_else(|| {
            Failure::failed(
                "not_proved",
                "the repair's record of what it changed is gone",
            )
        })?;
        let paths = list(&applied["paths"]);
        let mut failures = Vec::new();
        if !plan.save.join("files").is_dir() {
            failures.push("the save of the folder is missing".to_string());
        }
        for copy in list(&applied["aside"]) {
            if visible(cx, root, &copy)? {
                failures.push(format!("copy {} is still there", chain::short(&copy)));
            }
            if !plan
                .save
                .join("set-aside")
                .join(format!("{copy}.json"))
                .is_file()
            {
                failures.push(format!("copy {} was not kept", chain::short(&copy)));
            }
        }
        if plan.target == "restore" {
            let below = commit_of(cx, root, &format!("{}-", plan.at()))?.map(|(_, c)| c);
            let saved_at = applied["saved_at"].as_str().unwrap_or_default();
            let saved_change = commit_of(cx, root, saved_at)?.map(|(_, c)| c);
            if below.is_none() || below != saved_change {
                failures.push("the revision below the new one is not the saved one".to_string());
            }
            let source = Saved::of(&plan)?;
            for path in &paths {
                let want = source.entry(cx, root, path)?;
                if disk(&plan.workspace, path)? != want {
                    failures.push(format!("{path} is not the saved version"));
                }
            }
        } else if let Some(copy) = plan.copy() {
            let (ours, theirs) = (tree(cx, root, &plan.at())?, tree(cx, root, copy)?);
            for path in &paths {
                let want = theirs.get(path).cloned().unwrap_or(Entry::Missing);
                if ours.get(path).cloned().unwrap_or(Entry::Missing) != want {
                    failures.push(format!("{path} in @ is not the copy's version"));
                } else if want != Entry::Conflict && disk(&plan.workspace, path)? != want {
                    failures.push(format!("{path} on disk is not the copy's version"));
                }
            }
        }
        if !failures.is_empty() {
            return Err(Failure::failed(
                "not_proved",
                format!(
                    "the repair could not prove its result: {}",
                    failures.join("; ")
                ),
            ));
        }
        let paths: Vec<String> = paths.into_iter().collect();
        let (message, note) = words(&plan, &paths);
        Ok(json!({
            "proven": true,
            "paths": paths,
            "message": message,
            "note": note,
        }))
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

/// What the person and the agent are told, without the note's id.
fn words(plan: &Plan, paths: &[String]) -> (String, String) {
    let kept = plan.recovery.join("files");
    match (plan.target.as_str(), plan.copy()) {
        ("restore", _) => (
            format!(
                "a new revision holds the saved version of {}; the revision below holds the \
                 files as they were",
                names_or_none(paths)
            ),
            format!(
                "kk repair settled the recovery of this thread with `restore`. A new working \
                 revision holds the saved version of {}. The revision below it holds the files \
                 as they were before. Copies of these files read earlier are out of date.",
                names_or_none(paths)
            ),
        ),
        (_, Some(copy)) => (
            format!(
                "copy {} is in use; {} changed on disk",
                chain::short(copy),
                names_or_none(paths)
            ),
            format!(
                "kk repair settled the recovery of this thread with `{}`. These files changed \
                 on disk to the version in copy {}: {}. Copies of them read earlier are out of \
                 date.",
                plan.choice,
                chain::short(copy),
                names_or_none(paths)
            ),
        ),
        _ => (
            format!(
                "the files stay as they are; the saved versions are in {}",
                kept.display()
            ),
            format!(
                "kk repair settled the recovery of this thread with `{}`. The files stay as \
                 they are. The saved versions are kept in {}.",
                plan.choice,
                kept.display()
            ),
        ),
    }
}

/// Settles the update once the repair is done: it is `done`, both
/// recovery folders become trash entries, and the agent gets a note.
pub(super) fn finish(tx: &Transaction<'_>, op: &OperationRow, now: i64) -> Result<(), Failure> {
    let plan = Plan::of(op);
    let proof: Value = tx
        .query_row(
            "SELECT result FROM operation_steps WHERE operation_id = ?1 AND kind = 'prove'",
            [&op.operation_id],
            |row| row.get::<_, Option<String>>(0),
        )
        .map_err(db("read the repair's proof"))?
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null);
    tx.execute(
        "UPDATE base_updates SET state = 'done', ended_at = ?1
         WHERE update_id = ?2 AND state = 'recovery'",
        params![now, plan.update_id],
    )
    .map_err(db("settle the update"))?;
    // The repair changed the folder, so its quiet period starts again.
    tx.execute(
        "DELETE FROM meta WHERE key = ?1",
        [format!("quiet.{}", op.thread_id)],
    )
    .map_err(db("forget the folder's look"))?;
    for folder in [&plan.recovery, &plan.save] {
        keep_folder_as_trash(tx, &op.repo_id, &op.thread_id, folder, plan.trash_days, now)?;
    }
    let note_id = new_id();
    let id = &note_id[note_id.len().saturating_sub(4)..];
    crate::note::store_with_id(
        tx,
        &note_id,
        &op.thread_id,
        "update",
        &format!("repair:{}", plan.update_id),
        &format!(
            "[kiki note {id}] {}",
            proof["note"].as_str().unwrap_or_default()
        ),
        now,
    )?;
    record_event(
        tx,
        &Event {
            at: now,
            repo_id: Some(&op.repo_id),
            thread_id: Some(&op.thread_id),
            actor: &op.actor,
            kind: "recovery_settled",
            level: "silent",
            detail: json!({
                "update_id": plan.update_id,
                "choice": plan.choice,
                "paths": proof["paths"],
                "recovery_path": plan.recovery,
                "save_path": plan.save,
            }),
        },
    )?;
    Ok(())
}

/// Cut short before anything changed: the save is kept as trash, and the
/// thread stays in recovery.
pub(super) fn undone(tx: &Transaction<'_>, op: &OperationRow, now: i64) -> Result<(), Failure> {
    let plan = Plan::of(op);
    if plan.save.exists() {
        keep_folder_as_trash(
            tx,
            &op.repo_id,
            &op.thread_id,
            &plan.save,
            plan.trash_days,
            now,
        )?;
    }
    Ok(())
}

/// After a crash past the point, the change waits for a safe moment, as
/// an update's does.
pub(super) fn holds_back(
    cx: &Context<'_>,
    store: &mut Store,
    op: &OperationRow,
) -> Result<Option<String>, Failure> {
    match moment::check(cx, store, &op.thread_id, cx.moment())? {
        Verdict::Safe(_) => Ok(None),
        Verdict::Wait(why) => Ok(Some(why)),
    }
}

/// Makes the new revision and puts each saved file in it. Each part can
/// run again: a second `jj new` is skipped once `@` sits on the saved
/// revision, and copying a file twice gives the same file.
fn restore_saved(
    cx: &Context<'_>,
    op: &OperationRow,
    plan: &Plan,
    paths: &BTreeSet<String>,
    before: &Value,
    locks: &[RawFd],
) -> Result<(), Failure> {
    let root = &op.root_path;
    let saved_at = before["saved_at"].as_str().unwrap_or_default();
    let (_, saved_change) = commit_of(cx, root, saved_at)?.ok_or_else(no_workspace)?;
    let (_, now_change) = commit_of(cx, root, &plan.at())?.ok_or_else(no_workspace)?;
    if now_change == saved_change {
        jj(cx, &plan.workspace, &["new"], locks)?;
    } else {
        let below = commit_of(cx, root, &format!("{}-", plan.at()))?.map(|(_, c)| c);
        if below.as_deref() != Some(saved_change.as_str()) {
            return Err(Failure::failed(
                "changed",
                "the working revision moved since the repair's save",
            ));
        }
    }
    let source = Saved::of(plan)?;
    let mut from_jj = Vec::new();
    for path in paths {
        if source.in_copy(path) {
            put(&source.files.join(path), &plan.workspace.join(path))?;
        } else {
            from_jj.push(fileset(path));
        }
    }
    if !from_jj.is_empty() {
        let mut args = vec!["restore", "--from", source.commit.as_str(), "--into", "@"];
        args.extend(from_jj.iter().map(String::as_str));
        jj(cx, &plan.workspace, &args, locks)?;
    }
    // The snapshot puts the files in the new revision.
    jj(cx, &plan.workspace, &["status"], locks)?;
    Ok(())
}

/// Where the update's saved version of each file is: its copy in
/// `files/`, or jj's saved commit for a file the copy left out.
struct Saved {
    files: PathBuf,
    /// `None` means every file is in `files/`.
    copied: Option<BTreeSet<String>>,
    commit: String,
}

impl Saved {
    fn of(plan: &Plan) -> Result<Saved, Failure> {
        let saved = read_json(&plan.recovery.join("saved.json")).unwrap_or(Value::Null);
        let proof = read_json(&plan.recovery.join("proof.json")).unwrap_or(Value::Null);
        let copied = match (&saved["mode"], &saved["copied"]) {
            (mode, _) if mode == "swap" => None,
            (_, Value::Null) => None,
            (_, other) => Some(list(other)),
        };
        Ok(Saved {
            files: plan.recovery.join("files"),
            copied,
            commit: proof["saved_commit"]
                .as_str()
                .unwrap_or_default()
                .to_string(),
        })
    }

    fn in_copy(&self, path: &str) -> bool {
        self.copied.as_ref().is_none_or(|set| set.contains(path))
    }

    fn entry(&self, cx: &Context<'_>, root: &Path, path: &str) -> Result<Entry, Failure> {
        if self.in_copy(path) {
            return disk(&self.files, path);
        }
        Ok(tree(cx, root, &self.commit)?
            .remove(path)
            .unwrap_or(Entry::Missing))
    }
}

/// Makes `to` the same as `from`: the same file, link, or nothing.
fn put(from: &Path, to: &Path) -> Result<(), Failure> {
    let want = Entry::at(from).map_err(read_failed)?;
    if Entry::at(to).map_err(read_failed)? == want {
        return Ok(());
    }
    match std::fs::symlink_metadata(to) {
        Ok(meta) if meta.is_dir() => {
            std::fs::remove_dir_all(to).map_err(|error| failed_at(to, error))?
        }
        Ok(_) => std::fs::remove_file(to).map_err(|error| failed_at(to, error))?,
        Err(_) => {}
    }
    copy_checked(from, to)
}

/// Copies one copy's files to `set-aside/<commit>/` and writes what it
/// holds to `set-aside/<commit>.json`, then hides the copy with
/// `jj abandon`. jj keeps it in its operation log too, but the folder is
/// what the trash keeps for the owner to look at.
fn set_aside(
    cx: &Context<'_>,
    root: &Path,
    save: &Path,
    copy: &str,
    locks: &[RawFd],
) -> Result<(), Failure> {
    let record = save.join("set-aside").join(format!("{copy}.json"));
    if !record.is_file() {
        let dir = save.join("set-aside").join(copy);
        remove_folder(&dir)?;
        private_folder(&dir)?;
        let paths = diff_paths(cx, root, &format!("{copy}-"), copy)?;
        let files = tree(cx, root, copy)?;
        let mut entries = BTreeMap::new();
        for path in &paths {
            let entry = files.get(path).cloned().unwrap_or(Entry::Missing);
            let to = dir.join(path);
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent).map_err(|error| failed_at(parent, error))?;
            }
            match &entry {
                Entry::File { executable, .. } => {
                    std::fs::write(&to, show(cx, root, copy, path)?)
                        .map_err(|error| failed_at(&to, error))?;
                    if *executable {
                        std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o755))
                            .map_err(|error| failed_at(&to, error))?;
                    }
                }
                Entry::Link { .. } => {
                    let target = String::from_utf8_lossy(&show(cx, root, copy, path)?).into_owned();
                    std::os::unix::fs::symlink(target, &to)
                        .map_err(|error| failed_at(&to, error))?;
                }
                // jj shows a conflict with its markers, which hold every side.
                Entry::Conflict => {
                    std::fs::write(&to, show(cx, root, copy, path)?)
                        .map_err(|error| failed_at(&to, error))?;
                }
                Entry::Missing | Entry::Folder => {}
            }
            entries.insert(path.clone(), entry);
        }
        write_json(&record, &json!({ "commit": copy, "files": entries }))?;
    }
    if visible(cx, root, copy)? {
        jj(cx, root, &["--ignore-working-copy", "abandon", copy], locks)?;
    }
    Ok(())
}

/// Whether `at` holds what `copy` holds at each of `paths`.
fn holds(
    cx: &Context<'_>,
    root: &Path,
    at: &str,
    copy: &str,
    paths: &BTreeSet<String>,
) -> Result<bool, Failure> {
    let (ours, theirs) = (tree(cx, root, at)?, tree(cx, root, copy)?);
    Ok(paths.iter().all(|path| ours.get(path) == theirs.get(path)))
}

/// Whether jj still shows `commit`: it exists and was not abandoned.
fn visible(cx: &Context<'_>, root: &Path, commit: &str) -> Result<bool, Failure> {
    visible_at(cx, root, None, commit)
}

fn visible_at(
    cx: &Context<'_>,
    root: &Path,
    op: Option<&str>,
    commit: &str,
) -> Result<bool, Failure> {
    let out = crate::update::read_op(
        cx,
        root,
        op,
        &[
            "log",
            "--no-graph",
            "-r",
            &format!("present({commit})"),
            "-T",
            "hidden",
        ],
    )?;
    Ok(out.trim() == "false")
}

/// The bytes of one file in a commit.
fn show(cx: &Context<'_>, root: &Path, commit: &str, path: &str) -> Result<Vec<u8>, Failure> {
    cx.outside
        .jj
        .run(
            root,
            &[
                "--ignore-working-copy",
                "file",
                "show",
                "-r",
                commit,
                &fileset(path),
            ],
            &[],
        )
        .map(|out| out.stdout)
        .map_err(|error| error.into_failure("jj_failed"))
}

fn jj(cx: &Context<'_>, dir: &Path, args: &[&str], locks: &[RawFd]) -> Result<(), Failure> {
    crate::update::write(cx, dir, args, locks).map(|_| ())
}

fn disk(dir: &Path, path: &str) -> Result<Entry, Failure> {
    Entry::at(&dir.join(path)).map_err(read_failed)
}

fn step_result(store: &Store, operation_id: &str, kind: &str) -> Result<Value, Failure> {
    let text: Option<String> = store
        .reader()
        .query_row(
            "SELECT result FROM operation_steps WHERE operation_id = ?1 AND kind = ?2",
            params![operation_id, kind],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("read the repair's result"))?
        .flatten();
    Ok(text
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null))
}

fn operation_error(store: &Store, operation_id: &str) -> Result<String, Failure> {
    let error: Option<String> = store
        .reader()
        .query_row(
            "SELECT error FROM operations WHERE operation_id = ?1",
            [operation_id],
            |row| row.get(0),
        )
        .map_err(db("read the operation"))?;
    Ok(error.unwrap_or_default())
}

/// Up to five paths, then a count.
fn names(paths: &[String]) -> String {
    let mut text = paths.iter().take(5).cloned().collect::<Vec<_>>().join(", ");
    if paths.len() > 5 {
        text.push_str(&format!(", and {} more", paths.len() - 5));
    }
    text
}

fn names_or_none(paths: &[String]) -> String {
    if paths.is_empty() {
        "no file".to_string()
    } else {
        names(paths)
    }
}

fn no_workspace() -> Failure {
    Failure::failed("no_workspace", "jj does not list the thread's workspace")
}

fn failed_at(path: &Path, error: std::io::Error) -> Failure {
    Failure::failed(
        "save_failed",
        format!("could not write {}: {error}", path.display()),
    )
}

fn read_failed(problem: String) -> Failure {
    Failure::failed("read_failed", problem)
}
