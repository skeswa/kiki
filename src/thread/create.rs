//! Creating a thread: `kk new`. See
//! `docs/reference/book/03-threads.md#creating-a-thread`.
//!
//! Kiki first checks everything it can without changing anything: the
//! name, the bookmark, the agent cap, the base, the harness, the account,
//! and Rex. Then it writes the thread row, in state `creating`, together
//! with a `create` operation in the journal. The operation's steps are:
//!
//! 1. `add_workspace`: `jj workspace add` at the base.
//! 2. `create_bookmark`: the thread's bookmark, only if the name is free.
//! 3. `start_agent`: a Rex session whose terminal runs `kk launch`
//!    ([`super::launch`]).
//! 4. `session_started`: wait until the harness's session-start hook
//!    reports in.
//!
//! Once step 4 is done, kiki only goes forward and the thread is `active`.
//! Before that, an error, a crash, or no report within 60 seconds undoes
//! the steps, newest first, and the thread is `failed`
//! (`docs/reference/book/13-architecture/op-log-watcher.md#finishing-interrupted-work`).
//!
//! `kk new` holds no thread lock while it waits, because `kk launch` needs
//! that lock to claim its attempt. The operation's deadline keeps
//! catch-up away instead: until it passes, catch-up leaves the operation
//! to `kk new`.
//!
//! Only root threads, on trunk, are built. A thread on another thread
//! comes with Stage 2 (`docs/reference/book/15-build-sequencing.md`).

use std::os::fd::RawFd;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::{Value, json};

use super::{accounts, launch, rex_server, view, which};
use crate::caller;
use crate::catchup::{self, Repo};
use crate::config::{self, Mode, Settings};
use crate::failure::Failure;
use crate::operations::locks::{COMMAND_WAIT, Held};
use crate::operations::steps::ForgetWorkspace;
use crate::operations::{
    self, Context, Mode as Drive, OperationKind, OperationRow, Outcome, Point, Step,
};
use crate::outside::harness::{HarnessKind, Permissions};
use crate::outside::processes::Signal;
use crate::outside::{Liveness, ProcessId};
use crate::store::{Event, Store, new_id, record_event};

/// How long a new agent has to report in, from the moment the operation
/// is written (`03-threads.md#creating-a-thread`).
pub const REPORT_DEADLINE_MS: i64 = 60_000;

/// How often a waiting `kk new` looks again.
const POLL: Duration = Duration::from_millis(5);

/// How long kiki waits after asking Rex to close a terminal, and again
/// after each signal (`terminal-runtime.md#ending-a-terminal`).
const END_WAIT: Duration = Duration::from_secs(5);

/// What `kk new` was asked for.
#[derive(Debug, Clone, Default)]
pub struct Request {
    pub name: Option<String>,
    pub prompt: Option<String>,
    /// `trunk`, a thread, or `None` for the default.
    pub base: Option<String>,
    pub pin: bool,
    pub harness: Option<String>,
    pub account: Option<String>,
    pub mode: Option<String>,
    pub permissions: Option<String>,
    pub over_limit: bool,
}

/// What `kk new` made.
#[derive(Debug, Clone)]
pub struct Created {
    pub thread_id: String,
    pub repo: Repo,
    /// Problems that did not stop it, such as a Rex warning.
    pub warnings: Vec<String>,
}

