//! Making a child independent of its parent: `kk detach`. See
//! `docs/reference/book/03-threads.md#detaching` and
//! `docs/reference/book/09-commands.md#kk-detach`.
//!
//! No file and no revision changes. Only the thread's row does: its base
//! becomes the trunk commit beneath its whole chain, and it remembers its
//! old parent (`detached_from`) and where its own revisions begin
//! (`detached_at_commit`). The revisions that came from the old parent
//! are now part of its chain. They are below `detached_at_commit`, so
//! kiki knows them and does not call the thread `diverged`
//! ([`crate::chain`]).

use std::path::Path;

use rusqlite::{OptionalExtension, params};
use serde_json::json;

use super::done::take;
use super::{view, which};
use crate::catchup::Repo;
use crate::chain;
use crate::failure::Failure;
use crate::operations::locks::{COMMAND_WAIT, Held};
use crate::operations::{self, Context};
use crate::outside::jj;
use crate::store::{Event, Store, record_event};

/// What `kk detach` did.
#[derive(Debug, Clone)]
pub struct Detached {
    pub thread_id: String,
    pub repo: Repo,
    pub from: String,
    /// The trunk commit that is now the base.
    pub base: String,
    /// How many revisions came from the old parent.
    pub taken_over: usize,
}

/// Detaches the thread meant by `thread`, as `kk detach` does.
pub fn detach(
    cx: &Context<'_>,
    store: &mut Store,
    cwd: &Path,
    thread: Option<&str>,
) -> Result<Detached, Failure> {
    crate::caller::require_owner("kk detach")?;
    let thread_id = which::one(store, thread, cwd, "kk detach")?;
    detach_thread(cx, store, thread_id, None, "owner")
}

/// Detaches a `diverged` child, as `kk repair <thread> --choose detach`
/// does. `reason` is why it was diverged when repair showed it. Under the
/// lock, the chain must still be diverged for that same reason, or
/// nothing is done (exit code 4).
pub(crate) fn detach_diverged(
    cx: &Context<'_>,
    store: &mut Store,
    thread_id: &str,
    reason: &str,
    actor: &str,
) -> Result<Detached, Failure> {
    detach_thread(cx, store, thread_id.to_string(), Some(reason), actor)
}

fn detach_thread(
    cx: &Context<'_>,
    store: &mut Store,
    thread_id: String,
    diverged: Option<&str>,
    actor: &str,
) -> Result<Detached, Failure> {
    let row = view::row(store.reader(), &thread_id)?
        .ok_or_else(|| Failure::new(2, "no_thread", format!("there is no thread {thread_id}")))?;
    let Some(parent_id) = row.parent_id.clone() else {
        return Err(Failure::new(
            4,
            "on_trunk",
            format!("{} already sits on trunk", row.slug),
        ));
    };
    let repo = super::close::repo_of(store, &row.repo_id)?;
    let depth = operations::depth(store, &thread_id)?;
    let mut held = Held::new(&cx.locks);
    take(held.thread(&thread_id, depth, COMMAND_WAIT))?;
    // Under the lock, so no update or close can start in between.
    check_not_busy(store, &row)?;

    let heads = jj::list_op_heads(&repo.op_heads_path)
        .map_err(|problem| Failure::outside("jj_unreadable", problem))?;
    let [op] = heads.as_slice() else {
        return Err(Failure::new(
            6,
            "several_heads",
            "jj has several operation heads right now; run kk detach again",
        ));
    };
    let chain = chain::read_thread(cx, store.reader(), &repo.root_path, op, &thread_id)?
        .ok_or_else(|| {
            Failure::new(
                4,
                "workspace_missing",
                format!("jj does not list the workspace of {}", row.slug),
            )
            .with_next(format!("kk repair {}", row.slug))
        })?;
    if chain.diverged.as_deref() != diverged
        && let Some(expected) = diverged
    {
        return Err(Failure::new(
            4,
            "changed",
            format!(
                "{} is no longer diverged because {expected}, so nothing was done",
                row.slug
            ),
        ));
    }
    if let Some(why) = &chain.diverged
        && diverged.is_none()
    {
        return Err(Failure::new(
            4,
            "diverged",
            format!(
                "{} is diverged ({why}); repair it before detaching",
                row.slug
            ),
        )
        .with_next(format!("kk repair {}", row.slug)));
    }
    let (Some((head, _)), Some(own_lowest)) = (&chain.head, chain.revisions.last()) else {
        return Err(Failure::failed(
            "jj_unreadable",
            format!("kiki could not read the chain of {}", row.slug),
        ));
    };
    let (base, base_change, taken_over) = trunk_beneath(cx, &repo, op, head, &own_lowest.commit)?;
    let own_lowest = own_lowest.commit.clone();
    let now = cx.now();
    let parent_name: Option<String> = store
        .reader()
        .query_row(
            "SELECT slug FROM threads WHERE thread_id = ?1",
            [&parent_id],
            |found| found.get(0),
        )
        .optional()
        .map_err(db("read the parent"))?;
    store.write(|tx| {
        let changed = tx
            .execute(
                "UPDATE threads SET parent_id = NULL, detached_from = ?1,
                   detached_at_commit = ?2, synced_base = ?3, base_change = ?4,
                   touched_at = ?5
                 WHERE thread_id = ?6 AND parent_id = ?1",
                params![parent_id, own_lowest, base, base_change, now, thread_id],
            )
            .map_err(db("detach the thread"))?;
        if changed == 0 {
            return Err(Failure::new(
                4,
                "changed",
                format!(
                    "{} changed while kiki detached it; run kk detach again",
                    row.slug
                ),
            ));
        }
        // A waiting update came from the old parent, and touched nothing.
        tx.execute(
            "DELETE FROM base_updates WHERE thread_id = ?1 AND state = 'waiting'",
            [&thread_id],
        )
        .map_err(db("drop the waiting update"))?;
        record_event(
            tx,
            &Event {
                at: now,
                repo_id: Some(&repo.repo_id),
                thread_id: Some(&thread_id),
                actor,
                kind: "detached",
                level: "silent",
                detail: json!({
                    "from": parent_id,
                    "base": base,
                    "detached_at_commit": own_lowest,
                }),
            },
        )?;
        Ok(())
    })?;
    // jj did not change, so catch-up would not read the chain again. Read
    // it now, at the same jj operation, so the row stops saying `diverged`.
    if diverged.is_some() {
        let chains = chain::read_repo(cx, store.reader(), &repo.root_path, op, &repo.repo_id)?;
        let now = cx.now();
        store.write(|tx| chain::record(tx, &repo.repo_id, now, &chains).map(|_| ()))?;
    }
    Ok(Detached {
        thread_id,
        repo,
        from: parent_name.unwrap_or(parent_id),
        base,
        taken_over,
    })
}

