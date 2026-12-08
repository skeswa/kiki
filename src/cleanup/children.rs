//! Moving a kept thread's children off it before its cleanup. See
//! "Children, when the thread is kept" in
//! `docs/reference/book/03-threads.md#closing-a-thread`.
//!
//! When `kk close tests --keep` keeps work that has children, such as
//! `docs`, the children first move onto the base of `tests`, taking only
//! their own revisions. Like moving a box of books off a shelf before the
//! shelf goes away, the shelf stays up until the last box is off.
//!
//! 1. `kk close` makes a trial copy of each child on that base and throws
//!    it away. If any copy has a conflict, it refuses and moves nothing.
//! 2. It saves the cleanup plan under [`key`] and makes `tests`
//!    `closing`, in one transaction ([`begin`]).
//! 3. Catch-up gives each child an ordinary waiting base update onto that
//!    base ([`crate::catchup::behind`]). It runs at the child's safe
//!    moment: save, move, prove, as every update does.
//! 4. Once a child sits on the base, catch-up makes it a child of the
//!    parent of `tests`, or a root thread ([`moved_off`]).
//! 5. When no child is left, the watcher, or `kk close tests` run again,
//!    begins the usual cleanup ([`finish_all`]).
//!
//! If a real move still conflicts, the close stops: `tests` is `active`
//! again, and the child keeps its moved revisions, which show
//! `conflicted` ([`stop`]).
//!
//! No step here is a journaled operation of its own. Step 2 is one
//! transaction, each move is the update's own operation, and the cleanup
//! is the cleanup operation. So a crash anywhere leaves either the closing
//! state, which the next catch-up goes on from, or one of those
//! operations, which catch-up finishes or undoes.

use std::path::PathBuf;

use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::{Value, json};

use super::Plan;
use crate::failure::Failure;
use crate::operations::locks::{CATCH_UP_WAIT, Held};
use crate::operations::{self, Context, Outcome};
use crate::store::{Event, Store, record_event};

/// The `meta` key that holds the cleanup plan of a thread whose children
/// are moving off it. Its presence is what makes a `closing` thread with
/// no operation wait for its children.
pub fn key(thread_id: &str) -> String {
    format!("keep_children.{thread_id}")
}

/// Makes the thread `closing` and saves its cleanup plan, so it waits for
/// its children to move off onto `base`, the commit the thread sits on.
/// `from` is the lifecycle it must be in now. Returns false if the thread
/// was no longer in `from`.
#[allow(clippy::too_many_arguments)]
pub fn begin(
    tx: &Transaction<'_>,
    thread_id: &str,
    from: &str,
    plan: &Plan,
    base: &str,
    actor: &str,
    children: &[String],
    now: i64,
) -> Result<bool, Failure> {
    let changed = tx
        .execute(
            "UPDATE threads SET lifecycle = 'closing', touched_at = ?1
             WHERE thread_id = ?2 AND lifecycle = ?3",
            params![now, thread_id, from],
        )
        .map_err(db("start closing the thread"))?;
    if changed == 0 {
        return Ok(false);
    }
    let saved = json!({
        "how": plan.how,
        "covered_head": plan.covered_head,
        "tip": plan.tip,
        "kept": plan.kept,
        "unfinished": plan.unfinished,
        "delete_bookmark": plan.delete_bookmark,
        "base": base,
        "actor": actor,
    });
    crate::store::set_meta(tx, &key(thread_id), &saved.to_string())?;
    let repo_id: String = tx
        .query_row(
            "SELECT repo_id FROM threads WHERE thread_id = ?1",
            [thread_id],
            |row| row.get(0),
        )
        .map_err(db("read the thread"))?;
    record_event(
        tx,
        &Event {
            at: now,
            repo_id: Some(&repo_id),
            thread_id: Some(thread_id),
            actor,
            kind: "children_moving",
            level: "silent",
            detail: json!({ "children": children, "base": base }),
        },
    )?;
    Ok(true)
}

/// The cleanup plan saved by [`begin`], if the thread waits for its
/// children.
fn saved(conn: &rusqlite::Connection, thread_id: &str) -> Result<Option<(Plan, String)>, Failure> {
    let Some(text) = crate::store::meta(conn, &key(thread_id))? else {
        return Ok(None);
    };
    let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let text_of = |name: &str| value[name].as_str().map(str::to_string);
    let plan = Plan {
        how: text_of("how").unwrap_or_else(|| "kept".to_string()),
        covered_head: text_of("covered_head"),
        tip: text_of("tip"),
        kept: value["kept"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|commit| commit.as_str().map(str::to_string))
            .collect(),
        unfinished: value["unfinished"].as_array().cloned().unwrap_or_default(),
        delete_bookmark: value["delete_bookmark"].as_bool().unwrap_or(false),
        folder_missing: false,
        // If the cleanup stops before the rename, as at a late edit, the
        // thread is `active` again.
        from: "active".to_string(),
    };
    Ok(Some((
        plan,
        text_of("actor").unwrap_or_else(|| "kiki".into()),
    )))
}

