//! Changing a thread's settings: `kk set`. See
//! `docs/reference/book/09-commands.md#kk-set` and
//! `docs/reference/book/04-authority.md#modes`.
//!
//! Only the owner may run it. It changes rows in the database and nothing
//! else, so it needs no operation in the journal. One transaction reads
//! the parent and writes the change. A crash leaves all of it or none.
//!
//! A child can never be wider than its parent. So a value wider than the
//! parent's is refused, and narrowing a thread narrows every thread below
//! it in the same transaction.

use std::path::Path;

use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::{Value, json};

use super::which;
use crate::caller::{self, mode_rank, parse_mode, permissions_rank};
use crate::config::Mode;
use crate::failure::Failure;
use crate::operations::Context;
use crate::outside::harness::Permissions;
use crate::store::{Event, Store, record_event};

/// What `kk set` was asked for. `None` leaves a setting as it is.
#[derive(Debug, Clone, Default)]
pub struct Request {
    pub thread: String,
    pub mode: Option<String>,
    pub permissions: Option<String>,
    pub pin: Option<bool>,
}

/// What `kk set` changed.
#[derive(Debug, Clone)]
pub struct Changed {
    pub thread_id: String,
    /// Each setting that changed, as `{"from": ..., "to": ...}`, by name.
    pub changes: serde_json::Map<String, Value>,
    /// Threads below it that were narrowed too, by name, oldest first.
    pub narrowed: Vec<String>,
}

/// Changes a thread's settings, as `kk set` does.
pub fn set(
    cx: &Context<'_>,
    store: &mut Store,
    cwd: &Path,
    request: &Request,
) -> Result<Changed, Failure> {
    caller::require_owner("kk set")?;
    let mode = match request.mode.as_deref() {
        None => None,
        Some("autonomous") => Some(Mode::Autonomous),
        Some("guarded") => Some(Mode::Guarded),
        Some(other) => {
            return Err(Failure::new(
                2,
                "bad_mode",
                format!("there is no mode {other}; use autonomous or guarded"),
            ));
        }
    };
    let permissions = match request.permissions.as_deref() {
        None => None,
        Some(word) => Some(Permissions::parse(word).ok_or_else(|| {
            Failure::new(
                2,
                "bad_permissions",
                format!("there is no permission setting {word}; use ask, reviewed, or unchecked"),
            )
        })?),
    };
    if mode.is_none() && permissions.is_none() && request.pin.is_none() {
        return Err(Failure::new(
            2,
            "nothing_to_set",
            "name a setting: --mode, --permissions, --pin, or --no-pin",
        ));
    }
    let thread_id = which::one(store, Some(&request.thread), cwd, "kk set")?;
    let now = cx.now();
    store.write(|tx| {
        let row = read(tx, &thread_id)?.ok_or_else(|| {
            Failure::new(2, "no_thread", format!("there is no thread {thread_id}"))
        })?;
        if let Some(parent_id) = &row.parent_id {
            let parent = read(tx, parent_id)?.ok_or_else(|| {
                Failure::failed("database", format!("the parent of {} is missing", row.slug))
            })?;
            let wider_mode = mode.is_some_and(|mode| mode_rank(mode) > mode_rank(parent.mode));
            let wider_permissions = permissions.is_some_and(|permissions| {
                permissions_rank(permissions) > permissions_rank(parent.permissions)
            });
            if wider_mode || wider_permissions {
                return Err(Failure::new(
                    4,
                    "wider_than_parent",
                    format!(
                        "a child can never be wider than its parent; {} is {} with {}",
                        parent.slug,
                        parent.mode.as_str(),
                        parent.permissions.as_str()
                    ),
                )
                .with_next(format!("kk set {} first", parent.slug)));
            }
        }
        let new_mode = mode.unwrap_or(row.mode);
        let new_permissions = permissions.unwrap_or(row.permissions);
        let new_pin = request.pin.unwrap_or(row.pinned);
        let mut changes = serde_json::Map::new();
        if new_mode != row.mode {
            changes.insert(
                "mode".into(),
                json!({"from": row.mode.as_str(), "to": new_mode.as_str()}),
            );
        }
        if new_permissions != row.permissions {
            changes.insert(
                "permissions".into(),
                json!({"from": row.permissions.as_str(), "to": new_permissions.as_str()}),
            );
        }
        if new_pin != row.pinned {
            changes.insert("pinned".into(), json!({"from": row.pinned, "to": new_pin}));
        }
        if changes.is_empty() {
            return Ok(Changed {
                thread_id: thread_id.clone(),
                changes,
                narrowed: Vec::new(),
            });
        }
        tx.execute(
            "UPDATE threads SET mode = ?1, permissions = ?2, pinned = ?3, touched_at = ?4
             WHERE thread_id = ?5",
            params![
                new_mode.as_str(),
                new_permissions.as_str(),
                new_pin,
                now,
                thread_id
            ],
        )
        .map_err(db("save the settings"))?;
        record_event(
            tx,
            &Event {
                at: now,
                repo_id: Some(&row.repo_id),
                thread_id: Some(&thread_id),
                actor: "owner",
                kind: "settings_changed",
                level: "silent",
                detail: Value::Object(changes.clone()),
            },
        )?;
        let narrowed = narrow_below(tx, &row, new_mode, new_permissions, now)?;
        Ok(Changed {
            thread_id: thread_id.clone(),
            changes,
            narrowed,
        })
    })
}

