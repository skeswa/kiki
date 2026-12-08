//! Notices when a child thread is `behind` its parent, and writes the
//! waiting base update for it. See
//! `docs/reference/book/05-cascade.md#what-starts-an-update` and
//! `docs/reference/book/13-architecture/schema.md#base_updates`.
//!
//! A child sits on its parent's finished tip. When the parent finishes
//! another revision, the child should move up onto it. Catch-up only
//! writes down that a move is due: one `waiting` row in `base_updates`.
//! The update module runs it later, at a safe moment, and owns every state
//! after `waiting`. The two meet only in that table.
//!
//! Like a ticket in a queue, each thread holds at most one waiting row. A
//! newer target only changes the ticket's `to_commit`, so a parent that
//! finishes three revisions moves its child once, straight to the third
//! (`05-cascade.md#waiting-updates-merge`). Once an update has started,
//! its target is fixed, and a later change makes a second, waiting row.
//!
//! Trunk is a parent too (`05-cascade.md#trunk`). When a fetch moves
//! trunk, each root thread that is not pinned gets a waiting update onto
//! trunk's newest commit. Only root threads follow trunk directly: the
//! threads above one are rebuilt by jj when it moves, and then wait for
//! the Rewritten shape.
//!
//! Landing detection runs first (`05-cascade.md#what-starts-an-update`),
//! so a thread whose work trunk already holds is not moved onto its own
//! squash. A root thread that waits for its landing test gets no trunk
//! update yet. A thread that sits on a revision that landed, as one with
//! newer work, or a child whose parent landed, sits in effect on the trunk
//! commit that holds it. So does a child that sits on an older revision
//! of a parent that landed before the child moved up. Such a thread moves
//! onto trunk from there: onto that commit if it is pinned, or else onto
//! trunk's newest commit, which the book allows as one move
//! (`07-publishing.md#a-worked-example`).
//! See [`crate::arrive::landing`].
//!
//! A root thread whose work was pushed for a pull request follows no
//! trunk update while the pull request is open, so its reviewers see a
//! branch that holds still ([`crate::arrive::pull_request`]).

use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::json;

use crate::chain::Chains;
use crate::failure::Failure;
use crate::store::{Event, new_id, record_event};

/// What one child needs, worked out from the chains.
#[derive(Debug, PartialEq, Eq)]
struct Due {
    /// `move` or `rewritten`.
    shape: &'static str,
    to: String,
}