/// Whether the thread is `closing` and waits for its children.
pub fn waits(conn: &rusqlite::Connection, thread_id: &str) -> Result<bool, Failure> {
    Ok(crate::store::meta(conn, &key(thread_id))?.is_some())
}

/// The open children that still sit on the thread.
pub fn left(conn: &rusqlite::Connection, thread_id: &str) -> Result<Vec<String>, Failure> {
    let mut statement = conn
        .prepare(
            "SELECT slug FROM threads WHERE parent_id = ?1
             AND lifecycle NOT IN ('closed','failed','arrived')
             ORDER BY created_at, thread_id",
        )
        .map_err(db("list children"))?;
    statement
        .query_map([thread_id], |row| row.get(0))
        .map_err(db("list children"))?
        .collect::<Result<_, _>>()
        .map_err(db("list children"))
}

/// In catch-up's transaction: the child now sits on the closing thread's
/// base, so it becomes a child of that thread's parent, or a root thread.
pub(crate) fn moved_off(
    tx: &Transaction<'_>,
    repo_id: &str,
    child_id: &str,
    closing_id: &str,
    now: i64,
) -> Result<(), Failure> {
    tx.execute(
        "UPDATE threads SET parent_id =
           (SELECT parent_id FROM threads WHERE thread_id = ?1)
         WHERE thread_id = ?2 AND parent_id = ?1",
        params![closing_id, child_id],
    )
    .map_err(db("move a child off its closing parent"))?;
    record_event(
        tx,
        &Event {
            at: now,
            repo_id: Some(repo_id),
            thread_id: Some(child_id),
            actor: "kiki",
            kind: "child_moved_off",
            level: "silent",
            detail: json!({ "from": closing_id }),
        },
    )?;
    Ok(())
}

/// In catch-up's transaction: a child's real move left a conflict, so the
/// close stops. The thread is `active` again, with a loud event, and the
/// child keeps its revisions.
pub(crate) fn stop(
    tx: &Transaction<'_>,
    repo_id: &str,
    closing_id: &str,
    child_slug: &str,
    now: i64,
) -> Result<(), Failure> {
    let changed = tx
        .execute(
            "UPDATE threads SET lifecycle = 'active', touched_at = ?1
             WHERE thread_id = ?2 AND lifecycle = 'closing'",
            params![now, closing_id],
        )
        .map_err(db("stop closing the thread"))?;
    tx.execute("DELETE FROM meta WHERE key = ?1", [key(closing_id)])
        .map_err(db("stop closing the thread"))?;
    if changed == 1 {
        record_event(
            tx,
            &Event {
                at: now,
                repo_id: Some(repo_id),
                thread_id: Some(closing_id),
                actor: "kiki",
                kind: "close_stopped",
                level: "loud",
                detail: json!({
                    "child": child_slug,
                    "why": format!("moving {child_slug} off it left a conflict"),
                }),
            },
        )?;
    }
    Ok(())
}

/// Begins and runs the cleanup of each closing thread whose children have
/// all moved off. The watcher runs this once per catch-up. Returns
/// warnings for threads it could not clean up now.
pub fn finish_all(cx: &Context<'_>, store: &mut Store) -> Result<Vec<String>, Failure> {
    let waiting: Vec<String> = {
        let mut statement = store
            .reader()
            .prepare(
                "SELECT t.thread_id FROM threads t JOIN meta m
                   ON m.key = 'keep_children.' || t.thread_id
                 WHERE t.lifecycle = 'closing'
                 ORDER BY t.created_at, t.thread_id",
            )
            .map_err(db("list the closing threads"))?;
        statement
            .query_map([], |row| row.get(0))
            .map_err(db("list the closing threads"))?
            .collect::<Result<_, _>>()
            .map_err(db("list the closing threads"))?
    };
    let mut warnings = Vec::new();
    for thread_id in waiting {
        if let Err(failure) = finish(cx, store, &thread_id) {
            warnings.push(failure.message);
        }
    }
    Ok(warnings)
}

/// What [`finish`] did.
#[derive(Debug)]
pub enum Finished {
    /// Children still sit on it, by name.
    Waits(Vec<String>),
    /// It is not closing with children any more.
    Nothing,
    /// The cleanup ran; its operation id and how it ended.
    Cleaned(String, Outcome),
}

