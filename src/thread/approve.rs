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
///
/// `shown` is the tip on the TUI's card. With one, kiki refuses with code
/// 4 and changes nothing if the tip is another now. `kk approve` passes
/// none, and approves the tip it prints.
pub fn approve(
    cx: &Context<'_>,
    store: &mut Store,
    cwd: &Path,
    arg: &str,
    reject: Option<&str>,
    shown: Option<&str>,
) -> Result<Approved, Failure> {
    let thread_id = which::one(store, Some(arg), cwd, "kk approve")?;
    let thread = crate::arrive::thread(store.reader(), &thread_id)?
        .ok_or_else(|| Failure::new(2, "no_thread", format!("there is no thread {arg}")))?;
    let now = cx.now();
    let arrival = match reject {
        Some(why) => crate::arrive::reject(store, &thread, why, shown, now)?,
        None => crate::arrive::approve(store, &thread, shown, now)?,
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

/// What the TUI's approval card shows: the work that waits, and how to
/// see it (`docs/reference/book/10-interface/spec.md#approvals`).
#[derive(Debug, Clone)]
pub struct Card {
    pub thread_id: String,
    pub name: String,
    /// The parent thread's name, or `trunk`.
    pub into: String,
    /// The exact tip that an approval would cover.
    pub tip: String,
    pub base: String,
    /// The first line of each revision's description, oldest first.
    pub revisions: Vec<String>,
    pub files: usize,
    pub added: u64,
    pub removed: u64,
    /// Each check at this tip and how its newest try stands, such as
    /// `("cargo test", "passed")`.
    pub checks: Vec<(String, String)>,
    /// `human` or `pr`. With `pr` the decision is made on GitHub.
    pub approval: String,
    /// The pull request's address, once there is one.
    pub pr_url: Option<String>,
}

/// Reads the card for the thread's proposed work. Refuses with code 4,
/// as `kk approve` does, when nothing waits for the owner.
pub fn card(cx: &Context<'_>, store: &Store, thread_id: &str) -> Result<Card, Failure> {
    let conn = store.reader();
    let thread = crate::arrive::thread(conn, thread_id)?
        .ok_or_else(|| Failure::new(2, "no_thread", format!("there is no thread {thread_id}")))?;
    let arrival = crate::arrive::open_of(conn, thread_id)?
        .filter(|arrival| {
            arrival.approval == "pr"
                || (arrival.approval == "human" && arrival.state == "waiting_approval")
        })
        .ok_or_else(|| crate::arrive::not_waiting(&thread))?;
    let into = match &arrival.target_id {
        Some(target) => crate::arrive::thread(conn, target)?
            .map_or_else(|| "its parent".to_string(), |parent| parent.slug),
        None => "trunk".to_string(),
    };
    let range = format!("{}..{}", arrival.base, arrival.tip);
    let revisions = crate::update::read(
        cx,
        &thread.root,
        &[
            "log",
            "--no-graph",
            "--reversed",
            "-r",
            &range,
            "-T",
            r#"if(description, description.first_line(), "(no description)") ++ "\n""#,
        ],
    )?
    .lines()
    .map(str::to_string)
    .collect();
    let files = crate::update::diff_paths(cx, &thread.root, &arrival.base, &arrival.tip)?.len();
    let (added, removed) = line_counts(cx, &thread.root, &arrival.base, &arrival.tip);
    let mut statement = conn
        .prepare(
            "SELECT position, command, state FROM arrival_checks
             WHERE arrival_id = ?1 AND tip = ?2 ORDER BY position, try",
        )
        .map_err(crate::arrive::db("read the checks"))?;
    let tries: Vec<(i64, String, String)> = statement
        .query_map([&arrival.arrival_id, &arrival.tip], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .map_err(crate::arrive::db("read the checks"))?
        .collect::<Result<_, _>>()
        .map_err(crate::arrive::db("read the checks"))?;
    // Rows come in order of position, then try, so a later try of the same
    // check replaces the earlier one.
    let mut by_position: Vec<(i64, String, String)> = Vec::new();
    for found in tries {
        match by_position.last_mut() {
            Some(last) if last.0 == found.0 => *last = found,
            _ => by_position.push(found),
        }
    }
    let checks = by_position
        .into_iter()
        .map(|(_, command, state)| (command, state))
        .collect();
    let pr_url: Option<String> = conn
        .query_row(
            "SELECT pr_url FROM arrivals WHERE arrival_id = ?1",
            [&arrival.arrival_id],
            |row| row.get(0),
        )
        .map_err(crate::arrive::db("read the pull request"))?;
    Ok(Card {
        thread_id: thread.thread_id,
        name: thread.slug,
        into,
        tip: arrival.tip,
        base: arrival.base,
        revisions,
        files,
        added,
        removed,
        checks,
        approval: arrival.approval,
        pr_url,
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
