//! Which thread a command means. See
//! `docs/reference/book/09-commands.md#which-thread-a-command-means`.
//!
//! Kiki looks in this order and stops at the first answer:
//!
//! 1. the `<thread>` argument: a name in the current repo, or a
//!    `thread_id` anywhere;
//! 2. `KIKI_THREAD`, which kiki sets for an agent;
//! 3. the workspace that holds the current folder;
//! 4. the repo whose main folder holds the current folder.

use std::path::Path;

use rusqlite::OptionalExtension;

use crate::catchup::{self, Repo};
use crate::failure::Failure;
use crate::store::Store;

/// What a command means.
#[derive(Debug, Clone)]
pub enum Meant {
    /// One thread, by id.
    Thread(String),
    /// A whole repo, when no thread is meant.
    Repo(Repo),
    /// Nothing: the current folder is in no managed repo.
    Nothing,
}

/// The repo whose main folder, or one of whose open workspaces, holds
/// `cwd`.
pub fn current_repo(store: &Store, cwd: &Path) -> Result<Option<Repo>, Failure> {
    let cwd = std::fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf());
    let repos = catchup::repos(store)?;
    if let Some(repo) = repos.iter().find(|repo| cwd.starts_with(&repo.root_path)) {
        return Ok(Some(repo.clone()));
    }
    let Some(thread) = workspace_thread(store, &cwd)? else {
        return Ok(None);
    };
    let repo_id: String = store
        .reader()
        .query_row(
            "SELECT repo_id FROM threads WHERE thread_id = ?1",
            [&thread],
            |row| row.get(0),
        )
        .map_err(db("find a thread's repo"))?;
    Ok(repos.into_iter().find(|repo| repo.repo_id == repo_id))
}

/// Works out what a command means. `arg` is its `<thread>` argument.
///
/// A name or id that matches nothing fails with code 2 and suggests
/// `kk ls`.
pub fn resolve(store: &Store, arg: Option<&str>, cwd: &Path) -> Result<Meant, Failure> {
    let repo = current_repo(store, cwd)?;
    if let Some(arg) = arg {
        return by_word(store, repo.as_ref(), arg).map(Meant::Thread);
    }
    if let Some(id) = std::env::var("KIKI_THREAD")
        .ok()
        .filter(|id| !id.is_empty())
        && exists(store, &id)?
    {
        return Ok(Meant::Thread(id));
    }
    let cwd = std::fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf());
    if let Some(id) = workspace_thread(store, &cwd)? {
        return Ok(Meant::Thread(id));
    }
    Ok(match repo {
        Some(repo) => Meant::Repo(repo),
        None => Meant::Nothing,
    })
}

/// Like [`resolve`], for a command that needs one thread: anything else
/// fails with code 2 and suggests `kk ls`.
pub fn one(store: &Store, arg: Option<&str>, cwd: &Path, command: &str) -> Result<String, Failure> {
    match resolve(store, arg, cwd)? {
        Meant::Thread(id) => Ok(id),
        _ => Err(Failure::new(
            2,
            "no_thread",
            format!("{command} needs a thread: name one, or run it in a thread's folder"),
        )
        .with_next("kk ls")),
    }
}

/// A name in the current repo, where an open thread wins over a closed one
/// with the same name, or else a `thread_id`.
fn by_word(store: &Store, repo: Option<&Repo>, word: &str) -> Result<String, Failure> {
    let conn = store.reader();
    if let Some(repo) = repo {
        let found: Option<String> = conn
            .query_row(
                "SELECT thread_id FROM threads WHERE repo_id = ?1 AND slug = ?2
                 ORDER BY lifecycle IN ('closed','failed'), created_at DESC LIMIT 1",
                [&repo.repo_id, word],
                |row| row.get(0),
            )
            .optional()
            .map_err(db("find a thread by name"))?;
        if let Some(id) = found {
            return Ok(id);
        }
    }
    if exists(store, word)? {
        return Ok(word.to_string());
    }
    let place = if repo.is_some() {
        "in this repo"
    } else {
        "here; outside a repo, use its thread_id"
    };
    Err(
        Failure::new(2, "no_thread", format!("there is no thread {word} {place}"))
            .with_next("kk ls"),
    )
}

fn exists(store: &Store, thread_id: &str) -> Result<bool, Failure> {
    store
        .reader()
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM threads WHERE thread_id = ?1)",
            [thread_id],
            |row| row.get(0),
        )
        .map_err(db("look for a thread"))
}

/// The open thread whose workspace holds `cwd`, which has its links
/// resolved, as saved paths do.
fn workspace_thread(store: &Store, cwd: &Path) -> Result<Option<String>, Failure> {
    let conn = store.reader();
    let mut statement = conn
        .prepare(
            "SELECT thread_id, workspace_path FROM threads
             WHERE lifecycle NOT IN ('closed','failed')",
        )
        .map_err(db("list workspaces"))?;
    let rows: Vec<(String, String)> = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .map_err(db("list workspaces"))?
        .collect::<Result<_, _>>()
        .map_err(db("list workspaces"))?;
    Ok(rows
        .into_iter()
        .find(|(_, folder)| cwd.starts_with(folder))
        .map(|(id, _)| id))
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