/// Writes, changes, or drops the waiting update of each child thread in
/// the repo `repo_id`, from the chains catch-up just saved. It runs inside
/// catch-up's own transaction, so each change gets one event however many
/// callers noticed it.
pub(crate) fn record(
    tx: &Transaction<'_>,
    repo_id: &str,
    now: i64,
    chains: &Chains,
    trunk: Option<&str>,
) -> Result<(), Failure> {
    follow_trunk(tx, repo_id, now, chains, trunk)?;
    let children: Vec<(String, String, String, String)> = {
        let mut statement = tx
            .prepare(&format!(
                "SELECT t.thread_id, t.parent_id, t.synced_base, p.slug
                 FROM threads t JOIN threads p ON p.thread_id = t.parent_id
                 WHERE t.repo_id = ?1 AND t.lifecycle IN ('active','proposed')
                   -- A child that is folding into its parent moves the
                   -- parent onto its own tip; it is not behind it.
                   AND NOT EXISTS (SELECT 1 FROM arrivals a
                     WHERE a.thread_id = t.thread_id AND a.state = 'moving')
                   AND NOT EXISTS ({FOLDING_INTO})
                 ORDER BY t.created_at, t.thread_id"
            ))
            .map_err(db("list the child threads"))?;
        statement
            .query_map([repo_id], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .map_err(db("list the child threads"))?
            .collect::<Result<_, _>>()
            .map_err(db("list the child threads"))?
    };
    let moving_off: std::collections::HashMap<String, (String, String)> =
        crate::cleanup::children::moving_children(tx, repo_id)?
            .into_iter()
            .collect();
    for (thread_id, parent_id, synced_base, parent_slug) in children {
        let (Some(child), Some(parent)) = (chains.get(&thread_id), chains.get(&parent_id)) else {
            continue;
        };
        set_held(tx, &thread_id, None)?;
        if let Some((closing_id, base)) = moving_off.get(&thread_id)
            && *closing_id == parent_id
        {
            let ids = (thread_id.as_str(), closing_id.as_str());
            move_off(tx, repo_id, now, ids, base, &synced_base, child, parent)?;
            continue;
        }
        // A diverged chain cannot be read safely, so kiki waits for
        // `kk repair` (`05-cascade.md#what-starts-an-update`). A parent
        // whose remembered tip is above its `@`, as after `jj edit`, keeps
        // its children where they are (`03-threads.md#finished-revisions`).
        if child.diverged.is_some() || parent.diverged.is_some() || parent.tip_above {
            continue;
        }
        // With nothing finished, the parent's finished tip is its own base:
        // the commit its lowest revision sits on.
        let (Some(target), Some(on)) = (
            parent.tip.as_ref().or(parent.sits_on.as_ref()),
            &child.sits_on,
        ) else {
            continue;
        };
        // A child that sits above its parent's finished tip, as when a
        // revision beneath it now has a conflict, waits until the parent
        // fixes it (`05-cascade.md#a-conflict-in-the-middle`). Moving it down
        // would take work out from under it. jj rebuilt it already, so it
        // shows as `behind`, with the reason that `kk status` and `kk sync`
        // give.
        let tip_at = parent
            .revisions
            .iter()
            .position(|revision| revision.commit == *target)
            .unwrap_or(parent.revisions.len());
        let sits_at = parent
            .revisions
            .iter()
            .position(|revision| revision.commit == *on);
        if let Some(at) = sits_at.filter(|at| *at < tip_at) {
            let below = &parent.revisions[at..];
            let why = match below.iter().find(|revision| revision.conflict) {
                Some(_) => format!("it waits for {parent_slug} to fix its conflict"),
                None => format!(
                    "it waits for {parent_slug} to finish {} again",
                    crate::chain::short(on)
                ),
            };
            set_held(tx, &thread_id, Some(&why))?;
            let due = (*on != synced_base || child.stale).then(|| Due {
                shape: "rewritten",
                to: on.clone(),
            });
            settle(tx, repo_id, &thread_id, &synced_base, due, now)?;
            continue;
        }
        let due = if on != target {
            // The parent finished more: move the child's revisions up.
            Some(Due {
                shape: "move",
                to: target.clone(),
            })
        } else if *on != synced_base || child.stale {
            // jj already rebuilt the child on a rewritten base, or rewrote
            // a revision of its own chain, but its folder still holds the
            // old files: the workspace is stale.
            Some(Due {
                shape: "rewritten",
                to: on.clone(),
            })
        } else {
            None
        };
        settle(tx, repo_id, &thread_id, &synced_base, due, now)?;
    }
    Ok(())
}

/// A child of a kept thread that is closing moves onto that thread's own
/// base, taking only its own revisions ([`crate::cleanup::children`]).
/// Like any update, it waits as a `waiting` row for a safe moment. Once
/// the child sits there, it becomes a child of the closing thread's
/// parent. If its move left a conflict, the close stops.
#[allow(clippy::too_many_arguments)]
fn move_off(
    tx: &Transaction<'_>,
    repo_id: &str,
    now: i64,
    (thread_id, closing_id): (&str, &str),
    base: &str,
    synced_base: &str,
    child: &crate::chain::Chain,
    closing: &crate::chain::Chain,
) -> Result<(), Failure> {
    if child.diverged.is_some() || closing.diverged.is_some() {
        return Ok(());
    }
    let Some(on) = &child.sits_on else {
        return Ok(());
    };
    if on != base {
        let due = Due {
            shape: "move",
            to: base.to_string(),
        };
        return settle(tx, repo_id, thread_id, synced_base, Some(due), now);
    }
    // It sits on the base. Its update may still be at its last steps, or
    // in recovery: then it is not done moving yet.
    if crate::cleanup::children::updating(tx, thread_id)? {
        return Ok(());
    }
    settle(tx, repo_id, thread_id, synced_base, None, now)?;
    crate::cleanup::children::moved_off(tx, repo_id, thread_id, closing_id, now)?;
    if child.conflicted {
        let slug: String = tx
            .query_row(
                "SELECT slug FROM threads WHERE thread_id = ?1",
                [thread_id],
                |row| row.get(0),
            )
            .map_err(db("read the child"))?;
        crate::cleanup::children::stop(tx, repo_id, closing_id, &slug, now)?;
    }
    Ok(())
}

/// The `meta` key that says why a child waits for its parent, if it does.
/// [`crate::update::due`] reads it and holds the update back.
pub fn held_key(thread_id: &str) -> String {
    format!("held.{thread_id}")
}

/// A fold that is moving thread `t` onto its helper's tip. Until it ends,
/// `t`'s folder may look stale or rewritten, and the fold itself finishes
/// the move, so no other update is due (`crate::arrive::fold`).
const FOLDING_INTO: &str = "SELECT 1 FROM operations o WHERE o.kind = 'arrive'
    AND o.state IN ('running','undoing','stuck')
    AND json_extract(o.plan, '$.parent_id') = t.thread_id";

/// Writes down, or forgets, why a child waits for its parent.
fn set_held(tx: &Transaction<'_>, thread_id: &str, why: Option<&str>) -> Result<(), Failure> {
    match why {
        Some(why) => crate::store::set_meta(tx, &held_key(thread_id), why),
        None => {
            tx.execute("DELETE FROM meta WHERE key = ?1", [held_key(thread_id)])
                .map_err(db("forget why a child waits"))?;
            Ok(())
        }
    }
}

/// Writes, changes, or drops the waiting trunk update of each root thread.
fn follow_trunk(
    tx: &Transaction<'_>,
    repo_id: &str,
    now: i64,
    chains: &Chains,
    trunk: Option<&str>,
) -> Result<(), Failure> {
    let roots: Vec<(String, String, bool)> = {
        let mut statement = tx
            .prepare(&format!(
                "SELECT t.thread_id, t.synced_base, t.pinned FROM threads t
                 WHERE t.repo_id = ?1 AND t.parent_id IS NULL
                   AND t.lifecycle IN ('active','proposed')
                   AND NOT EXISTS ({FOLDING_INTO})
                   -- Pushed for a pull request: the branch holds still for
                   -- its reviewers (`07-publishing.md#pull-requests`).
                   AND NOT {pushed}
                 ORDER BY t.created_at, t.thread_id",
                pushed = crate::arrive::pull_request::pushed_condition()
            ))
            .map_err(db("list the root threads"))?;
        statement
            .query_map([repo_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .map_err(db("list the root threads"))?
            .collect::<Result<_, _>>()
            .map_err(db("list the root threads"))?
    };
    let untested = crate::arrive::landing::waiting_for_test(tx, repo_id, trunk, chains)?;
    for (thread_id, synced_base, pinned) in roots {
        let Some(chain) = chains.get(&thread_id) else {
            continue;
        };
        if chain.diverged.is_some() {
            continue;
        }
        let Some(on) = &chain.sits_on else {
            continue;
        };
        // Its waiting row, if any, stays as it is until the test is done.
        if untested.contains(&thread_id) {
            continue;
        }
        // It sits on a landed revision, or on work below one, as a child
        // that had not yet moved up when its parent landed. The chain
        // counts only a landing that trunk still holds; after a force-push
        // that dropped it, the thread stays where it is.
        if let Some(holds) = chain.landed_in.as_ref() {
            let to = match trunk {
                Some(trunk) if !pinned => trunk,
                _ => holds.as_str(),
            };
            let due = Due {
                shape: "move",
                to: to.to_string(),
            };
            settle(tx, repo_id, &thread_id, &synced_base, Some(due), now)?;
            continue;
        }
        // A thread that sits on an older trunk commit moves up to the
        // newest. One that sits somewhere trunk does not reach, as after
        // a fetch that rewound trunk, stays where it is: kiki never
        // guesses (`02-invariants.md#kiki-never-guesses`).
        let moves = trunk.filter(|trunk| *trunk != on && chain.sits_on_trunk && !pinned);
        let due = match moves {
            Some(trunk) => Some(Due {
                shape: "move",
                to: trunk.to_string(),
            }),
            // jj rebuilt the thread somewhere else, as after a `jj rebase`
            // by hand, or rewrote one of its own revisions, so its folder
            // is stale.
            None if *on != synced_base || chain.stale => Some(Due {
                shape: "rewritten",
                to: on.clone(),
            }),
            None => None,
        };
        settle(tx, repo_id, &thread_id, &synced_base, due, now)?;
    }
    Ok(())
}

/// Makes the thread's waiting row match `due`.
fn settle(
    tx: &Transaction<'_>,
    repo_id: &str,
    thread_id: &str,
    synced_base: &str,
    due: Option<Due>,
    now: i64,
) -> Result<(), Failure> {
    let started: Option<String> = tx
        .query_row(
            "SELECT to_commit FROM base_updates
             WHERE thread_id = ?1 AND state IN ('updating','recovery')",
            [thread_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("read a started update"))?;
    let waiting: Option<(String, String, String)> = tx
        .query_row(
            "SELECT update_id, shape, to_commit FROM base_updates
             WHERE thread_id = ?1 AND state = 'waiting'",
            [thread_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(db("read a waiting update"))?;
    // An update that has started already goes to this target, so nothing
    // more is due.
    let due = due.filter(|due| started.as_deref() != Some(due.to.as_str()));
    let event = |kind: &str, detail| {
        record_event(
            tx,
            &Event {
                at: now,
                repo_id: Some(repo_id),
                thread_id: Some(thread_id),
                actor: "kiki",
                kind,
                level: "silent",
                detail,
            },
        )
    };
    match (due, waiting) {
        (None, None) => {}
        // The base went back to where the child sits, as after the parent
        // abandoned its newest revision. A waiting row has touched no
        // file, so it is safe to drop.
        (None, Some((update_id, _, to))) => {
            tx.execute(
                "DELETE FROM base_updates WHERE update_id = ?1 AND state = 'waiting'",
                [&update_id],
            )
            .map_err(db("drop a waiting update"))?;
            event(
                "update_dropped",
                json!({ "update_id": update_id, "to": to }),
            )?;
        }
        (Some(due), None) => {
            // While one update runs, the next starts where it ends.
            let from = started.unwrap_or_else(|| synced_base.to_string());
            let update_id = new_id();
            tx.execute(
                "INSERT INTO base_updates (update_id, thread_id, shape, from_commit, to_commit,
                   state, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'waiting', ?6)",
                params![update_id, thread_id, due.shape, from, due.to, now],
            )
            .map_err(db("write a waiting update"))?;
            event(
                "update_waiting",
                json!({
                    "update_id": update_id,
                    "shape": due.shape,
                    "from": from,
                    "to": due.to,
                }),
            )?;
        }
        (Some(due), Some((update_id, shape, to))) => {
            if shape == due.shape && to == due.to {
                return Ok(());
            }
            tx.execute(
                "UPDATE base_updates SET shape = ?1, to_commit = ?2
                 WHERE update_id = ?3 AND state = 'waiting'",
                params![due.shape, due.to, update_id],
            )
            .map_err(db("change a waiting update"))?;
            event(
                "update_retargeted",
                json!({
                    "update_id": update_id,
                    "shape": due.shape,
                    "from": to,
                    "to": due.to,
                }),
            )?;
        }
    }
    Ok(())
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