/// Narrows every thread below `top` to at most `mode` and `permissions`,
/// and returns the names of those that changed. Every thread below was no
/// wider than `top` before, so capping each at `top`'s new values keeps
/// each one no wider than its own parent.
fn narrow_below(
    tx: &Transaction<'_>,
    top: &Row,
    mode: Mode,
    permissions: Permissions,
    now: i64,
) -> Result<Vec<String>, Failure> {
    let below: Vec<String> = {
        let mut statement = tx
            .prepare(
                "WITH RECURSIVE below(id) AS (
                   SELECT thread_id FROM threads WHERE parent_id = ?1
                   UNION SELECT t.thread_id FROM threads t JOIN below b ON t.parent_id = b.id
                 )
                 SELECT t.thread_id FROM threads t JOIN below b ON t.thread_id = b.id
                 ORDER BY t.created_at, t.thread_id",
            )
            .map_err(db("list the threads below"))?;
        statement
            .query_map([&top.thread_id], |found| found.get(0))
            .map_err(db("list the threads below"))?
            .collect::<Result<_, _>>()
            .map_err(db("list the threads below"))?
    };
    let mut narrowed = Vec::new();
    for thread_id in below {
        let Some(row) = read(tx, &thread_id)? else {
            continue;
        };
        let new_mode = if mode_rank(row.mode) > mode_rank(mode) {
            mode
        } else {
            row.mode
        };
        let new_permissions = if permissions_rank(row.permissions) > permissions_rank(permissions) {
            permissions
        } else {
            row.permissions
        };
        let mut changes = serde_json::Map::new();
        if new_mode != row.mode {
            changes.insert(
                "mode".into(),
                json!({"from": row.mode.as_str(), "to": new_mode.as_str()}),
            );
        }
        if new_permissions != row.permissions {
            changes.insert(
                "permissions".into(),
                json!({"from": row.permissions.as_str(), "to": new_permissions.as_str()}),
            );
        }
        if changes.is_empty() {
            continue;
        }
        tx.execute(
            "UPDATE threads SET mode = ?1, permissions = ?2, touched_at = ?3
             WHERE thread_id = ?4",
            params![new_mode.as_str(), new_permissions.as_str(), now, thread_id],
        )
        .map_err(db("narrow a thread below"))?;
        changes.insert("narrowed_by".into(), json!(top.thread_id));
        record_event(
            tx,
            &Event {
                at: now,
                repo_id: Some(&row.repo_id),
                thread_id: Some(&thread_id),
                actor: "owner",
                kind: "settings_changed",
                level: "silent",
                detail: Value::Object(changes),
            },
        )?;
        narrowed.push(row.slug);
    }
    Ok(narrowed)
}

/// The settings `kk set` reads and writes.
struct Row {
    thread_id: String,
    repo_id: String,
    slug: String,
    parent_id: Option<String>,
    mode: Mode,
    permissions: Permissions,
    pinned: bool,
}

fn read(tx: &Transaction<'_>, thread_id: &str) -> Result<Option<Row>, Failure> {
    tx.query_row(
        "SELECT repo_id, slug, parent_id, mode, permissions, pinned FROM threads
         WHERE thread_id = ?1",
        [thread_id],
        |found| {
            Ok(Row {
                thread_id: thread_id.to_string(),
                repo_id: found.get(0)?,
                slug: found.get(1)?,
                parent_id: found.get(2)?,
                mode: parse_mode(&found.get::<_, String>(3)?),
                // The table allows only the three words.
                permissions: Permissions::parse(&found.get::<_, String>(4)?)
                    .unwrap_or(Permissions::Ask),
                pinned: found.get(5)?,
            })
        },
    )
    .optional()
    .map_err(db("read a thread's settings"))
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