/// Creates a thread and starts its agent, as `kk new` does. `cwd` is the
/// folder the command ran in.
pub fn create(
    cx: &Context<'_>,
    store: &mut Store,
    cwd: &Path,
    request: &Request,
) -> Result<Created, Failure> {
    let agent = caller::is_agent();
    if agent {
        check_agent(store, request)?;
    }
    let repo = which::current_repo(store, cwd)?.ok_or_else(|| {
        Failure::new(
            2,
            "not_in_repo",
            format!("{} is in no repo that kiki manages", cwd.display()),
        )
        .with_next("kk init")
    })?;
    check_base(store, cwd, request)?;
    let settings = config::Config::load()?.settings(Some(&repo.root_path));

    let harness = match &request.harness {
        Some(name) => HarnessKind::parse(name)
            .ok_or_else(|| Failure::new(2, "bad_harness", format!("there is no harness {name}")))?,
        None => settings.defaults.harness,
    };
    let mode = match request.mode.as_deref() {
        None => settings.defaults.mode,
        Some("autonomous") => Mode::Autonomous,
        Some("guarded") => Mode::Guarded,
        Some(other) => {
            return Err(Failure::new(
                2,
                "bad_mode",
                format!("there is no mode {other}"),
            ));
        }
    };
    let permissions = match &request.permissions {
        None => settings.defaults.permissions_for(mode),
        Some(name) => Permissions::parse(name).ok_or_else(|| {
            Failure::new(
                2,
                "bad_permissions",
                format!("there is no permission setting {name}"),
            )
        })?,
    };

    let name = match &request.name {
        Some(name) => {
            check_name(name)?;
            name.clone()
        }
        None => unnamed(store, &repo)?,
    };
    check_name_free(cx, store, &repo, &name)?;
    check_cap(store, &repo, &settings, request.over_limit)?;

    // The base: trunk, as catch-up last saw it.
    let seen = catchup::seen(store, &repo.repo_id)?;
    let (Some(base), Some(op)) = (seen.trunk.clone(), seen.op_heads.first().cloned()) else {
        return Err(Failure::new(
            4,
            "no_trunk",
            format!(
                "kiki cannot read trunk in {}; check that `jj log -r 'trunk()'` shows a commit",
                repo.root_path.display()
            ),
        ));
    };
    let base_change = change_of(cx, &repo.root_path, &op, &base)?;

    // Outside programs, before anything is made: the harness, an account
    // that is signed in, and the Rex server.
    if !cx.outside.harness(harness).installed() {
        return Err(Failure::outside(
            "harness_missing",
            format!("{} is not installed", harness.as_str()),
        ));
    }
    accounts::choose(
        cx,
        store.reader(),
        &settings,
        harness,
        None,
        request.account.as_deref(),
    )?;
    let server = rex_server::ensure(cx, store)?;
    let warnings = server.warnings.clone();
    drop(server);

    let (workspace_name, workspace) = free_folder(cx, store, &repo, &settings, &name)?;

    // Write the row and the operation together.
    let now = cx.now();
    let thread_id = new_id();
    let actor = caller_name();
    let plan = json!({
        "name": name,
        "workspace_name": workspace_name,
        "workspace_path": workspace,
        "bookmark": name,
        "bookmark_commit": base,
        "base_commit": base,
        "account": request.account,
        "deadline": now + REPORT_DEADLINE_MS,
    });
    let operation_id = store.write(|tx| {
        let inserted = tx.execute(
            "INSERT INTO threads (thread_id, repo_id, slug, lifecycle, created_by, mode,
               permissions, harness, pinned, workspace_name, workspace_path, bookmark,
               synced_base, base_change, touched_at, created_at)
             VALUES (?1, ?2, ?3, 'creating', ?4, ?5, ?6, ?7, ?8, ?9, ?10, NULL, ?11, ?12,
               ?13, ?13)",
            params![
                thread_id,
                repo.repo_id,
                name,
                if agent {
                    std::env::var("KIKI_THREAD").ok()
                } else {
                    None
                },
                mode.as_str(),
                permissions.as_str(),
                harness.as_str(),
                request.pin,
                workspace_name,
                workspace.to_string_lossy(),
                base,
                base_change,
                now
            ],
        );
        match inserted {
            Ok(_) => {}
            Err(rusqlite::Error::SqliteFailure(error, _))
                if error.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                return Err(name_taken(&name));
            }
            Err(error) => return Err(db("write the thread")(error)),
        }
        if let Some(prompt) = &request.prompt {
            let note_id = new_id();
            tx.execute(
                "INSERT INTO notes (note_id, thread_id, kind, text, cause, created_at)
                 VALUES (?1, ?2, 'prompt', ?3, ?1, ?4)",
                params![note_id, thread_id, prompt, now],
            )
            .map_err(db("save the first prompt"))?;
        }
        let operation_id =
            operations::begin(tx, &CREATE, &repo.repo_id, &thread_id, &actor, &plan, now)?;
        tx.execute(
            "UPDATE operations SET deadline = ?1 WHERE operation_id = ?2",
            params![now + REPORT_DEADLINE_MS, operation_id],
        )
        .map_err(db("set the operation's deadline"))?;
        Ok(operation_id)
    })?;

    match drive(cx, store, &operation_id)? {
        Outcome::Done => Ok(Created {
            thread_id,
            repo,
            warnings,
        }),
        Outcome::Undone | Outcome::Stuck => {
            let error: Option<String> = store
                .reader()
                .query_row(
                    "SELECT error FROM operations WHERE operation_id = ?1",
                    [&operation_id],
                    |row| row.get(0),
                )
                .map_err(db("read why creating failed"))?;
            Err(Failure::failed(
                "create_failed",
                format!(
                    "{name} was not created: {}",
                    error.unwrap_or_else(|| "an unknown error".to_string())
                ),
            )
            .with_next(format!("kk status {thread_id}")))
        }
        Outcome::Failed(failure) => Err(failure),
        Outcome::Waiting | Outcome::Busy => Err(Failure::new(
            6,
            "repo_lock_busy",
            "another kk kept the repo lock for too long; catch-up finishes this thread",
        )),
    }
}

/// Runs the operation until it ends, trying again while the repo lock is
/// busy, for up to [`COMMAND_WAIT`].
fn drive(cx: &Context<'_>, store: &mut Store, operation_id: &str) -> Result<Outcome, Failure> {
    let started = Instant::now();
    loop {
        let mut held = Held::new(&cx.locks);
        match operations::drive(cx, store, operation_id, &mut held, Drive::Live)? {
            Outcome::Busy if started.elapsed() < COMMAND_WAIT => {
                std::thread::sleep(Duration::from_millis(20));
            }
            outcome => return Ok(outcome),
        }
    }
}

