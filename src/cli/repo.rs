//! `kk init` and `kk repo`: telling kiki which repos to manage.
//!
//! The rules are in `docs/reference/book/09-commands.md#kk-init` and
//! `docs/reference/book/09-commands.md#kk-repo`. A repo is one row in the
//! `repos` table. Unregistering only fills `unregistered_at`; rows are
//! never deleted (`docs/reference/book/13-architecture/schema.md`).

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use super::{Output, begin, confirm, tilde};
use crate::caller;
use crate::catchup::{self, Repo, Scope, catch_up};
use crate::failure::Failure;
use crate::outside::jj::{self, Place};
use crate::outside::{Outside, OutsideError};
use crate::store::{Event, new_id, record_event};

/// `kk init`: registers the repo in the current folder.
pub(super) fn init(outside: &Outside) -> Result<Output, Failure> {
    caller::require_owner("kk init")?;
    let mut started = begin(outside)?;
    let cwd = started.cwd.clone();

    let Some(Place { workspace, main }) = jj::place(&cwd) else {
        // Tell "jj is missing" (code 5) from "this is no repo" (code 4).
        outside
            .jj
            .run(&cwd, &["--version"], &[])
            .map_err(jj_failure)?;
        return Err(Failure::new(
            4,
            "not_a_repo",
            format!(
                "{} is not in a jj repository. Make one first, then run kk init again",
                cwd.display()
            ),
        )
        .with_next("jj git init --colocate"));
    };
    if workspace != main {
        return Err(Failure::new(
            4,
            "in_workspace",
            format!(
                "{} is a workspace of the repo in {}. Run kk init in that main folder",
                workspace.display(),
                main.display()
            ),
        )
        .with_next(format!("cd {} && kk init", main.display())));
    }

    let trunk = read_trunk(outside, &main)?;
    let op_heads = jj::op_heads_dir(&main)
        .ok_or_else(|| Failure::failed("not_a_repo", "jj's operation folder vanished"))?;
    let op_heads = std::fs::canonicalize(&op_heads).unwrap_or(op_heads);

    let now = started.cx.now();
    let (repo_id, new) = started.store.write(|tx| {
        let found: Option<String> = tx
            .query_row(
                "SELECT repo_id FROM repos
                 WHERE op_heads_path = ?1 AND unregistered_at IS NULL",
                [op_heads.to_string_lossy()],
                |row| row.get(0),
            )
            .optional()
            .map_err(db("look for the repo"))?;
        // A second run changes nothing.
        if let Some(repo_id) = found {
            return Ok((repo_id, false));
        }
        let repo_id = new_id();
        tx.execute(
            "INSERT INTO repos (repo_id, root_path, op_heads_path, created_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                repo_id,
                main.to_string_lossy(),
                op_heads.to_string_lossy(),
                now
            ],
        )
        .map_err(db("register the repo"))?;
        record_event(
            tx,
            &Event {
                at: now,
                repo_id: Some(&repo_id),
                thread_id: None,
                actor: "owner",
                kind: "repo_registered",
                level: "silent",
                detail: json!({ "path": main, "trunk": trunk.commit }),
            },
        )?;
        Ok((repo_id, true))
    })?;

    // Catch up once more, so the new repo's trunk is saved and `kk ls`
    // shows it at once.
    let report = catch_up(&started.cx, &mut started.store, &Scope::Command { cwd })?;
    super::warn(&report.warnings);

    let name = folder_name(&main);
    let named = if trunk.names.is_empty() {
        String::new()
    } else {
        format!(" ({})", trunk.names.join(", "))
    };
    let text = format!(
        "{name}  {}  trunk {}{named}\n{}",
        tilde(&main),
        short(&trunk.commit),
        if new {
            "Next: kk new -m \"what to do\""
        } else {
            "kiki already manages this repo; nothing changed."
        }
    );
    Ok(Output {
        json: json!({
            "repo": {
                "repo_id": repo_id,
                "name": name,
                "path": main,
                "trunk": trunk.commit,
                "trunk_bookmarks": trunk.names,
            },
            "registered": new,
        }),
        text,
    })
}

/// `kk repo ls`: every repo kiki manages.
pub(super) fn ls(outside: &Outside) -> Result<Output, Failure> {
    caller::require_owner("kk repo ls")?;
    let started = begin(outside)?;
    let mut listed = Vec::new();
    let mut lines = Vec::new();
    for repo in catchup::repos(&started.store)? {
        let trunk = catchup::seen(&started.store, &repo.repo_id)?.trunk;
        let open = open_threads(started.store.reader(), &repo.repo_id)?.len();
        let name = folder_name(&repo.root_path);
        let in_place = moves_in_place(started.store.reader(), &repo.repo_id)?;
        lines.push(format!(
            "{name}  {}  trunk {}  {}{}",
            tilde(&repo.root_path),
            trunk.as_deref().map_or("unknown", short),
            match open {
                1 => "1 open thread".to_string(),
                n => format!("{n} open threads"),
            },
            if in_place {
                "\n  updates move files in place: this disk cannot clone, so they are less safe"
            } else {
                ""
            }
        ));
        listed.push(json!({
            "repo_id": repo.repo_id,
            "name": name,
            "path": repo.root_path,
            "trunk": trunk,
            "open_threads": open,
            "updates_in_place": in_place,
        }));
    }
    let text = if lines.is_empty() {
        "No repos yet. Run `kk init` in a jj repository.".to_string()
    } else {
        lines.join("\n")
    };
    Ok(Output {
        json: json!({ "repos": listed }),
        text,
    })
}

