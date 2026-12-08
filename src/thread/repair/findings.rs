//! The saved results of the deep repair checks ([`super::deep`]).
//!
//! Asking jj and Rex is slow, so `kk ls` and the attention list must not
//! do it. Instead the watcher, `kk watch`, runs the checks on its timer
//! and when Rex sends an event. It saves each problem it finds in the
//! `repair_findings` table, with the time of the check. `kk ls` and the
//! attention list read that table and show the time, like a note on a
//! door that says when someone last looked inside. With no watcher
//! running, nothing new shows. `kk repair` still checks live before it
//! fixes anything (D-0037).
//!
//! A later check that no longer finds a problem deletes its row. A check
//! that could not run, say because Rex did not answer, keeps the old row
//! and its old time, so the time says how fresh it is.

use rusqlite::{Connection, params};

use super::deep;
use crate::catchup;
use crate::failure::Failure;
use crate::operations::Context;
use crate::store::Store;

/// One saved problem.
#[derive(Debug, Clone)]
pub struct Finding {
    pub thread_id: String,
    pub kind: &'static str,
    pub what: String,
    /// When a check first found it, in milliseconds since 1970.
    pub found_at: i64,
    /// When the newest check that still found it ran.
    pub checked_at: i64,
}

/// Runs the deep checks for every repo and saves what they find. The
/// watcher calls this.
pub fn check_and_save(cx: &Context<'_>, store: &mut Store) -> Result<(), Failure> {
    let repos = catchup::repos(store)?;
    let checked = deep::check(cx, store, &repos, None)?;
    let now = cx.now();
    store.write(|tx| {
        for (thread_id, check) in &checked.done {
            for kind in deep::kinds_of(check) {
                let found = checked.problems.iter().find(|problem| {
                    problem.kind == *kind && problem.thread_id.as_deref() == Some(thread_id)
                });
                match found {
                    Some(problem) => tx.execute(
                        "INSERT INTO repair_findings
                           (thread_id, problem, detail, found_at, checked_at)
                         VALUES (?1, ?2, ?3, ?4, ?4)
                         ON CONFLICT (thread_id, problem) DO UPDATE
                           SET detail = excluded.detail, checked_at = excluded.checked_at",
                        params![thread_id, kind, problem.what, now],
                    ),
                    None => tx.execute(
                        "DELETE FROM repair_findings WHERE thread_id = ?1 AND problem = ?2",
                        params![thread_id, kind],
                    ),
                }
                .map_err(db("save a repair check"))?;
            }
        }
        // A closed thread has nothing left to repair.
        tx.execute(
            "DELETE FROM repair_findings WHERE thread_id IN (SELECT thread_id FROM threads
               WHERE lifecycle NOT IN ('active','proposed','arrived'))",
            [],
        )
        .map_err(db("forget the checks of closed threads"))?;
        Ok(())
    })
}

/// The saved problems of one repo's open threads, oldest first.
pub fn saved(conn: &Connection, repo_id: &str) -> Result<Vec<Finding>, Failure> {
    let mut statement = conn
        .prepare(
            "SELECT f.thread_id, f.problem, f.detail, f.found_at, f.checked_at
             FROM repair_findings f JOIN threads t USING (thread_id)
             WHERE t.repo_id = ?1 AND t.lifecycle IN ('active','proposed','arrived')
             ORDER BY f.found_at, f.thread_id, f.problem",
        )
        .map_err(db("read the saved repair checks"))?;
    let rows = statement
        .query_map([repo_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
            ))
        })
        .map_err(db("read the saved repair checks"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(db("read the saved repair checks"))?;
    Ok(rows
        .into_iter()
        .filter_map(|(thread_id, kind, what, found_at, checked_at)| {
            let kind = ["workspace_unknown", "terminal_missing", "two_terminals"]
                .into_iter()
                .find(|known| *known == kind)?;
            Some(Finding {
                thread_id,
                kind,
                what,
                found_at,
                checked_at,
            })
        })
        .collect())
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