/// What an agent may not do with `kk new`: use the owner's flags, run it
/// from a guarded thread, or put the new thread on trunk
/// (`docs/reference/book/04-authority.md#modes`).
fn check_agent(store: &Store, request: &Request) -> Result<(), Failure> {
    let refuse = |message: String| Err(Failure::new(3, "not_allowed", message));
    if request.over_limit {
        return refuse("only the owner may pass --over-limit".to_string());
    }
    if request.permissions.as_deref() == Some("unchecked") {
        return refuse("only the owner may name --permissions unchecked".to_string());
    }
    let own = std::env::var("KIKI_THREAD").unwrap_or_default();
    let mode: Option<String> = store
        .reader()
        .query_row(
            "SELECT mode FROM threads WHERE thread_id = ?1",
            [&own],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("read the agent's thread"))?;
    if mode.as_deref() != Some("autonomous") {
        return refuse("only the owner and an autonomous agent may run kk new".to_string());
    }
    if request.base.as_deref() == Some("trunk") {
        return refuse(
            "an agent's new thread must sit on its own thread, or on one it may manage".to_string(),
        );
    }
    Ok(())
}

/// Only trunk can be a base in this build. The default base is the
/// current thread, so inside one `--base trunk` is needed for now.
fn check_base(store: &Store, cwd: &Path, request: &Request) -> Result<(), Failure> {
    let on_thread = match request.base.as_deref() {
        Some("trunk") => false,
        Some(other) => {
            which::one(store, Some(other), cwd, "--base")?;
            true
        }
        None => matches!(which::resolve(store, None, cwd)?, which::Meant::Thread(_)),
    };
    if on_thread {
        // Child threads come with base updates, in Stage 2.
        return Err(Failure::new(
            4,
            "children_not_built",
            "a thread on another thread is not built yet; start one on trunk",
        )
        .with_next("kk new --base trunk"));
    }
    Ok(())
}

/// A name must work as a jj bookmark and as part of a folder name. It may
/// hold letters, digits, `.`, `_`, `-`, and `/`, and starts with a letter
/// or a digit.
fn check_name(name: &str) -> Result<(), Failure> {
    let good = name
        .chars()
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'))
        && !name.contains("..")
        && !name.ends_with('/')
        && !name.ends_with(".lock")
        && name.len() <= 100;
    if good {
        return Ok(());
    }
    Err(Failure::new(
        2,
        "bad_name",
        format!(
            "{name:?} cannot name a thread: use letters, digits, `.`, `_`, `-`, and `/`, starting with a letter or a digit"
        ),
    ))
}

/// The thread's name made safe for a folder: `/` becomes `-`.
pub fn slug(name: &str) -> String {
    name.replace('/', "-")
}

/// `unnamed-` and four hex digits, not yet used by an open thread here.
fn unnamed(store: &Store, repo: &Repo) -> Result<String, Failure> {
    for _ in 0..20 {
        let id = new_id();
        let name = format!("unnamed-{}", &id[id.len() - 4..]);
        if open_thread_named(store, repo, &name)?.is_none() {
            return Ok(name);
        }
    }
    Err(Failure::failed(
        "no_free_name",
        "kiki could not find a free name; give one",
    ))
}

fn open_thread_named(store: &Store, repo: &Repo, name: &str) -> Result<Option<String>, Failure> {
    store
        .reader()
        .query_row(
            "SELECT thread_id FROM threads
             WHERE repo_id = ?1 AND slug = ?2 AND lifecycle NOT IN ('closed','failed')",
            [&repo.repo_id, name],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("look for a thread's name"))
}

fn name_taken(name: &str) -> Failure {
    Failure::new(
        4,
        "name_taken",
        format!("an open thread is already named {name}"),
    )
    .with_next("kk ls")
}

/// Refuses a name that an open thread, or a bookmark here or on a remote,
/// already has.
fn check_name_free(
    cx: &Context<'_>,
    store: &Store,
    repo: &Repo,
    name: &str,
) -> Result<(), Failure> {
    if open_thread_named(store, repo, name)?.is_some() {
        return Err(name_taken(name));
    }
    let output = cx
        .outside
        .jj
        .run(
            &repo.root_path,
            &[
                "--ignore-working-copy",
                "bookmark",
                "list",
                "--all-remotes",
                &format!("exact:{name}"),
                "-T",
                r#"if(remote, remote, "") ++ "\n""#,
            ],
            &[],
        )
        .map_err(|error| error.into_failure("jj_failed"))?;
    // `git` is jj's own record of the colocated Git repo, not a remote.
    let places: Vec<String> = output
        .stdout_text()
        .lines()
        .filter(|remote| *remote != "git")
        .map(|remote| {
            if remote.is_empty() {
                "here".to_string()
            } else {
                format!("on {remote}")
            }
        })
        .collect();
    if !places.is_empty() {
        return Err(Failure::new(
            4,
            "bookmark_exists",
            format!(
                "a bookmark named {name} already exists ({}); choose another name",
                places.join(", ")
            ),
        ));
    }
    Ok(())
}

fn check_cap(store: &Store, repo: &Repo, settings: &Settings, over: bool) -> Result<(), Failure> {
    let live = view::live_agents(store.reader(), &repo.repo_id)?;
    let limit = i64::from(settings.limits.live_agents);
    if live >= limit && !over {
        return Err(Failure::new(
            4,
            "agent_cap",
            format!(
                "{live} of {limit} agents are live in {}",
                folder_name(&repo.root_path)
            ),
        )
        .with_next("kk ls")
        .with_next("kk close <thread>"));
    }
    Ok(())
}