/// `kk repo unregister`: makes kiki forget the current repo and its
/// threads. Revisions and bookmarks stay in jj, and trash keeps its folders
/// for their usual time.
pub(super) fn unregister(outside: &Outside) -> Result<Output, Failure> {
    caller::require_owner("kk repo unregister")?;
    let mut started = begin(outside)?;
    let repo = current(&started.store, &started.cwd)?;
    let shown = plan(started.store.reader(), &repo)?;
    shown.refuse_if_busy()?;

    if !confirm::ask(&shown.text(), "Forget it?", None)? {
        return Err(confirm::declined());
    }

    // Build the plan again in the same transaction that acts on it. An
    // agent may have started a thread while the owner read the question.
    let now = started.cx.now();
    started.store.write(|tx| {
        let again = plan(tx, &repo)?;
        if again != shown {
            again.refuse_if_busy()?;
            return Err(confirm::plan_changed(&again.text()));
        }
        tx.execute(
            "UPDATE repos SET unregistered_at = ?1
             WHERE repo_id = ?2 AND unregistered_at IS NULL",
            params![now, repo.repo_id],
        )
        .map_err(db("unregister the repo"))?;
        record_event(
            tx,
            &Event {
                at: now,
                repo_id: Some(&repo.repo_id),
                thread_id: None,
                actor: "owner",
                kind: "repo_unregistered",
                level: "silent",
                detail: json!({ "path": repo.root_path, "threads": again.closed }),
            },
        )?;
        Ok(())
    })?;
    Ok(Output {
        json: json!({
            "unregistered": {
                "repo_id": repo.repo_id,
                "path": repo.root_path,
                "threads": shown.closed.len(),
            }
        }),
        text: format!(
            "kiki forgot {} and its {}. Its revisions and bookmarks are still in jj.",
            tilde(&repo.root_path),
            count(shown.closed.len(), "thread")
        ),
    })
}

/// What `kk repo unregister` would do. Two plans are equal when the same
/// threads are in the same states, so a change made while the owner read
/// the question is noticed.
#[derive(Debug, PartialEq, Eq)]
struct Plan {
    name: String,
    path: PathBuf,
    /// Threads that are not closed: `(name, lifecycle)`.
    open: Vec<(String, String)>,
    /// Ids of the threads that will be forgotten.
    closed: Vec<String>,
    /// Interrupted actions that are not finished or undone.
    unfinished_operations: usize,
}

impl Plan {
    /// Refuses with code 4 while a thread is open or an action is
    /// unfinished. Forgetting the repo then would leave work that no
    /// command could reach.
    fn refuse_if_busy(&self) -> Result<(), Failure> {
        if !self.open.is_empty() {
            let names: Vec<String> = self
                .open
                .iter()
                .map(|(name, lifecycle)| format!("{name} ({lifecycle})"))
                .collect();
            return Err(Failure::new(
                4,
                "threads_open",
                format!(
                    "{} still has {} that {} not closed: {}",
                    self.name,
                    count(self.open.len(), "thread"),
                    if self.open.len() == 1 { "is" } else { "are" },
                    names.join(", ")
                ),
            )
            .with_next("kk ls")
            .with_next(
                if self.open.iter().any(|(_, lifecycle)| lifecycle == "failed") {
                    "kk repair <thread>"
                } else {
                    "kk close <thread>"
                },
            ));
        }
        if self.unfinished_operations > 0 {
            return Err(Failure::new(
                4,
                "operation_unfinished",
                format!(
                    "{} has an interrupted action that is neither finished nor undone",
                    self.name
                ),
            )
            .with_next("kk repair"));
        }
        Ok(())
    }

    fn text(&self) -> String {
        format!(
            "kiki will forget {} ({}).\n  forget  the repo and its {}\n  keep    every revision and bookmark in jj\n  keep    folders in the trash until their usual time",
            self.name,
            tilde(&self.path),
            count(self.closed.len(), "closed thread"),
        )
    }
}

fn plan(conn: &Connection, repo: &Repo) -> Result<Plan, Failure> {
    let open = open_threads(conn, &repo.repo_id)?;
    let mut statement = conn
        .prepare(
            "SELECT thread_id FROM threads
             WHERE repo_id = ?1 AND lifecycle = 'closed' ORDER BY thread_id",
        )
        .map_err(db("list the threads"))?;
    let closed = statement
        .query_map([&repo.repo_id], |row| row.get(0))
        .map_err(db("list the threads"))?
        .collect::<Result<Vec<String>, _>>()
        .map_err(db("list the threads"))?;
    let unfinished_operations: i64 = conn
        .query_row(
            "SELECT count(*) FROM operations
             WHERE repo_id = ?1 AND state IN ('running','undoing','stuck')",
            [&repo.repo_id],
            |row| row.get(0),
        )
        .map_err(db("count unfinished actions"))?;
    Ok(Plan {
        name: folder_name(&repo.root_path),
        path: repo.root_path.clone(),
        open,
        closed,
        unfinished_operations: unfinished_operations as usize,
    })
}

