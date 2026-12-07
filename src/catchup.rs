//! Catch-up: compares the world with the database, and finishes or undoes
//! interrupted work. Every command and hook runs it first. See
//! `docs/reference/book/13-architecture/op-log-watcher.md`.
//!
//! Only the first read is built so far: jj's newest operation. Comparing it
//! with what kiki last saw comes with `kk init`, which registers repos.

use std::path::Path;

use crate::outside::jj;

/// What catch-up found when it looked for jj's newest operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewestOperation {
    /// `dir` is not inside a jj repository.
    NoRepo,
    /// The one newest operation, by its id.
    One(String),
    /// None, or several at once, or a folder kiki could not read.
    ///
    /// Several heads are normal for an instant, until the next jj command
    /// joins them. The op-log-watcher chapter says how kiki joins them
    /// itself, under the repo lock, which does not exist yet. Until then,
    /// catch-up leaves the repo for the next caller.
    Unclear,
}

/// Finds jj's newest operation for the repository that holds `dir`.
///
/// It only lists a folder and runs no jj, so a hook with nothing to do
/// stays fast. See
/// `docs/reference/book/13-architecture/op-log-watcher.md#cost`.
pub fn newest_operation(dir: &Path) -> NewestOperation {
    let Some(heads) = jj::op_heads_dir(dir) else {
        return NewestOperation::NoRepo;
    };
    match jj::list_op_heads(&heads) {
        Ok(mut ids) if ids.len() == 1 => NewestOperation::One(ids.remove(0)),
        _ => NewestOperation::Unclear,
    }
}