/// The change id of `commit`, read at operation `op`.
fn change_of(cx: &Context<'_>, root: &Path, op: &str, commit: &str) -> Result<String, Failure> {
    let output = cx
        .outside
        .jj
        .read_at(
            root,
            op,
            &[
                "log",
                "--no-graph",
                "-r",
                commit,
                "-T",
                r#"change_id ++ "\n""#,
            ],
        )
        .map_err(|error| error.into_failure("jj_failed"))?;
    output
        .stdout_text()
        .lines()
        .next()
        .map(str::to_string)
        .ok_or_else(|| Failure::failed("jj_unreadable", format!("jj found no commit {commit}")))
}

/// The workspace's jj name and folder: `<repo>-kiki-<slug>` next to the
/// repo, or in `[paths] workspaces_root`. Kiki never writes into a folder
/// that exists, so a taken path gets a short suffix, `-2`, `-3`, and so on.
fn free_folder(
    cx: &Context<'_>,
    store: &Store,
    repo: &Repo,
    settings: &Settings,
    name: &str,
) -> Result<(String, PathBuf), Failure> {
    let parent = match &settings.paths.workspaces_root {
        Some(root) => root.clone(),
        None => repo
            .root_path
            .parent()
            .map_or_else(|| repo.root_path.clone(), Path::to_path_buf),
    };
    let parent = std::fs::canonicalize(&parent).unwrap_or(parent);
    let names = workspace_names(cx, &repo.root_path)?;
    let stem = format!("{}-kiki-{}", folder_name(&repo.root_path), slug(name));
    for n in 1..1000 {
        let folder = if n == 1 {
            stem.clone()
        } else {
            format!("{stem}-{n}")
        };
        let path = parent.join(&folder);
        let reserved: bool = store
            .reader()
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM threads
                   WHERE workspace_path = ?1 AND lifecycle NOT IN ('closed','failed'))",
                [path.to_string_lossy()],
                |row| row.get(0),
            )
            .map_err(db("look for a folder"))?;
        if !reserved && path.symlink_metadata().is_err() && !names.contains(&folder) {
            return Ok((folder, path));
        }
    }
    Err(Failure::failed(
        "no_free_folder",
        format!(
            "kiki found no free folder for {name} in {}",
            parent.display()
        ),
    ))
}

/// The names of the workspaces jj knows in this repo.
fn workspace_names(cx: &Context<'_>, root: &Path) -> Result<Vec<String>, Failure> {
    let output = cx
        .outside
        .jj
        .run(
            root,
            &[
                "--ignore-working-copy",
                "workspace",
                "list",
                "-T",
                r#"name ++ "\n""#,
            ],
            &[],
        )
        .map_err(|error| error.into_failure("jj_failed"))?;
    Ok(output.stdout_text().lines().map(str::to_string).collect())
}

/// The last part of a path, such as `shop` for `/code/shop`.
pub fn folder_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// Who is acting, for the journal and the events: `owner` or the agent's
/// thread id.
fn caller_name() -> String {
    std::env::var("KIKI_THREAD")
        .ok()
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| "owner".to_string())
}

/// The create operation.
pub struct Create;

/// The one create operation kind, for [`crate::operations::kind`].
pub static CREATE: Create = Create;

const STEPS: &[&str] = &[
    "add_workspace",
    "create_bookmark",
    "start_agent",
    "session_started",
];

impl OperationKind for Create {
    fn name(&self) -> &'static str {
        "create"
    }

    fn steps(&self) -> &'static [&'static str] {
        STEPS
    }

    /// Undone until the session-start hook has reported in.
    fn point(&self) -> Point {
        Point::StepDone("session_started")
    }

    fn step(&self, name: &str) -> Option<&'static dyn Step> {
        match name {
            "add_workspace" => Some(&AddWorkspace),
            "create_bookmark" => Some(&CreateBookmark),
            "start_agent" => Some(&StartAgent),
            "session_started" => Some(&SessionStarted),
            _ => None,
        }
    }

    /// The thread is `active`, with the bookmark that step 2 made.
    fn finish(&self, tx: &Transaction<'_>, op: &OperationRow, now: i64) -> Result<(), Failure> {
        let bookmark: Option<String> = tx
            .query_row(
                "SELECT json_extract(result, '$.bookmark') FROM operation_steps
                 WHERE operation_id = ?1 AND kind = 'create_bookmark'",
                [&op.operation_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(db("read the bookmark step"))?
            .flatten();
        let changed = tx
            .execute(
                "UPDATE threads SET lifecycle = 'active', bookmark = ?1,
                   bookmark_commit = CASE WHEN ?1 IS NULL THEN NULL ELSE ?2 END,
                   touched_at = ?3
                 WHERE thread_id = ?4 AND lifecycle = 'creating'",
                params![
                    bookmark,
                    op.plan["bookmark_commit"].as_str(),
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
                    kind: "thread_created",
                    level: "silent",
                    detail: json!({
                        "name": op.plan["name"],
                        "workspace": op.plan["workspace_path"],
                        "base": op.plan["base_commit"],
                        "bookmark": bookmark,
                    }),
                },
            )?;
        }
        Ok(())
    }

    /// The thread is `failed`. Its row stays.
    fn undone(&self, tx: &Transaction<'_>, op: &OperationRow, now: i64) -> Result<(), Failure> {
        let changed = tx
            .execute(
                "UPDATE threads SET lifecycle = 'failed', touched_at = ?1
                 WHERE thread_id = ?2 AND lifecycle = 'creating'",
                params![now, op.thread_id],
            )
            .map_err(db("mark the thread failed"))?;
        if changed == 1 {
            let error: Option<String> = tx
                .query_row(
                    "SELECT error FROM operations WHERE operation_id = ?1",
                    [&op.operation_id],
                    |row| row.get(0),
                )
                .map_err(db("read the operation's error"))?;
            record_event(
                tx,
                &Event {
                    at: now,
                    repo_id: Some(&op.repo_id),
                    thread_id: Some(&op.thread_id),
                    actor: "kiki",
                    kind: "thread_failed",
                    level: "silent",
                    detail: json!({ "name": op.plan["name"], "error": error }),
                },
            )?;
        }
        Ok(())
    }
}

