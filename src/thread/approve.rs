//! `kk approve`: the owner says yes, or no, to proposed work that waits
//! for a `human` approval. See `docs/reference/book/07-publishing.md#approval`
//! and `docs/reference/book/09-commands.md#kk-approve`.
//!
//! An approval names one exact tip. If the agent finishes a new tip, the
//! approval is gone and the gates run again ([`crate::arrive`]).

use std::path::Path;

use super::which;
use crate::failure::Failure;
use crate::operations::Context;
use crate::store::Store;

/// What `kk approve` did.
#[derive(Debug)]
pub struct Approved {
    pub thread_id: String,
    pub name: String,
    /// The exact tip that was approved or rejected.
    pub tip: String,
    pub revisions: usize,
    /// The files that changed between the base and the tip.
    pub files: Vec<String>,
    pub added: u64,
    pub removed: u64,
    pub rejected: bool,
    /// The thread's lifecycle afterwards.
    pub lifecycle: String,
    /// Why a fold still waits, if it does.
    pub waits: Option<String>,
    /// The arrival's state afterwards.
    pub arrival_state: String,
}

/// Approves the thread's waiting tip, or rejects it with `reject` as the
/// reason. After a yes, the arrival goes on at once as far as it can.
pub fn approve(
    cx: &Context<'_>,
    store: &mut Store,
    cwd: &Path,
    arg: &str,
    reject: Option<&str>,
) -> Result<Approved, Failure> {
    let thread_id = which::one(store, Some(arg), cwd, "kk approve")?;
    let thread = crate::arrive::thread(store.reader(), &thread_id)?
        .ok_or_else(|| Failure::new(2, "no_thread", format!("there is no thread {arg}")))?;
    let now = cx.now();
    let arrival = match reject {
        Some(why) => crate::arrive::reject(store, &thread, why, now)?,
        None => crate::arrive::approve(store, &thread, now)?,
    };
    let files: Vec<String> =
        crate::update::diff_paths(cx, &thread.root, &arrival.base, &arrival.tip)?
            .into_iter()
            .collect();
    let revisions = crate::update::commits(
        cx,
        &thread.root,
        &format!("{}..{}", arrival.base, arrival.tip),
    )?
    .len();
    let (added, removed) = line_counts(cx, &thread.root, &arrival.base, &arrival.tip);
    if reject.is_none() {
        crate::arrive::drive_threads(cx, store, std::slice::from_ref(&thread_id), true)?;
    }
    let lifecycle: String = store
        .reader()
        .query_row(
            "SELECT lifecycle FROM threads WHERE thread_id = ?1",
            [&thread_id],
            |row| row.get(0),
        )
        .map_err(crate::arrive::db("read the thread"))?;
    let waits = crate::store::meta(store.reader(), &format!("fold_waits.{thread_id}"))?;
    let arrival_state = crate::arrive::load(store, &arrival.arrival_id)?
        .map(|now| now.state)
        .unwrap_or_default();
    Ok(Approved {
        thread_id,
        name: thread.slug,
        tip: arrival.tip,
        revisions,
        files,
        added,
        removed,
        rejected: reject.is_some(),
        lifecycle,
        waits,
        arrival_state,
    })
}

/// Lines added and removed between two commits, from the last line of
/// `jj diff --stat`, such as `4 files changed, 61 insertions(+), 12
/// deletions(-)`. Zeros if jj says something else.
fn line_counts(cx: &Context<'_>, root: &Path, from: &str, to: &str) -> (u64, u64) {
    let Ok(out) = crate::update::read(cx, root, &["diff", "--stat", "--from", from, "--to", to])
    else {
        return (0, 0);
    };
    let last = out.lines().last().unwrap_or_default();
    let count = |word: &str| -> u64 {
        last.split(',')
            .find(|part| part.contains(word))
            .and_then(|part| part.split_whitespace().next())
            .and_then(|number| number.parse().ok())
            .unwrap_or(0)
    };
    (count("insertion"), count("deletion"))
}
