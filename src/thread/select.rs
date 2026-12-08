//! Naming several threads at once: the thread selector. See
//! `docs/reference/book/09-commands.md#naming-several-threads`.
//!
//! A command that takes several threads reads each of its words in one
//! of four ways, tried in this order:
//!
//! 1. `children`: the open children of the current thread;
//! 2. `cart::`: the thread `cart` and every open thread below it, as
//!    `x::` means "x and its descendants" in jj
//!    (<https://docs.jj-vcs.dev/latest/revsets/#operators>);
//! 3. a thread's name or `thread_id`;
//! 4. a state word from `kk status`, such as `stopped` or `conflicted`:
//!    every open thread of the current repo that is in that state now.
//!
//! A name wins over a state word, so an old thread named `active` is
//! still reachable. A new thread cannot take such a name
//! ([`is_reserved`]). The selector only names threads. Each command keeps
//! its own checks of who may act on them and its own questions.

use std::path::Path;

use super::wait::{self, Word};
use super::which::{self, Meant};
use crate::failure::Failure;
use crate::operations::Context;
use crate::store::Store;

/// The word for the current thread's open children.
pub const CHILDREN: &str = "children";

/// The ending that adds every open thread below the named one.
pub const BELOW: &str = "::";

/// Whether `name` would be read as a selector, so that no new thread may
/// take it.
pub fn is_reserved(name: &str) -> bool {
    name == CHILDREN || Word::parse(name).is_ok()
}

/// `cart` for `cart::`, or `None` for any other word.
pub fn with_all_below(word: &str) -> Option<&str> {
    word.strip_suffix(BELOW).filter(|name| !name.is_empty())
}

/// Whether `words` name exactly one thread by its name or id, or by
/// default. A command then prints one object. For any other words it
/// prints a list, even a list of one, so that a script that passes
/// `children` always reads the same shape.
pub fn names_one(store: &Store, cwd: &Path, words: &[String]) -> bool {
    match words {
        [] => true,
        [word] => {
            word != CHILDREN
                && with_all_below(word).is_none()
                && matches!(which::resolve(store, Some(word), cwd), Ok(Meant::Thread(_)))
        }
        _ => false,
    }
}

/// The threads that `words` name, by id, in the order named and each one
/// once. No words means the current thread, as for every command.
///
/// A word that names nothing fails with code 2. A word that names no
/// thread right now, such as `children` of a thread with none, adds
/// nothing, so the answer may be empty.
pub fn select(
    cx: &Context<'_>,
    store: &Store,
    cwd: &Path,
    words: &[String],
    command: &str,
) -> Result<Vec<String>, Failure> {
    if words.is_empty() {
        return Ok(vec![which::one(store, None, cwd, command)?]);
    }
    let mut ids: Vec<String> = Vec::new();
    for word in words {
        let found = if word == CHILDREN {
            let parent = which::one(store, None, cwd, &format!("{command} {CHILDREN}"))?;
            below(store, &parent, false)?
        } else if let Some(name) = with_all_below(word) {
            let top = which::one(store, Some(name), cwd, command)?;
            let mut all = vec![top.clone()];
            all.extend(below(store, &top, true)?);
            all
        } else {
            match which::resolve(store, Some(word), cwd) {
                Ok(Meant::Thread(id)) => vec![id],
                Ok(_) => Vec::new(),
                Err(no_thread) => match Word::parse(word) {
                    Ok(state) => in_state(cx, store, cwd, state, command)?,
                    Err(_) => return Err(no_thread),
                },
            }
        };
        for id in found {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    Ok(ids)
}

/// The open threads below `parent`, oldest first: its children, and with
/// `deep` their children too, each parent before its own.
fn below(store: &Store, parent: &str, deep: bool) -> Result<Vec<String>, Failure> {
    let conn = store.reader();
    let mut statement = conn
        .prepare(
            "SELECT thread_id FROM threads WHERE parent_id = ?1 AND lifecycle <> 'closed'
             ORDER BY created_at, thread_id",
        )
        .map_err(db("list a thread's children"))?;
    let mut found: Vec<String> = Vec::new();
    let mut next = vec![parent.to_string()];
    while let Some(parent) = next.pop() {
        let children: Vec<String> = statement
            .query_map([&parent], |row| row.get(0))
            .map_err(db("list a thread's children"))?
            .collect::<Result<_, _>>()
            .map_err(db("list a thread's children"))?;
        if deep {
            // Popped from the end, so push the oldest last.
            next.extend(children.iter().rev().cloned());
        }
        found.extend(children);
    }
    Ok(found)
}

/// Every thread of the current repo that is in `state` now. Closed threads
/// count only for the word `closed`.
fn in_state(
    cx: &Context<'_>,
    store: &Store,
    cwd: &Path,
    state: Word,
    command: &str,
) -> Result<Vec<String>, Failure> {
    let Some(repo) = which::current_repo(store, cwd)? else {
        return Err(Failure::new(
            2,
            "no_repo",
            format!(
                "{command} {} needs a repo: run it in a repo's folder",
                state.as_str()
            ),
        )
        .with_next("kk ls"));
    };
    let conn = store.reader();
    let mut statement = conn
        .prepare(
            "SELECT thread_id FROM threads
             WHERE repo_id = ?1 AND (lifecycle <> 'closed' OR ?2)
             ORDER BY created_at, thread_id",
        )
        .map_err(db("list a repo's threads"))?;
    let with_closed = state.as_str() == "closed";
    let ids: Vec<String> = statement
        .query_map(rusqlite::params![repo.repo_id, with_closed], |row| {
            row.get(0)
        })
        .map_err(db("list a repo's threads"))?
        .collect::<Result<_, _>>()
        .map_err(db("list a repo's threads"))?;
    wait::in_state_now(cx, conn, &ids, state)
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