/// Step 1: `jj workspace add` at the base. Already done if jj lists the
/// workspace and its folder exists.
struct AddWorkspace;

impl Step for AddWorkspace {
    fn run(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
        locks: &[RawFd],
    ) -> Result<Value, Failure> {
        let name = text(&op.plan, "workspace_name")?;
        let folder = PathBuf::from(text(&op.plan, "workspace_path")?);
        let listed = workspace_names(cx, &op.root_path)?.contains(&name);
        if listed && folder.is_dir() {
            return Ok(json!({ "workspace": folder }));
        }
        // A crash cut the last try short. Forget the name, and put a
        // partial folder in the trash, then add again.
        if listed {
            forget(cx, op, locks)?;
        }
        if folder.symlink_metadata().is_ok() {
            to_trash(cx, op, &folder)?;
        }
        cx.outside
            .jj
            .run(
                &op.root_path,
                &[
                    "workspace",
                    "add",
                    "--name",
                    &name,
                    "-r",
                    &text(&op.plan, "base_commit")?,
                    &folder.to_string_lossy(),
                ],
                locks,
            )
            .map_err(|error| error.into_failure("jj_failed"))?;
        Ok(json!({ "workspace": folder }))
    }

    fn check(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
    ) -> Result<Option<Value>, Failure> {
        let name = text(&op.plan, "workspace_name")?;
        let folder = PathBuf::from(text(&op.plan, "workspace_path")?);
        let done = folder.is_dir() && workspace_names(cx, &op.root_path)?.contains(&name);
        Ok(done.then(|| json!({ "workspace": folder })))
    }

    /// Moves the folder to the trash and forgets the workspace, but only
    /// if nothing in it changed. An agent may have started and lost only
    /// its report; then its work stays where it is, and the thread is
    /// `failed` for `kk repair`.
    fn undo(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
        locks: &[RawFd],
    ) -> Result<(), Failure> {
        let name = text(&op.plan, "workspace_name")?;
        let folder = PathBuf::from(text(&op.plan, "workspace_path")?);
        let listed = workspace_names(cx, &op.root_path)?.contains(&name);
        let present = folder.symlink_metadata().is_ok();
        if listed && present && changed(cx, op, &folder, locks)? {
            return Ok(());
        }
        // Forget first. In a colocated repo, jj also removes the Git
        // worktree, but only while its folder is still there. After the
        // move, Git would keep the path and refuse to use it again.
        if listed {
            forget(cx, op, locks)?;
        }
        if present {
            to_trash(cx, op, &folder)?;
        } else {
            settle_trash(cx, op, &folder)?;
        }
        Ok(())
    }
}

fn forget(cx: &Context<'_>, op: &OperationRow, locks: &[RawFd]) -> Result<(), Failure> {
    let before = ForgetWorkspace.before(cx, op)?;
    ForgetWorkspace.run(cx, op, &before, locks)?;
    Ok(())
}

/// Whether the workspace holds anything kiki must not throw away: content
/// in `@`, a revision on top of the base, or an unsaved file. It saves the
/// folder first (a snapshot), as the book's undo says.
fn changed(
    cx: &Context<'_>,
    op: &OperationRow,
    folder: &Path,
    locks: &[RawFd],
) -> Result<bool, Failure> {
    let unsaved = super::unsaved::snapshot(cx, folder, locks)?;
    if !unsaved.paths.is_empty() {
        return Ok(true);
    }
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
                r#"empty ++ " " ++ parents.map(|c| c.commit_id()).join(",")"#,
            ],
            locks,
        )
        .map_err(|error| error.into_failure("jj_failed"))?;
    let text = output.stdout_text();
    let base = op.plan["base_commit"].as_str().unwrap_or_default();
    Ok(text.trim() != format!("true {base}"))
}

/// Step 2: the thread's bookmark at the base, only if the name is free.
/// If someone made one elsewhere meanwhile, kiki leaves it, and the thread
/// has no bookmark.
struct CreateBookmark;

impl Step for CreateBookmark {
    fn before(&self, _cx: &Context<'_>, op: &OperationRow) -> Result<Value, Failure> {
        Ok(json!({ "bookmark": op.plan["bookmark"], "commit": op.plan["bookmark_commit"] }))
    }