/// Refuses while the thread is in the middle of an update or a close.
fn check_not_busy(store: &Store, row: &view::Row) -> Result<(), Failure> {
    let busy = |what: &str| {
        Failure::new(
            4,
            "busy",
            format!(
                "{} is in the middle of {what}; detach it after that",
                row.slug
            ),
        )
    };
    if row.lifecycle == "closing" {
        return Err(busy("a close"));
    }
    if !matches!(row.lifecycle.as_str(), "active" | "proposed") {
        return Err(Failure::new(
            4,
            "not_open",
            format!("{} is {}", row.slug, row.lifecycle),
        ));
    }
    if super::done::open_update(store, &row.thread_id)?.is_some() {
        return Err(busy("an update"));
    }
    let running: Option<String> = store
        .reader()
        .query_row(
            "SELECT kind FROM operations
             WHERE thread_id = ?1 AND state IN ('running','undoing','stuck') LIMIT 1",
            [&row.thread_id],
            |found| found.get(0),
        )
        .optional()
        .map_err(db("read the thread's operations"))?;
    if let Some(kind) = running {
        return Err(busy(&format!("a {kind}")));
    }
    Ok(())
}

/// The newest trunk commit beneath the thread's `@`, its change id, and
/// how many revisions lie between it and the thread's own lowest one.
fn trunk_beneath(
    cx: &Context<'_>,
    repo: &Repo,
    op: &str,
    head: &str,
    own_lowest: &str,
) -> Result<(String, String, usize), Failure> {
    let read = |args: &[&str]| -> Result<String, Failure> {
        Ok(cx
            .outside
            .jj
            .read_at(&repo.root_path, op, args)
            .map_err(|error| error.into_failure("jj_failed"))?
            .stdout_text())
    };
    let revset = format!("heads(::{head} & ::trunk())");
    let found = read(&[
        "log",
        "--no-graph",
        "-r",
        &revset,
        "-T",
        r#"commit_id ++ " " ++ change_id ++ "\n""#,
    ])?;
    let lines: Vec<&str> = found.lines().collect();
    let [line] = lines.as_slice() else {
        return Err(Failure::new(
            4,
            "no_trunk_beneath",
            "kiki found no single trunk commit beneath the thread",
        ));
    };
    let (commit, change) = line
        .split_once(' ')
        .ok_or_else(|| Failure::outside("jj_unreadable", "jj did not show the trunk commit"))?;
    let between = read(&[
        "log",
        "--no-graph",
        "-r",
        &format!("{commit}..{own_lowest} ~ {own_lowest}"),
        "-T",
        r#"commit_id ++ "\n""#,
    ])?;
    Ok((
        commit.to_string(),
        change.to_string(),
        between.lines().count(),
    ))
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