/// Threads of a repo that are not closed, as `(name, lifecycle)`.
///
/// A `failed` thread is not closed. Its creation ended, but it may have
/// left a folder with edits, and `kk repair` decides what becomes of it
/// (`docs/reference/book/09-commands.md#kk-repo`).
fn open_threads(conn: &Connection, repo_id: &str) -> Result<Vec<(String, String)>, Failure> {
    let mut statement = conn
        .prepare(
            "SELECT slug, lifecycle FROM threads
             WHERE repo_id = ?1 AND lifecycle <> 'closed' ORDER BY slug",
        )
        .map_err(db("list the threads"))?;
    statement
        .query_map([repo_id], |row| Ok((row.get(0)?, row.get(1)?)))
        .map_err(db("list the threads"))?
        .collect::<Result<_, _>>()
        .map_err(db("list the threads"))
}

/// The managed repo that holds `cwd`, in its main folder or in one of its
/// workspaces. Exit code 2 if there is none.
fn current(store: &crate::store::Store, cwd: &Path) -> Result<Repo, Failure> {
    let main = jj::place(cwd).map(|place| place.main);
    let cwd = std::fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf());
    catchup::repos(store)?
        .into_iter()
        .find(|repo| main.as_ref() == Some(&repo.root_path) || cwd.starts_with(&repo.root_path))
        .ok_or_else(|| {
            Failure::new(
                2,
                "no_repo_here",
                format!("kiki manages no repo at {}", cwd.display()),
            )
            .with_next("kk repo ls")
        })
}

/// Trunk as `kk init` reads it.
struct Trunk {
    commit: String,
    /// Bookmarks on trunk's commit, such as `main@origin`.
    names: Vec<String>,
}

/// Reads trunk without saving the files on disk, so `kk init` writes
/// nothing in the repo. Refuses with code 4 when `trunk()` finds only
/// jj's empty root commit.
fn read_trunk(outside: &Outside, main: &Path) -> Result<Trunk, Failure> {
    let output = outside
        .jj
        .run(
            main,
            &[
                "--ignore-working-copy",
                "log",
                "--no-graph",
                "-r",
                "trunk()",
                "-T",
                // Colocated repos also list `main@git`, which is Git's own
                // copy and not a remote, so it is left out.
                r#"if(root, "root", commit_id) ++ "\t" ++ remote_bookmarks.filter(|b| b.remote() != "git").join(",") ++ "\t" ++ bookmarks.join(",") ++ "\n""#,
            ],
            &[],
        )
        .map_err(jj_failure)?;
    let text = output.stdout_text();
    let mut fields = text.lines().next().unwrap_or("root").split('\t');
    let commit = fields.next().unwrap_or("root").trim().to_string();
    if commit == "root" || commit.is_empty() {
        return Err(Failure::new(
            4,
            "no_trunk",
            format!(
                "trunk() in {} finds only jj's empty root commit, so kiki has nothing to build on. Point it at your main bookmark",
                main.display()
            ),
        )
        .with_next("jj config set --repo 'revset-aliases.\"trunk()\"' main@origin"));
    }
    let remote = fields.next().unwrap_or("");
    let local = fields.next().unwrap_or("");
    let names = if remote.is_empty() { local } else { remote };
    Ok(Trunk {
        commit,
        names: names
            .split(',')
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .collect(),
    })
}

/// Exit code 5 when jj is missing or not answering; 1 when it answered
/// with an error.
fn jj_failure(error: OutsideError) -> Failure {
    match error {
        OutsideError::Missing { .. } => Failure::outside(
            "jj_missing",
            "jj is not installed, or is not on PATH. kiki needs it",
        ),
        OutsideError::Failed { stderr, .. } => {
            Failure::failed("jj_failed", format!("jj failed: {}", stderr.trim()))
        }
        other => Failure::outside("jj_failed", format!("jj did not answer: {other}")),
    }
}

fn folder_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

fn short(commit: &str) -> &str {
    &commit[..commit.len().min(8)]
}

fn count(n: usize, what: &str) -> String {
    if n == 1 {
        format!("1 {what}")
    } else {
        format!("{n} {what}s")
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

/// Whether the repo's last update had to move files in place, because the
/// disk could not clone the thread's folder (D-0031). Moving in place is
/// less safe than swapping, so `kk repo ls` says so.
fn moves_in_place(conn: &Connection, repo_id: &str) -> Result<bool, Failure> {
    let mode: Option<String> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = ?1",
            [crate::update::moves_key(repo_id)],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("read how the repo moves files"))?;
    Ok(mode.as_deref() == Some("in_place"))
}