    fn run(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        before: &Value,
        locks: &[RawFd],
    ) -> Result<Value, Failure> {
        let name = text(before, "bookmark")?;
        let commit = text(before, "commit")?;
        match bookmark_at(cx, op, &name, locks)? {
            Some(at) if at == commit => Ok(json!({ "bookmark": name })),
            Some(at) => Ok(json!({ "bookmark": null, "taken_at": at })),
            None => {
                cx.outside
                    .jj
                    .run(
                        &op.root_path,
                        &[
                            "--ignore-working-copy",
                            "bookmark",
                            "create",
                            &name,
                            "-r",
                            &commit,
                        ],
                        locks,
                    )
                    .map_err(|error| error.into_failure("jj_failed"))?;
                Ok(json!({ "bookmark": name }))
            }
        }
    }

    fn check(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        before: &Value,
    ) -> Result<Option<Value>, Failure> {
        let name = text(before, "bookmark")?;
        let commit = text(before, "commit")?;
        Ok((bookmark_at(cx, op, &name, &[])? == Some(commit)).then(|| json!({ "bookmark": name })))
    }

    /// Deletes the bookmark only if it is still where kiki put it, and the
    /// workspace holds no work.
    fn undo(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        before: &Value,
        locks: &[RawFd],
    ) -> Result<(), Failure> {
        let name = text(before, "bookmark")?;
        let commit = text(before, "commit")?;
        if bookmark_at(cx, op, &name, locks)? != Some(commit) {
            return Ok(());
        }
        let folder = PathBuf::from(text(&op.plan, "workspace_path")?);
        let workspace = text(&op.plan, "workspace_name")?;
        if folder.is_dir()
            && workspace_names(cx, &op.root_path)?.contains(&workspace)
            && changed(cx, op, &folder, locks)?
        {
            return Ok(());
        }
        cx.outside
            .jj
            .run(
                &op.root_path,
                &[
                    "--ignore-working-copy",
                    "bookmark",
                    "delete",
                    &format!("exact:{name}"),
                ],
                locks,
            )
            .map_err(|error| error.into_failure("jj_failed"))?;
        Ok(())
    }
}

/// Where a local bookmark points, or `None` if there is none.
fn bookmark_at(
    cx: &Context<'_>,
    op: &OperationRow,
    name: &str,
    locks: &[RawFd],
) -> Result<Option<String>, Failure> {
    let output = cx
        .outside
        .jj
        .run(
            &op.root_path,
            &[
                "--ignore-working-copy",
                "bookmark",
                "list",
                &format!("exact:{name}"),
                "-T",
                r#"if(!remote, if(normal_target, normal_target.commit_id(), "conflicted") ++ "\n")"#,
            ],
            locks,
        )
        .map_err(|error| error.into_failure("jj_failed"))?;
    Ok(output.stdout_text().lines().next().map(str::to_string))
}

/// Step 3: the Rex session and `kk launch`, through [`launch::start_agent_as`].
/// Already done if the attempt was claimed.
struct StartAgent;