/// Begins and runs the cleanup of one closing thread, once its children
/// have all moved off.
pub fn finish(cx: &Context<'_>, store: &mut Store, thread_id: &str) -> Result<Finished, Failure> {
    if !waits(store.reader(), thread_id)? {
        return Ok(Finished::Nothing);
    }
    // Catch-up moves a child off once it sits on the base. It reads jj
    // only when jj changed, so a child whose update ended after that read
    // is moved off here, from the rows the update saved.
    let now = cx.now();
    store.write(|tx| settle_moved(tx, thread_id, now))?;
    if !waits(store.reader(), thread_id)? {
        return Ok(Finished::Nothing);
    }
    let children = left(store.reader(), thread_id)?;
    if !children.is_empty() {
        return Ok(Finished::Waits(children));
    }
    let (workspace, root): (String, String) = store
        .reader()
        .query_row(
            "SELECT t.workspace_path, r.root_path FROM threads t
             JOIN repos r ON r.repo_id = t.repo_id WHERE t.thread_id = ?1",
            [thread_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(db("read the thread"))?;
    let settings = crate::config::Config::read()
        .map(|config| config.settings(Some(&PathBuf::from(&root))))
        .map_err(|failure| failure.with_next("kk config show"))?;
    let trash_dir = settings.paths.trash_dir.clone();
    super::trash::check_same_disk(std::path::Path::new(&workspace), &trash_dir)?;
    let depth = operations::depth(store, thread_id)?;
    let mut held = Held::new(&cx.locks);
    if held.thread(thread_id, depth, CATCH_UP_WAIT).is_err() {
        return Ok(Finished::Waits(Vec::new()));
    }
    let days = settings.cleanup.trash_days;
    let began = store.write(|tx| {
        let Some((plan, actor)) = saved(tx, thread_id)? else {
            return Ok(None);
        };
        // The cleanup begins from `active`, so a late edit sends the
        // thread back there. Both happen in this one transaction, so no
        // other caller sees it `active` in between.
        let changed = tx
            .execute(
                "UPDATE threads SET lifecycle = 'active'
                 WHERE thread_id = ?1 AND lifecycle = 'closing'",
                [thread_id],
            )
            .map_err(db("start the cleanup"))?;
        if changed == 0 {
            return Ok(None);
        }
        tx.execute("DELETE FROM meta WHERE key = ?1", [key(thread_id)])
            .map_err(db("start the cleanup"))?;
        let id = super::begin(tx, thread_id, &actor, &plan, &trash_dir, days, now)?;
        if id.is_none() {
            return Err(Failure::new(
                4,
                "thread_changed",
                "another operation on the thread began first",
            ));
        }
        Ok(id)
    })?;
    let Some(operation_id) = began else {
        return Ok(Finished::Nothing);
    };
    let outcome = super::drive(cx, store, &operation_id, &mut held)?;
    Ok(Finished::Cleaned(operation_id, outcome))
}

/// A child moving off a kept thread: `(child_id, (closing_id, base))`.
pub(crate) type MovingChild = (String, (String, String));

/// Each child that is moving off a kept thread, with the closing thread
/// and the base it moves onto.
pub(crate) fn moving_children(
    tx: &Transaction<'_>,
    repo_id: &str,
) -> Result<Vec<MovingChild>, Failure> {
    let mut statement = tx
        .prepare(
            "SELECT c.thread_id, p.thread_id, json_extract(m.value, '$.base') FROM threads c
             JOIN threads p ON p.thread_id = c.parent_id
             JOIN meta m ON m.key = 'keep_children.' || p.thread_id
             WHERE c.repo_id = ?1 AND p.lifecycle = 'closing'
               AND c.lifecycle IN ('active','proposed')
             ORDER BY c.created_at, c.thread_id",
        )
        .map_err(db("list the children moving off"))?;
    statement
        .query_map([repo_id], |row| {
            Ok((row.get(0)?, (row.get(1)?, row.get(2)?)))
        })
        .map_err(db("list the children moving off"))?
        .collect::<Result<_, _>>()
        .map_err(db("list the children moving off"))
}

/// Moves off each child that its finished update left on the closing
/// thread's base, and stops the close if that move left a conflict.
fn settle_moved(tx: &Transaction<'_>, closing_id: &str, now: i64) -> Result<(), Failure> {
    let rows: Vec<(String, String, String, bool)> = {
        let mut statement = tx
            .prepare(
                "SELECT c.thread_id, c.repo_id, c.slug, c.conflicted FROM threads c
                 JOIN meta m ON m.key = 'keep_children.' || c.parent_id
                 WHERE c.parent_id = ?1 AND c.lifecycle IN ('active','proposed')
                   AND c.synced_base = json_extract(m.value, '$.base')
                   AND NOT EXISTS (SELECT 1 FROM base_updates u
                     WHERE u.thread_id = c.thread_id
                       AND u.state IN ('waiting','updating','recovery'))
                 ORDER BY c.created_at, c.thread_id",
            )
            .map_err(db("list the children that moved"))?;
        statement
            .query_map([closing_id], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .map_err(db("list the children that moved"))?
            .collect::<Result<_, _>>()
            .map_err(db("list the children that moved"))?
    };
    for (child_id, repo_id, slug, conflicted) in rows {
        moved_off(tx, &repo_id, &child_id, closing_id, now)?;
        if conflicted {
            stop(tx, &repo_id, closing_id, &slug, now)?;
        }
    }
    Ok(())
}

/// Whether an update of the thread has started and not ended.
pub(crate) fn updating(tx: &Transaction<'_>, thread_id: &str) -> Result<bool, Failure> {
    Ok(tx
        .query_row(
            "SELECT 1 FROM base_updates WHERE thread_id = ?1
             AND state IN ('updating','recovery') LIMIT 1",
            [thread_id],
            |_| Ok(()),
        )
        .optional()
        .map_err(db("read the child's updates"))?
        .is_some())
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