impl Step for StartAgent {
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
        let started = launch::start_agent_as(
            cx,
            &mut store,
            &op.thread_id,
            "new",
            op.plan["account"].as_str(),
        )?;
        Ok(json!({
            "session_id": started.session_id,
            "attempt": started.attempt,
            "rex_session": started.rex_session,
            "rex_block": started.rex_block,
            "warnings": started.warnings,
        }))
    }

    fn check(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
    ) -> Result<Option<Value>, Failure> {
        let store = Store::open(&cx.state_dir, cx.outside.stops.as_ref())?;
        let claimed: Option<String> = store
            .reader()
            .query_row(
                "SELECT session_id FROM sessions
                 WHERE thread_id = ?1 AND state IN ('claimed','running','ended')
                 ORDER BY attempt DESC LIMIT 1",
                [&op.thread_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(db("look for a claimed attempt"))?;
        Ok(claimed.map(|session_id| json!({ "session_id": session_id })))
    }

    fn undo(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
        _locks: &[RawFd],
    ) -> Result<(), Failure> {
        end_agent(cx, &op.thread_id, &op.repo_id)
    }
}

/// Step 4: waits until the session-start hook reports in. This is the
/// point after which creating only goes forward.
struct SessionStarted;

impl Step for SessionStarted {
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
        let deadline = op.plan["deadline"].as_i64().unwrap_or(0);
        loop {
            if let Some(done) = self.check(cx, op, before)? {
                return Ok(done);
            }
            if let Some(why) = launch_ended(cx, &op.thread_id)? {
                return Err(Failure::failed("agent_ended", why));
            }
            if cx.now() >= deadline {
                return Err(Failure::failed(
                    "no_report",
                    format!(
                        "the agent did not report in within {} seconds",
                        REPORT_DEADLINE_MS / 1000
                    ),
                ));
            }
            std::thread::sleep(POLL);
        }
    }

    fn check(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
    ) -> Result<Option<Value>, Failure> {
        let store = Store::open(&cx.state_dir, cx.outside.stops.as_ref())?;
        let reported: Option<String> = store
            .reader()
            .query_row(
                "SELECT session_id FROM sessions
                 WHERE thread_id = ?1 AND harness_session_id IS NOT NULL
                   AND state IN ('running','ended')
                 ORDER BY attempt DESC LIMIT 1",
                [&op.thread_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(db("look for the session-start report"))?;
        Ok(reported.map(|session_id| json!({ "session_id": session_id })))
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

/// Why the newest attempt can no longer report in, if it cannot: it
/// failed, or its harness process is gone.
fn launch_ended(cx: &Context<'_>, thread_id: &str) -> Result<Option<String>, Failure> {
    let store = Store::open(&cx.state_dir, cx.outside.stops.as_ref())?;
    let newest: Option<(String, Option<i64>, Option<i64>)> = store
        .reader()
        .query_row(
            "SELECT state, pid, start_time FROM sessions
             WHERE thread_id = ?1 ORDER BY attempt DESC LIMIT 1",
            [thread_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(db("read the attempt"))?;
    Ok(match newest {
        None => Some("its launch attempt is missing".to_string()),
        Some((state, _, _)) if state == "failed" || state == "ended" => {
            Some(format!("its harness ended before it reported in ({state})"))
        }
        Some((_, Some(pid), Some(start_time))) => {
            let process = ProcessId {
                pid: pid as i32,
                start_time,
            };
            (cx.outside.processes.liveness(process) == Liveness::Gone)
                .then(|| "its harness ended before it reported in".to_string())
        }
        Some(_) => None,
    })
}

/// Ends the thread's terminal and harness, as cleanup does
/// (`docs/reference/book/13-architecture/terminal-runtime.md#ending-a-terminal`):
/// cancel a planned attempt, ask Rex to close the session, wait, then
/// signal what remains. A harness that outlives `SIGKILL` makes this fail,
/// so the folder is not moved.
pub(crate) fn end_agent(cx: &Context<'_>, thread_id: &str, repo_id: &str) -> Result<(), Failure> {
    let mut store = Store::open(&cx.state_dir, cx.outside.stops.as_ref())?;
    let now = cx.now();
    // 1. Cancel, so a late `kk launch` cannot claim the attempt.
    store.write(|tx| {
        tx.execute(
            "UPDATE sessions SET state = 'failed', end_reason = 'failed', ended_at = ?1
             WHERE thread_id = ?2 AND state = 'planned'",
            params![now, thread_id],
        )
        .map_err(db("cancel the attempt"))
    })?;
    // 2. List the live processes first.
    let processes: Vec<(String, ProcessId)> = {
        let conn = store.reader();
        let mut statement = conn
            .prepare(
                "SELECT session_id, pid, start_time FROM sessions
                 WHERE thread_id = ?1 AND state IN ('claimed','running')",
            )
            .map_err(db("list the thread's harnesses"))?;
        statement
            .query_map([thread_id], |row| {
                Ok((
                    row.get(0)?,
                    ProcessId {
                        pid: row.get::<_, i64>(1)? as i32,
                        start_time: row.get(2)?,
                    },
                ))
            })
            .map_err(db("list the thread's harnesses"))?
            .collect::<Result<_, _>>()
            .map_err(db("list the thread's harnesses"))?
    };
    let rex_session: Option<String> = store
        .reader()
        .query_row(
            "SELECT rex_session FROM threads WHERE thread_id = ?1",
            [thread_id],
            |row| row.get(0),
        )
        .map_err(db("read the thread's Rex session"))?;
    // 3. Ask Rex. A session that is already gone counts as closed.
    if let Some(rex_session) = &rex_session {
        let socket = rex_server::spec(&cx.state_dir).socket;
        if let Ok(mut connection) = cx.outside.rex.connect(&socket, END_WAIT) {
            let _ = connection.call("session.destroy", json!({ "session_id": rex_session }));
        }
    }
    // 4. Wait, then signal what remains.
    let alive = |list: &[(String, ProcessId)]| {
        list.iter()
            .filter(|(_, process)| cx.outside.processes.liveness(*process) == Liveness::Running)
            .cloned()
            .collect::<Vec<_>>()
    };
    let wait = |list: &[(String, ProcessId)]| {
        let until = Instant::now() + END_WAIT;
        loop {
            let left = alive(list);
            if left.is_empty() || Instant::now() >= until {
                return left;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let mut left = wait(&processes);
    for signal in [Signal::Terminate, Signal::Kill] {
        if left.is_empty() {
            break;
        }
        for (_, process) in &left {
            cx.outside.processes.signal(*process, signal);
        }
        left = wait(&left);
    }
    if let Some((_, process)) = left.first() {
        return Err(Failure::failed(
            "harness_alive",
            format!("the harness, process {}, is still running", process.pid),
        ));
    }
    let now = cx.now();
    store.write(|tx| {
        for (session_id, process) in &processes {
            let changed = tx
                .execute(
                    "UPDATE sessions SET state = 'failed', end_reason = 'failed', ended_at = ?1
                     WHERE session_id = ?2 AND state IN ('claimed','running')",
                    params![now, session_id],
                )
                .map_err(db("end the session"))?;
            if changed == 1 {
                record_event(
                    tx,
                    &Event {
                        at: now,
                        repo_id: Some(repo_id),
                        thread_id: Some(thread_id),
                        actor: "kiki",
                        kind: "agent_ended",
                        level: "silent",
                        detail: json!({
                            "session_id": session_id,
                            "pid": process.pid,
                            "why": "creating the thread was undone",
                        }),
                    },
                )?;
            }
        }
        Ok(())
    })
}

/// Moves a folder into the trash with a `trash` row, as cleanup will
/// (`docs/reference/book/03-threads.md#cleanup-and-trash`): the row and its
/// file record first, then the rename, then `held`.
///
/// The cleanup slice owns the trash. This is the small part that undoing
/// a create needs (issue #32).
fn to_trash(cx: &Context<'_>, op: &OperationRow, folder: &Path) -> Result<(), Failure> {
    let settings = config::Config::load()?.settings(None);
    let trash = &settings.paths.trash_dir;
    std::fs::create_dir_all(trash).map_err(|error| {
        Failure::failed(
            "trash",
            format!("could not make the trash {}: {error}", trash.display()),
        )
    })?;
    let entry_id = new_id();
    let target = trash.join(format!("{entry_id}-{}", folder_name(folder)));
    let record = file_record(folder);
    let mut store = Store::open(&cx.state_dir, cx.outside.stops.as_ref())?;
    let now = cx.now();
    store.write(|tx| {
        tx.execute(
            "INSERT INTO trash (entry_id, repo_id, thread_id, kind, original_path, trash_path,
               file_record, state, created_at)
             VALUES (?1, ?2, ?3, 'workspace', ?4, ?5, ?6, 'planned', ?7)",
            params![
                entry_id,
                op.repo_id,
                op.thread_id,
                folder.to_string_lossy(),
                target.to_string_lossy(),
                record.to_string(),
                now
            ],
        )
        .map_err(db("plan a trash entry"))
    })?;
    std::fs::rename(folder, &target).map_err(|error| {
        Failure::failed(
            "trash",
            format!(
                "could not move {} into the trash: {error}",
                folder.display()
            ),
        )
    })?;
    settle_trash(cx, op, folder)
}

/// Marks planned trash entries of this folder `held` once their folder is
/// in the trash and gone from its old path.
fn settle_trash(cx: &Context<'_>, op: &OperationRow, folder: &Path) -> Result<(), Failure> {
    let settings = config::Config::load()?.settings(None);
    let mut store = Store::open(&cx.state_dir, cx.outside.stops.as_ref())?;
    let now = cx.now();
    let keep = i64::from(settings.cleanup.trash_days) * 86_400_000;
    let planned: Vec<(String, String)> = {
        let conn = store.reader();
        let mut statement = conn
            .prepare(
                "SELECT entry_id, trash_path FROM trash
                 WHERE thread_id = ?1 AND original_path = ?2 AND state = 'planned'",
            )
            .map_err(db("read the trash"))?;
        statement
            .query_map(params![op.thread_id, folder.to_string_lossy()], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .map_err(db("read the trash"))?
            .collect::<Result<_, _>>()
            .map_err(db("read the trash"))?
    };
    store.write(|tx| {
        for (entry_id, path) in &planned {
            if !Path::new(path).exists() || folder.symlink_metadata().is_ok() {
                continue;
            }
            tx.execute(
                "UPDATE trash SET state = 'held', moved_at = ?1, delete_after = ?2
                 WHERE entry_id = ?3 AND state = 'planned'",
                params![now, now + keep, entry_id],
            )
            .map_err(db("hold a trash entry"))?;
            record_event(
                tx,
                &Event {
                    at: now,
                    repo_id: Some(&op.repo_id),
                    thread_id: Some(&op.thread_id),
                    actor: "kiki",
                    kind: "trash_moved_in",
                    level: "silent",
                    detail: json!({ "entry_id": entry_id, "from": folder, "to": path }),
                },
            )?;
        }
        Ok(())
    })
}

/// Every file below `folder`, with its size and a hash of its bytes, so a
/// later change can be noticed. jj's and Git's own records are left out.
///
/// The hash is [FNV-1a], a simple, fast fingerprint. It is not meant to
/// stop someone who wants to fool it; it only notices a change.
///
/// [FNV-1a]: https://en.wikipedia.org/wiki/Fowler%E2%80%93Noll%E2%80%93Vo_hash_function
fn file_record(folder: &Path) -> Value {
    fn walk(dir: &Path, root: &Path, files: &mut serde_json::Map<String, Value>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            if dir == root && (name == ".jj" || name == ".git") {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let relative = path
                .strip_prefix(root)
                .map_or_else(|_| path.display().to_string(), |p| p.display().to_string());
            if kind.is_dir() {
                walk(&path, root, files);
            } else if let Ok(bytes) = std::fs::read(&path) {
                let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
                for byte in &bytes {
                    hash ^= u64::from(*byte);
                    hash = hash.wrapping_mul(0x0100_0000_01b3);
                }
                files.insert(
                    relative,
                    json!({ "size": bytes.len(), "fnv1a": format!("{hash:016x}") }),
                );
            }
        }
    }
    let mut files = serde_json::Map::new();
    walk(folder, folder, &mut files);
    json!({ "files": files })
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
