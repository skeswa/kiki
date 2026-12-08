//! `kk repair`: lists problems and the choices for each, and applies the
//! one somebody picks. Kiki never guesses. See
//! `docs/reference/book/03-threads.md#repair`.
//!
//! Built so far, for the problems that can happen in this build:
//!
//! | Problem                          | Choices                                    |
//! | -------------------------------- | ------------------------------------------ |
//! | an operation is stuck            | `retry` its next step, or `undo` it        |
//! | creating the thread failed       | `adopt` it as active, or `clean-up`        |
//! | reopening failed and left edits  | `adopt` the folder as active, or `leave`   |
//! | the workspace folder is missing  | `restore`, `recreate`, or `close`          |
//! | a trash entry has a late edit    | `restore-beside` the workspace, or `leave` |
//! | the chain is diverged            | the jj commands to straighten it, or       |
//! |                                  | `detach` a child from its parent           |
//! | an update could not prove a file | `restore` the saved files in a new         |
//! | (`recovery`)                     | revision, or `keep-<commit>` one copy      |
//! | someone else moved the bookmark  | `put-back` on the finished tip, or `leave` |
//! | the Rex server restarted         | `kk restart --all`                         |
//! | two harness processes run        | `end-<attempt>` one of them, owner only    |
//! | a harness outlived its server    | `end` it, owner only                       |
//! | the Rex server is not usable     | advice: check it, or start a new one       |
//!
//! Four more, found by asking jj and Rex, are in [`deep`]: the workspace
//! is missing in jj, the terminal is missing, two terminals, and a folder
//! both in place and in the trash. The watcher runs the first three and
//! saves what it finds for `kk ls` ([`findings`]).
//!
//! Before it applies a choice, repair looks again. If the problem it
//! showed is gone or changed, it stops with exit code 4. A choice that
//! starts other work, such as a cleanup or a restore, runs it as that
//! operation in the journal. Making a folder again, and each recovery
//! choice, is its own `repair` operation, with four steps: `save`,
//! `check_still_true`, `apply`, and `prove` ([`recovery`]).
//!
//! An agent may take only the choices that discard nothing, and only for
//! threads in its reach. The rest are the owner's
//! (`docs/reference/book/04-authority.md#what-an-agent-may-do`).

use std::os::fd::RawFd;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};

use super::{close, view};
use crate::catchup::Repo;
use crate::chain::{self, Bookmark, Chain};
use crate::cleanup::{self, Plan, restore, trash};
use crate::config;
use crate::failure::Failure;
use crate::operations::locks::Held;
use crate::operations::{self, Context, Mode, OperationKind, OperationRow, Outcome, Point, Step};
use crate::store::{Event, Store, record_event};

mod deep;
pub mod findings;
mod recovery;

/// One problem, and what may be done about it.
#[derive(Debug, Clone)]
pub struct Problem {
    /// A stable name for the problem, used to check that it is still
    /// there before a choice is applied.
    pub key: String,
    pub kind: &'static str,
    pub thread_id: Option<String>,
    pub thread_name: Option<String>,
    pub what: String,
    pub choices: Vec<Choice>,
    /// Advice when there is nothing to choose, such as jj commands.
    pub advice: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Choice {
    pub name: String,
    pub text: String,
    /// Only the owner may take it, because it may discard something.
    pub owner_only: bool,
}

impl Problem {
    pub fn shape(&self) -> Value {
        json!({
            "key": self.key,
            "kind": self.kind,
            "thread_id": self.thread_id,
            "thread": self.thread_name,
            "what": self.what,
            "choices": self.choices.iter().map(|choice| json!({
                "name": choice.name,
                "text": choice.text,
                "owner_only": choice.owner_only,
            })).collect::<Vec<_>>(),
            "advice": self.advice,
        })
    }

    /// The problem and its choices, as people read them.
    pub fn text(&self) -> String {
        let mut lines = vec![format!(
            "{}{}",
            self.thread_name
                .as_ref()
                .map_or_else(String::new, |name| format!("{name}: ")),
            self.what
        )];
        for choice in &self.choices {
            lines.push(format!(
                "  {:<15} {}{}",
                choice.name,
                choice.text,
                if choice.owner_only {
                    "    owner only"
                } else {
                    ""
                }
            ));
        }
        for line in &self.advice {
            lines.push(format!("  {line}"));
        }
        lines.join("\n")
    }
}

/// Every problem in `repos`, or only those of one thread.
pub fn problems(
    cx: &Context<'_>,
    store: &Store,
    repos: &[Repo],
    thread: Option<&str>,
) -> Result<Vec<Problem>, Failure> {
    let ids: Vec<String> = repos.iter().map(|repo| repo.repo_id.clone()).collect();
    let mut found = Vec::new();
    let conn = store.reader();
    let wanted = |thread_id: &str, repo_id: &str| {
        ids.contains(&repo_id.to_string()) && thread.is_none_or(|id| id == thread_id)
    };
    let name_of = |thread_id: &str| -> Option<String> {
        conn.query_row(
            "SELECT slug FROM threads WHERE thread_id = ?1",
            [thread_id],
            |row| row.get(0),
        )
        .ok()
    };

    // Stuck operations.
    let stuck: Vec<(String, String, String, String, Option<String>)> = query(
        store,
        "SELECT operation_id, thread_id, repo_id, kind, error FROM operations
         WHERE state = 'stuck' ORDER BY operation_id",
        |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        },
    )?;
    for (operation_id, thread_id, repo_id, kind, error) in stuck {
        if !wanted(&thread_id, &repo_id) {
            continue;
        }
        if kind == "cleanup"
            && let Some(both) = deep::both_present(store, &operation_id)?
        {
            found.push(deep::both_problem(
                &operation_id,
                thread_id.clone(),
                name_of(&thread_id),
                both,
            ));
            continue;
        }
        let mut choices = vec![Choice {
            name: "retry".to_string(),
            text: "try its next step again".to_string(),
            owner_only: false,
        }];
        if can_undo(store, &operation_id, &kind)? {
            choices.push(Choice {
                name: "undo".to_string(),
                text: "undo the steps it took".to_string(),
                owner_only: true,
            });
        }
        found.push(Problem {
            key: format!("stuck:{operation_id}"),
            kind: "operation_stuck",
            thread_name: name_of(&thread_id),
            thread_id: Some(thread_id),
            what: format!(
                "the {kind} operation is stuck: {}",
                error.unwrap_or_default()
            ),
            choices,
            advice: Vec::new(),
        });
    }

    // Threads, by state and folder.
    let threads: Vec<view::Row> = ids
        .iter()
        .map(|repo_id| view::rows(conn, repo_id, true))
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .flatten()
        .filter(|row| thread.is_none_or(|id| id == row.thread_id))
        .collect();
    for row in &threads {
        let present = row.workspace.symlink_metadata().is_ok();
        let busy = running(store, &row.thread_id)?;
        match row.lifecycle.as_str() {
            "failed" if present && !busy => found.push(Problem {
                key: format!("failed:{}", row.thread_id),
                kind: "creation_failed",
                thread_id: Some(row.thread_id.clone()),
                thread_name: Some(row.slug.clone()),
                what: format!(
                    "creating it failed, and its folder {} was kept because it has edits",
                    row.workspace.display()
                ),
                choices: vec![
                    Choice {
                        name: "adopt".to_string(),
                        text: "make it an active thread; kk restart starts its agent".to_string(),
                        owner_only: false,
                    },
                    Choice {
                        name: "clean-up".to_string(),
                        text: "move its folder to the trash and close it".to_string(),
                        owner_only: true,
                    },
                ],
                advice: Vec::new(),
            }),
            "closed" if present && !busy => {
                let key = format!(
                    "reopen_left:{}:{}",
                    row.thread_id,
                    last_event(store, &row.thread_id, "reopen_failed")?.unwrap_or(0)
                );
                if !left(store, &key)? {
                    found.push(Problem {
                        key,
                        kind: "reopen_left_edits",
                        thread_id: Some(row.thread_id.clone()),
                        thread_name: Some(row.slug.clone()),
                        what: format!(
                            "reopening failed and left a folder with edits at {}",
                            row.workspace.display()
                        ),
                        choices: vec![
                            Choice {
                                name: "adopt".to_string(),
                                text: "make it an active thread with this folder".to_string(),
                                owner_only: false,
                            },
                            Choice {
                                name: "leave".to_string(),
                                text: "leave the folder, and stop listing it".to_string(),
                                owner_only: false,
                            },
                        ],
                        advice: Vec::new(),
                    });
                }
            }
            "active" | "proposed" | "arrived" if !present && !busy => {
                let mut choices = Vec::new();
                if held_entry_for(store, row)?.is_some() {
                    choices.push(Choice {
                        name: "restore".to_string(),
                        text: "move it back from the trash".to_string(),
                        owner_only: false,
                    });
                }
                choices.push(Choice {
                    name: "recreate".to_string(),
                    text: "make it again at the last working revision; edits jj had not \
                           saved cannot come back"
                        .to_string(),
                    owner_only: true,
                });
                choices.push(Choice {
                    name: "close".to_string(),
                    text: "close the thread; its revisions stay in jj".to_string(),
                    owner_only: true,
                });
                found.push(Problem {
                    key: format!("missing:{}", row.thread_id),
                    kind: "folder_missing",
                    thread_id: Some(row.thread_id.clone()),
                    thread_name: Some(row.slug.clone()),
                    what: format!("its folder {} is missing", row.workspace.display()),
                    choices,
                    advice: Vec::new(),
                });
            }
            _ => {}
        }
        if matches!(row.lifecycle.as_str(), "active" | "proposed")
            && present
            && let Some(rec) = recovery::look(cx, conn, row, true)?
        {
            found.push(recovery::problem(&rec, row));
        }
        if let Some(why) = &row.diverged
            && !matches!(row.lifecycle.as_str(), "closed" | "failed")
        {
            // Detaching makes the parent's revisions below the child its
            // own, which settles only a child that sits on work its parent
            // never finished (`03-threads.md#detaching`). The other
            // reasons need jj.
            let mut choices = Vec::new();
            if row.parent_id.is_some() && why.contains("which was never finished there") {
                choices.push(Choice {
                    name: "detach".to_string(),
                    text: "make it independent of its parent, keeping every revision".to_string(),
                    // `kk set --base` is the owner's command
                    // (`09-commands.md#kk-set`).
                    owner_only: true,
                });
            }
            found.push(Problem {
                key: format!("diverged:{}:{why}", row.thread_id),
                kind: "diverged",
                thread_id: Some(row.thread_id.clone()),
                thread_name: Some(row.slug.clone()),
                what: format!("its chain is diverged: {why}"),
                choices,
                advice: vec![
                    format!(
                        "look:  jj log -r '{}::{}@'",
                        close::short(&row.synced_base),
                        row.workspace_name
                    ),
                    "fix:   jj abandon <the extra copy>, or jj rebase it back onto the chain"
                        .to_string(),
                    "the next catch-up clears this once the chain is straight".to_string(),
                ],
            });
        }
    }

    // Trash entries with a late edit.
    for entry in trash::entries(conn, Some(&ids))? {
        let Some(edit) = &entry.late_edit else {
            continue;
        };
        if entry.state != "held" || thread.is_some_and(|id| id != entry.thread_id) {
            continue;
        }
        let key = format!("late_edit:{}", entry.entry_id);
        if left(store, &key)? {
            continue;
        }
        found.push(Problem {
            key,
            kind: "trash_late_edit",
            thread_id: Some(entry.thread_id.clone()),
            thread_name: Some(entry.thread_name.clone()),
            what: format!(
                "trash entry {} changed after cleanup: {edit}",
                entry.short()
            ),
            choices: vec![
                Choice {
                    name: "restore-beside".to_string(),
                    text: format!(
                        "move it back beside the workspace, to {}",
                        beside(&entry).display()
                    ),
                    owner_only: false,
                },
                Choice {
                    name: "leave".to_string(),
                    text: "leave it in the trash until kk trash empty".to_string(),
                    owner_only: false,
                },
            ],
            advice: Vec::new(),
        });
    }

    // Bookmarks that someone else moved, renamed, or deleted. Kiki leaves
    // them alone and says so (`03-threads.md#the-bookmark`).
    for repo in repos {
        let any: bool = conn
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM threads WHERE repo_id = ?1
                   AND bookmark IS NOT NULL AND (?2 IS NULL OR thread_id = ?2)
                   AND lifecycle IN ('active','proposed','arrived'))",
                params![repo.repo_id, thread],
                |row| row.get(0),
            )
            .map_err(db("look for bookmarks"))?;
        if !any {
            continue;
        }
        let chains = view::chains(cx, conn, &repo.root_path, &repo.repo_id);
        let mut ids: Vec<&String> = chains.keys().collect();
        ids.sort();
        for thread_id in ids {
            if thread.is_some_and(|id| id != thread_id) {
                continue;
            }
            if let Some(problem) = bookmark_problem(store, thread_id, &chains[thread_id])? {
                found.push(problem);
            }
        }
    }

    // Harness processes: two for one thread, or one that outlived its Rex
    // server. Only the owner may end one.
    harness_problems(cx, store, &threads, &mut found)?;

    // A Rex server that kiki will not use. It belongs to no thread, and
    // only you can check it, so the problem gives advice, not choices.
    if thread.is_none()
        && let Some(bad) = super::rex_server::bad_now(conn)?
    {
        found.push(Problem {
            key: format!("rex_server_bad:{}", bad.seq),
            kind: "rex_server_bad",
            thread_id: None,
            thread_name: None,
            what: format!("kiki's Rex server is not usable: {}", bad.problem),
            choices: Vec::new(),
            advice: vec![
                format!(
                    "check the program at {}; a server started by hand is not kiki's",
                    super::rex_server::spec(&cx.state_dir).socket.display()
                ),
                "try again: any command that needs a terminal, such as kk switch, checks it again"
                    .to_string(),
                "start a new one: end that program yourself; the next kk new or kk restart \
                 starts kiki's own"
                    .to_string(),
            ],
        });
    }

    // Agents that a Rex restart ended.
    if thread.is_none() {
        let ended = stopped_by_rex_restart(conn)?;
        if ended > 0 {
            found.push(Problem {
                key: "rex_restarted".to_string(),
                kind: "rex_restarted",
                thread_id: None,
                thread_name: None,
                what: format!("the Rex server restarted, and {ended} agent(s) ended with it"),
                choices: Vec::new(),
                advice: vec!["kk restart --all".to_string()],
            });
        }
    }
    Ok(found)
}

/// Every problem, as [`problems`] finds them, and also those found only by
/// asking jj and Rex ([`deep`]). `kk repair` uses this.
pub fn all_problems(
    cx: &Context<'_>,
    store: &Store,
    repos: &[Repo],
    thread: Option<&str>,
) -> Result<Vec<Problem>, Failure> {
    let mut found = problems(cx, store, repos, thread)?;
    found.extend(deep::problems(cx, store, repos, thread)?);
    Ok(found)
}

/// How many open threads have an agent that ended because the Rex server
/// restarted, and that no one has started again. The attention list shows
/// the number, as in `Rex restarted, 3 stopped`.
pub fn stopped_by_rex_restart(conn: &Connection) -> Result<i64, Failure> {
    conn.query_row(
        "SELECT COUNT(*) FROM threads t
         WHERE t.lifecycle IN ('active','proposed','arrived')
           AND (SELECT s.end_reason FROM sessions s WHERE s.thread_id = t.thread_id
                ORDER BY s.attempt DESC LIMIT 1) = 'server_restart'",
        [],
        |row| row.get(0),
    )
    .map_err(db("look for a Rex restart"))
}

/// What applying a choice did.
#[derive(Debug, Clone)]
pub struct Applied {
    pub problem: Problem,
    pub choice: String,
    pub message: String,
}

/// Applies `choice` to the problem of `thread_id` that offers it.
///
/// `shown` is the key of the problem the person was shown, if they were
/// shown one. If the problem has changed since, nothing is done, and the
/// refusal (code 4) lists the problems as they are now.
pub fn apply(
    cx: &Context<'_>,
    store: &mut Store,
    repos: &[Repo],
    thread_id: &str,
    choice: &str,
    shown: Option<&str>,
) -> Result<Applied, Failure> {
    apply_once(cx, store, repos, thread_id, choice, shown).map_err(|failure| {
        if failure.code != 4 || !matches!(failure.reason, "changed" | "no_such_choice") {
            return failure;
        }
        let now = all_problems(cx, store, repos, Some(thread_id))
            .map(|found| {
                found
                    .iter()
                    .map(Problem::text)
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        let message = if now.is_empty() {
            format!("{}; no problem is left", failure.message)
        } else {
            format!("{}. Now:\n{now}", failure.message)
        };
        Failure::new(4, failure.reason, message).with_next("kk repair")
    })
}

fn apply_once(
    cx: &Context<'_>,
    store: &mut Store,
    repos: &[Repo],
    thread_id: &str,
    choice: &str,
    shown: Option<&str>,
) -> Result<Applied, Failure> {
    let agent = crate::caller::is_agent();
    crate::caller::require_descendant(store, thread_id, "kk repair")?;
    // Look again, just before acting.
    let found = all_problems(cx, store, repos, Some(thread_id))?;
    let Some((problem, picked)) = found.iter().find_map(|problem| {
        problem
            .choices
            .iter()
            .find(|c| c.name == choice)
            .map(|c| (problem.clone(), c.clone()))
    }) else {
        return Err(Failure::new(
            4,
            "no_such_choice",
            format!("no problem of this thread offers {choice} now; it may be gone or changed"),
        ));
    };
    if picked.owner_only && agent {
        return Err(Failure::new(
            3,
            "owner_only",
            format!("only the owner may choose {choice}, because it may discard something"),
        ));
    }
    if shown.is_some_and(|key| key != problem.key) {
        return Err(Failure::new(
            4,
            "changed",
            "what kk repair showed is no longer true, so nothing was done",
        ));
    }
    let actor = super::create::caller_name();
    let message = match (problem.kind, picked.name.as_str()) {
        ("operation_stuck", "retry" | "undo") => {
            let operation_id = problem.key.trim_start_matches("stuck:").to_string();
            resume(
                cx,
                store,
                &operation_id,
                picked.name == "undo",
                &problem.key,
            )?
        }
        ("creation_failed", "adopt") => {
            adopt(cx, store, thread_id, "failed", None, &actor, &problem.key)?;
            "it is active; start its agent with kk restart".to_string()
        }
        ("reopen_left_edits", "adopt") => {
            let plan = last_plan(store, thread_id, "reopen")?;
            adopt(
                cx,
                store,
                thread_id,
                "closed",
                plan.as_ref(),
                &actor,
                &problem.key,
            )?;
            "it is active with the folder it had; start its agent with kk restart".to_string()
        }
        ("reopen_left_edits" | "trash_late_edit", "leave") => {
            leave(cx, store, thread_id, &problem.key, &actor)?;
            "left as it is".to_string()
        }
        ("creation_failed", "clean-up") => {
            close_by_repair(cx, store, thread_id, false, &actor)?;
            "its folder is in the trash, and it is closed".to_string()
        }
        ("folder_missing", "close") => {
            close_by_repair(cx, store, thread_id, true, &actor)?;
            "it is closed; its revisions stay in jj".to_string()
        }
        ("folder_missing", "restore") => {
            let row = row(store, thread_id)?;
            let entry = held_entry_for(store, &row)?
                .ok_or_else(|| Failure::new(4, "changed", "the trash entry is gone"))?;
            restore_to(cx, store, &entry, &row.workspace, &actor)?;
            format!("{} is back", row.workspace.display())
        }
        ("folder_missing", "recreate") => {
            recreate(cx, store, thread_id, &problem.key, &actor)?;
            "its folder is made again at the last working revision".to_string()
        }
        ("two_harnesses" | "agent_outlived_server", name) if name.starts_with("end") => {
            let session_id = session_for(&problem, name)?;
            end_one(cx, store, thread_id, &session_id, &problem.key, &actor)?
        }
        ("recovery", name) => {
            let row = row(store, thread_id)?;
            recovery::apply(cx, store, &row, &problem, name, &actor)?
        }
        ("diverged", "detach") => {
            let reason = problem
                .key
                .splitn(3, ':')
                .nth(2)
                .unwrap_or_default()
                .to_string();
            let detached = super::detach::detach_diverged(cx, store, thread_id, &reason, &actor)?;
            format!(
                "it no longer has a parent; its base is trunk {}, and it keeps {} revision(s) \
                 from {}",
                chain::short(&detached.base),
                detached.taken_over,
                detached.from
            )
        }
        ("both_present", "use-folder" | "use-trash") => {
            deep::pick_copy(cx, store, &problem, &picked.name)?
        }
        ("workspace_unknown", "add-again") => {
            add_again(cx, store, thread_id, &problem.key, &actor)?;
            "the workspace is back in jj; the old folder is in a recovery copy".to_string()
        }
        ("terminal_missing", "restart") => {
            let row = row(store, thread_id)?;
            deep::restart(cx, store, &row, &problem.key, &actor)?
        }
        ("two_terminals", name) if name.starts_with("end-") => {
            deep::end_terminal(cx, store, thread_id, &problem, name, &actor)?
        }
        ("bookmark_moved", "put-back") => put_back(cx, store, thread_id, &problem.key, &actor)?,
        ("bookmark_moved", "leave") => {
            leave(cx, store, thread_id, &problem.key, &actor)?;
            "left where it is".to_string()
        }
        ("trash_late_edit", "restore-beside") => {
            let entry_id = problem.key.trim_start_matches("late_edit:");
            let entry = trash::find(store.reader(), entry_id)?;
            let to = beside(&entry);
            restore_to(cx, store, &entry, &to, &actor)?;
            format!("the entry is at {}", to.display())
        }
        _ => {
            return Err(Failure::failed(
                "not_built",
                format!("kiki cannot apply {choice} to this problem yet"),
            ));
        }
    };
    Ok(Applied {
        problem,
        choice: picked.name.clone(),
        message,
    })
}

/// Sets a stuck operation going again, forward or back, and drives it.
fn resume(
    cx: &Context<'_>,
    store: &mut Store,
    operation_id: &str,
    undo: bool,
    key: &str,
) -> Result<String, Failure> {
    let now = cx.now();
    let (thread_id, kind): (String, String) = store
        .reader()
        .query_row(
            "SELECT thread_id, kind FROM operations WHERE operation_id = ?1",
            [operation_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(db("read the operation"))?;
    let was_undoing = store
        .reader()
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM events WHERE kind = 'operation_undoing'
               AND json_extract(detail, '$.operation_id') = ?1)",
            [operation_id],
            |row| row.get::<_, bool>(0),
        )
        .map_err(db("read the operation's events"))?;
    let state = if undo || was_undoing {
        "undoing"
    } else {
        "running"
    };
    let (op, _) = operations::load(store, operation_id)?
        .ok_or_else(|| Failure::new(4, "changed", "the operation is gone"))?;
    let threads = operations::kind_of(&op)
        .map(|kind| kind.threads(&op))
        .unwrap_or_else(|| vec![thread_id.clone()]);
    let mut ordered: Vec<(usize, String)> = threads
        .into_iter()
        .map(|id| Ok((operations::depth(store, &id)?, id)))
        .collect::<Result<_, Failure>>()?;
    ordered.sort();
    let mut held = Held::new(&cx.locks);
    for (depth, id) in &ordered {
        close::lock_thread(&mut held, id, *depth)?;
    }
    store.write(|tx| {
        let changed = tx
            .execute(
                "UPDATE operations SET state = ?1, error = NULL
                 WHERE operation_id = ?2 AND state = 'stuck'",
                params![state, operation_id],
            )
            .map_err(db("set the operation going"))?;
        if changed == 0 {
            return Err(Failure::new(
                4,
                "changed",
                "the operation is no longer stuck",
            ));
        }
        tx.execute(
            "UPDATE operation_steps SET tries = 0
             WHERE operation_id = ?1 AND state IN ('planned','started')",
            [operation_id],
        )
        .map_err(db("reset the tries"))?;
        if undo && !was_undoing {
            tx.execute(
                "UPDATE operations SET error = 'undone by kk repair' WHERE operation_id = ?1",
                [operation_id],
            )
            .map_err(db("record why"))?;
        }
        repair_event(
            tx,
            &thread_id,
            key,
            if undo { "undo" } else { "retry" },
            "kiki",
            now,
        )
    })?;
    match operations::drive(cx, store, operation_id, &mut held, Mode::Live)? {
        Outcome::Done => Ok(format!("the {kind} operation finished")),
        Outcome::Undone => Ok(format!("the {kind} operation was undone")),
        Outcome::Stuck => {
            let error: Option<String> = store
                .reader()
                .query_row(
                    "SELECT error FROM operations WHERE operation_id = ?1",
                    [operation_id],
                    |row| row.get(0),
                )
                .map_err(db("read the operation"))?;
            Err(Failure::failed(
                "operation_stuck",
                format!(
                    "the {kind} operation is stuck again: {}",
                    error.unwrap_or_default()
                ),
            ))
        }
        Outcome::Failed(failure) => Err(failure),
        Outcome::Waiting | Outcome::Busy => Err(Failure::new(
            6,
            "repo_lock_busy",
            "another kk kept the repo lock; catch-up goes on with it",
        )),
    }
}

/// Makes a `failed` or `closed` thread active, with the folder it has.
fn adopt(
    cx: &Context<'_>,
    store: &mut Store,
    thread_id: &str,
    from: &str,
    reopen_plan: Option<&Value>,
    actor: &str,
    key: &str,
) -> Result<(), Failure> {
    let now = cx.now();
    let row = row(store, thread_id)?;
    let bookmark = reopen_plan.and_then(|plan| plan["bookmark"].as_str());
    let synced = reopen_plan.and_then(|plan| plan["synced_base"].as_str());
    let change = reopen_plan.and_then(|plan| plan["base_change"].as_str());
    store.write(|tx| {
        let changed = tx
            .execute(
                "UPDATE threads SET lifecycle = 'active', arrived_how = NULL, closed_at = NULL,
                   bookmark = COALESCE(bookmark, ?1),
                   synced_base = COALESCE(?2, synced_base),
                   base_change = COALESCE(?3, base_change), touched_at = ?4
                 WHERE thread_id = ?5 AND lifecycle = ?6",
                params![bookmark, synced, change, now, thread_id, from],
            )
            .map_err(|error| match error {
                rusqlite::Error::SqliteFailure(e, _)
                    if e.code == rusqlite::ErrorCode::ConstraintViolation =>
                {
                    Failure::new(
                        4,
                        "name_taken",
                        format!("another open thread is named {}", row.slug),
                    )
                }
                other => db("adopt the thread")(other),
            })?;
        if changed == 0 {
            return Err(Failure::new(4, "changed", "the thread changed; look again"));
        }
        repair_event(tx, thread_id, key, "adopt", actor, now)
    })
}

/// The key of a bookmark that someone else moved, or `None` if it is
/// kiki's. It names where the bookmark is now, so a bookmark that was
/// left and then moved again is listed again.
fn bookmark_key(thread_id: &str, bookmark: &Bookmark) -> Option<String> {
    let place = match bookmark {
        Bookmark::Moved { at } => at.join(","),
        Bookmark::Gone => "gone".to_string(),
        Bookmark::None | Bookmark::Ours { .. } => return None,
    };
    Some(format!("bookmark:{thread_id}:{place}"))
}

fn bookmark_problem(
    store: &Store,
    thread_id: &str,
    chain: &Chain,
) -> Result<Option<Problem>, Failure> {
    let Some(key) = bookmark_key(thread_id, &chain.bookmark) else {
        return Ok(None);
    };
    if left(store, &key)? {
        return Ok(None);
    }
    let row = row(store, thread_id)?;
    let name = row.bookmark.clone().unwrap_or_default();
    let what = match &chain.bookmark {
        Bookmark::Moved { at } => format!(
            "its bookmark {name} was moved by someone else, to {}",
            at.iter()
                .map(|commit| chain::short(commit))
                .collect::<Vec<_>>()
                .join(" and ")
        ),
        _ => format!("its bookmark {name} was deleted or renamed by someone else"),
    };
    let target = chain.tip.clone().unwrap_or(row.synced_base.clone());
    Ok(Some(Problem {
        key,
        kind: "bookmark_moved",
        thread_id: Some(thread_id.to_string()),
        thread_name: Some(row.slug.clone()),
        what,
        choices: vec![
            Choice {
                name: "put-back".to_string(),
                text: format!(
                    "put {name} back on the finished tip {}",
                    chain::short(&target)
                ),
                owner_only: false,
            },
            Choice {
                name: "leave".to_string(),
                text: "leave it where it is; kiki will not move it".to_string(),
                owner_only: false,
            },
        ],
        advice: Vec::new(),
    }))
}

/// Puts a thread's bookmark back on its finished tip, after checking under
/// the locks that the problem shown is still the same. It moves only a
/// pointer, so no file changes and nothing is discarded.
fn put_back(
    cx: &Context<'_>,
    store: &mut Store,
    thread_id: &str,
    key: &str,
    actor: &str,
) -> Result<String, Failure> {
    let row = row(store, thread_id)?;
    let repo = close::repo_of(store, &row.repo_id)?;
    let depth = operations::depth(store, thread_id)?;
    let mut held = Held::new(&cx.locks);
    close::lock_thread(&mut held, thread_id, depth)?;
    match held.repo(&row.repo_id, operations::locks::COMMAND_WAIT) {
        Ok(()) => {}
        Err(operations::locks::Taken::Busy) => {
            return Err(Failure::new(
                6,
                "lock_busy",
                "another kk kept the repo busy for 30 seconds; try again",
            ));
        }
        Err(operations::locks::Taken::Failed(failure)) => return Err(failure),
    }
    let heads = crate::outside::jj::list_op_heads(&repo.op_heads_path)
        .map_err(|problem| Failure::outside("jj_unreadable", problem))?;
    let [op] = heads.as_slice() else {
        return Err(Failure::new(
            6,
            "several_heads",
            "jj has several operation heads right now; try again",
        ));
    };
    let chain = chain::read_thread(cx, store.reader(), &repo.root_path, op, thread_id)?;
    let still = chain
        .as_ref()
        .and_then(|chain| bookmark_key(thread_id, &chain.bookmark));
    let (Some(chain), Some(name)) = (chain, row.bookmark.as_deref()) else {
        return Err(Failure::new(4, "changed", "the thread changed; look again"));
    };
    if still.as_deref() != Some(key) {
        return Err(Failure::new(
            4,
            "changed",
            "the bookmark changed; look again",
        ));
    }
    let target = chain.tip.clone().unwrap_or(row.synced_base.clone());
    chain::set_bookmark(cx, &repo.root_path, name, &target, true, &held.fds())?;
    held.release_repo();
    let now = cx.now();
    store.write(|tx| {
        tx.execute(
            "UPDATE threads SET bookmark_commit = ?1 WHERE thread_id = ?2",
            params![target, thread_id],
        )
        .map_err(db("save where the bookmark is"))?;
        repair_event(tx, thread_id, key, "put-back", actor, now)
    })?;
    Ok(format!("{name} is back on {}", chain::short(&target)))
}

/// Stops listing a problem, and changes nothing else.
fn leave(
    cx: &Context<'_>,
    store: &mut Store,
    thread_id: &str,
    key: &str,
    actor: &str,
) -> Result<(), Failure> {
    let now = cx.now();
    store.write(|tx| repair_event(tx, thread_id, key, "leave", actor, now))
}

/// Closes a thread through cleanup: a failed creation's (`clean-up`), or
/// an open thread whose folder is missing (`close`).
fn close_by_repair(
    cx: &Context<'_>,
    store: &mut Store,
    thread_id: &str,
    folder_missing: bool,
    actor: &str,
) -> Result<(), Failure> {
    let row = row(store, thread_id)?;
    let repo = close::repo_of(store, &row.repo_id)?;
    let settings = config::Config::load()?.settings(Some(&repo.root_path));
    if !folder_missing {
        trash::check_same_disk(&row.workspace, &settings.paths.trash_dir)?;
    }
    let depth = operations::depth(store, thread_id)?;
    let mut held = Held::new(&cx.locks);
    close::lock_thread(&mut held, thread_id, depth)?;
    let mut plan = Plan {
        from: row.lifecycle.clone(),
        folder_missing,
        ..Plan::default()
    };
    if folder_missing {
        // The revisions stay in jj. Only a thread with none loses its
        // bookmark.
        let seen = crate::catchup::seen(store, &repo.repo_id)?;
        let op = seen
            .op_heads
            .first()
            .cloned()
            .ok_or_else(|| Failure::new(4, "no_trunk", "kiki has not read this repo yet"))?;
        let read = chain::read_thread(cx, store.reader(), &repo.root_path, &op, thread_id)
            .and_then(|chain| chain.ok_or_else(|| Failure::new(4, "changed", "jj lost it")));
        let (kept, unfinished, tip) = match read {
            Ok(chain) => (
                chain
                    .revisions
                    .iter()
                    .filter(|rev| rev.finished)
                    .map(|rev| rev.commit.clone())
                    .collect::<Vec<_>>(),
                chain
                    .revisions
                    .iter()
                    .filter(|rev| !rev.finished && !rev.empty)
                    .map(|rev| json!({ "commit": rev.commit, "change": rev.change }))
                    .collect::<Vec<_>>(),
                chain.tip,
            ),
            Err(_) => (Vec::new(), vec![json!({ "unknown": true })], None),
        };
        plan.how = if !kept.is_empty() {
            "kept"
        } else if !unfinished.is_empty() {
            "unfinished_only"
        } else {
            "no_changes"
        }
        .to_string();
        plan.delete_bookmark = plan.how == "no_changes";
        plan.kept = kept;
        plan.unfinished = unfinished;
        plan.tip = tip;
    } else {
        plan.how = "failed".to_string();
    }
    let now = cx.now();
    let trash_dir = settings.paths.trash_dir.clone();
    let days = settings.cleanup.trash_days;
    let operation_id = store
        .write(|tx| cleanup::begin(tx, thread_id, actor, &plan, &trash_dir, days, now))?
        .ok_or_else(|| Failure::new(4, "changed", "the thread changed; look again"))?;
    match cleanup::drive(cx, store, &operation_id, &mut held)? {
        Outcome::Done => Ok(()),
        Outcome::Failed(failure) => Err(failure),
        _ => {
            let error: Option<String> = store
                .reader()
                .query_row(
                    "SELECT error FROM operations WHERE operation_id = ?1",
                    [&operation_id],
                    |row| row.get(0),
                )
                .map_err(db("read the operation"))?;
            Err(Failure::failed(
                "cleanup_failed",
                format!("the cleanup did not finish: {}", error.unwrap_or_default()),
            ))
        }
    }
}

/// Moves a trash entry's folder to `to`, as a restore operation.
fn restore_to(
    cx: &Context<'_>,
    store: &mut Store,
    entry: &trash::Entry,
    to: &Path,
    actor: &str,
) -> Result<(), Failure> {
    if to.symlink_metadata().is_ok() {
        return Err(Failure::new(
            4,
            "path_taken",
            format!("{} is taken", to.display()),
        ));
    }
    let depth = operations::depth(store, &entry.thread_id)?;
    let mut held = Held::new(&cx.locks);
    close::lock_thread(&mut held, &entry.thread_id, depth)?;
    let now = cx.now();
    let operation_id = store.write(|tx| restore::begin(tx, entry, to, actor, now))?;
    match operations::drive(cx, store, &operation_id, &mut held, Mode::Live)? {
        Outcome::Done => Ok(()),
        Outcome::Failed(failure) => Err(failure),
        _ => Err(Failure::new(
            4,
            "restore_failed",
            "the folder was not restored",
        )),
    }
}

/// Makes a missing workspace folder again, as a `repair` operation.
fn recreate(
    cx: &Context<'_>,
    store: &mut Store,
    thread_id: &str,
    key: &str,
    actor: &str,
) -> Result<(), Failure> {
    let row = row(store, thread_id)?;
    let plan = json!({
        "choice": "recreate",
        "key": key,
        "workspace_name": row.workspace_name,
        "workspace_path": row.workspace,
    });
    run_repair(cx, store, &row, plan, actor)
}

/// Copies the folder to a recovery copy, then adds the workspace again.
fn add_again(
    cx: &Context<'_>,
    store: &mut Store,
    thread_id: &str,
    key: &str,
    actor: &str,
) -> Result<(), Failure> {
    let row = row(store, thread_id)?;
    let plan = deep::add_again_plan(cx, &row, key)?;
    run_repair(cx, store, &row, plan, actor)
}

/// Begins the `repair` operation of `plan` and drives it to its end.
fn run_repair(
    cx: &Context<'_>,
    store: &mut Store,
    row: &view::Row,
    plan: Value,
    actor: &str,
) -> Result<(), Failure> {
    let thread_id = row.thread_id.as_str();
    let key = plan["key"].as_str().unwrap_or_default().to_string();
    let choice = plan["choice"].as_str().unwrap_or_default().to_string();
    let depth = operations::depth(store, thread_id)?;
    let mut held = Held::new(&cx.locks);
    close::lock_thread(&mut held, thread_id, depth)?;
    let now = cx.now();
    let operation_id = store.write(|tx| {
        let id = operations::begin(tx, &REPAIR, &row.repo_id, thread_id, actor, &plan, now)?;
        repair_event(tx, thread_id, &key, &choice, actor, now)?;
        Ok(id)
    })?;
    let started = std::time::Instant::now();
    loop {
        match operations::drive(cx, store, &operation_id, &mut held, Mode::Live)? {
            Outcome::Done => return Ok(()),
            Outcome::Busy if started.elapsed() < operations::locks::COMMAND_WAIT => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Outcome::Failed(failure) => return Err(failure),
            _ => {
                let error: Option<String> = store
                    .reader()
                    .query_row(
                        "SELECT error FROM operations WHERE operation_id = ?1",
                        [&operation_id],
                        |row| row.get(0),
                    )
                    .map_err(db("read the operation"))?;
                let error = error.unwrap_or_default();
                let code = if error.contains("no longer") { 4 } else { 1 };
                return Err(Failure::new(
                    code,
                    "repair_failed",
                    format!("the folder was not made again: {error}"),
                ));
            }
        }
    }
}

/// The `repair` operation: one choice that is not itself another
/// operation. Making a missing folder again is one, and so is each
/// recovery choice ([`recovery`]). The plan says which, and each step
/// below hands the work to that choice's own step.
pub struct Repair;

pub static REPAIR: Repair = Repair;

const STEPS: &[&str] = &["save", "check_still_true", "apply", "prove"];

impl OperationKind for Repair {
    fn name(&self) -> &'static str {
        "repair"
    }

    fn steps(&self) -> &'static [&'static str] {
        STEPS
    }

    fn point(&self) -> Point {
        Point::StepStarted("apply")
    }

    fn step(&self, name: &str) -> Option<&'static dyn Step> {
        match name {
            "save" => Some(&SAVE),
            "check_still_true" => Some(&CHECK),
            "apply" => Some(&APPLY),
            "prove" => Some(&PROVE),
            _ => None,
        }
    }

    fn finish(&self, tx: &Transaction<'_>, op: &OperationRow, now: i64) -> Result<(), Failure> {
        if recovery::is_recovery(op) {
            recovery::finish(tx, op, now)?;
        }
        record_event(
            tx,
            &Event {
                at: now,
                repo_id: Some(&op.repo_id),
                thread_id: Some(&op.thread_id),
                actor: &op.actor,
                kind: "repair_done",
                level: "silent",
                detail: json!({ "choice": op.plan["choice"], "key": op.plan["key"] }),
            },
        )?;
        Ok(())
    }

    fn undone(&self, tx: &Transaction<'_>, op: &OperationRow, now: i64) -> Result<(), Failure> {
        if recovery::is_recovery(op) {
            recovery::undone(tx, op, now)?;
        }
        Ok(())
    }

    /// A recovery choice changes the thread's files, so after a crash it
    /// waits for a safe moment. Making a folder again changes no file
    /// that anyone uses.
    fn holds_back(
        &self,
        cx: &Context<'_>,
        store: &mut Store,
        op: &OperationRow,
    ) -> Result<Option<String>, Failure> {
        if recovery::is_recovery(op) {
            return recovery::holds_back(cx, store, op);
        }
        Ok(None)
    }
}

/// One step of the `repair` operation: the recovery choice's step, or the
/// one that makes a missing folder again.
struct ByChoice {
    recovery: &'static dyn Step,
    recreate: &'static dyn Step,
    repo_lock: bool,
}

impl ByChoice {
    fn pick(&self, op: &OperationRow) -> &'static dyn Step {
        if recovery::is_recovery(op) {
            self.recovery
        } else {
            self.recreate
        }
    }
}

static SAVE: ByChoice = ByChoice {
    recovery: &recovery::Save,
    recreate: &NothingToSave,
    repo_lock: true,
};
static CHECK: ByChoice = ByChoice {
    recovery: &recovery::StillTrue,
    recreate: &StillTrue,
    repo_lock: false,
};
static APPLY: ByChoice = ByChoice {
    recovery: &recovery::Apply,
    recreate: &Recreate,
    repo_lock: true,
};
static PROVE: ByChoice = ByChoice {
    recovery: &recovery::Prove,
    recreate: &Prove,
    repo_lock: true,
};

impl Step for ByChoice {
    fn needs_repo_lock(&self) -> bool {
        self.repo_lock
    }

    fn before(&self, cx: &Context<'_>, op: &OperationRow) -> Result<Value, Failure> {
        self.pick(op).before(cx, op)
    }

    fn run(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        before: &Value,
        locks: &[RawFd],
    ) -> Result<Value, Failure> {
        self.pick(op).run(cx, op, before, locks)
    }

    fn check(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        before: &Value,
    ) -> Result<Option<Value>, Failure> {
        self.pick(op).check(cx, op, before)
    }

    fn undo(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        before: &Value,
        locks: &[RawFd],
    ) -> Result<(), Failure> {
        self.pick(op).undo(cx, op, before, locks)
    }
}

/// A missing folder has nothing to save. For `add-again`, the folder
/// moves to its recovery copy, so `jj workspace add` finds no folder in
/// the way and no edit is lost.
struct NothingToSave;

fn adding_again(op: &OperationRow) -> bool {
    op.plan["choice"] == "add-again"
}

fn copy(op: &OperationRow) -> PathBuf {
    PathBuf::from(op.plan["copy"].as_str().unwrap_or_default())
}

impl Step for NothingToSave {
    fn needs_repo_lock(&self) -> bool {
        false
    }

    fn run(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
        _locks: &[RawFd],
    ) -> Result<Value, Failure> {
        if !adding_again(op) {
            return Ok(json!({}));
        }
        let name = op.plan["workspace_name"].as_str().unwrap_or_default();
        if super::create::workspace_names(cx, &op.root_path)?.contains(&name.to_string()) {
            return Err(Failure::new(
                4,
                "changed",
                "jj knows the workspace again, so nothing was done",
            ));
        }
        deep::move_folder(&folder(op), &copy(op))?;
        Ok(json!({ "copy": copy(op) }))
    }

    fn check(
        &self,
        _cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
    ) -> Result<Option<Value>, Failure> {
        if !adding_again(op) {
            return Ok(Some(json!({})));
        }
        let moved = folder(op).symlink_metadata().is_err() && copy(op).is_dir();
        Ok(moved.then(|| json!({ "copy": copy(op) })))
    }

    fn undo(
        &self,
        _cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
        _locks: &[RawFd],
    ) -> Result<(), Failure> {
        if adding_again(op) && folder(op).symlink_metadata().is_err() && copy(op).is_dir() {
            deep::move_folder(&copy(op), &folder(op))?;
        }
        Ok(())
    }
}

/// Step 2: the folder is still missing.
struct StillTrue;

impl Step for StillTrue {
    fn needs_repo_lock(&self) -> bool {
        false
    }

    fn run(
        &self,
        _cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
        _locks: &[RawFd],
    ) -> Result<Value, Failure> {
        // For `add-again`, the save step already moved the folder aside.
        if !adding_again(op) && folder(op).symlink_metadata().is_ok() {
            return Err(Failure::new(
                4,
                "changed",
                "the folder is no longer missing, so nothing was done",
            ));
        }
        Ok(json!({}))
    }

    fn check(
        &self,
        _cx: &Context<'_>,
        _op: &OperationRow,
        _before: &Value,
    ) -> Result<Option<Value>, Failure> {
        Ok(None)
    }

    fn undo(
        &self,
        _cx: &Context<'_>,
        _op: &OperationRow,
        _before: &Value,
        _locks: &[RawFd],
    ) -> Result<(), Failure> {
        Ok(())
    }
}

/// Step 3: forget the workspace and add it again at the last working
/// revision. jj keeps that revision, so the new `@` sits on it.
struct Recreate;

impl Step for Recreate {
    /// The commit to make it again on: the last `@`, or its parent if it
    /// was empty.
    fn before(&self, cx: &Context<'_>, op: &OperationRow) -> Result<Value, Failure> {
        // jj no longer knows the workspace, so the plan names the commit.
        if let Some(at) = op.plan["at"].as_str() {
            return Ok(json!({ "at": at }));
        }
        let name = op.plan["workspace_name"].as_str().unwrap_or_default();
        let output = cx.outside.jj.run(
            &op.root_path,
            &[
                "--ignore-working-copy",
                "log",
                "--no-graph",
                "-r",
                &format!("{}@", chain::quote(name)),
                "-T",
                r#"if(empty, parents.map(|c| c.commit_id()).join(","), commit_id) ++ "\n""#,
            ],
            &[],
        );
        let at = output
            .ok()
            .and_then(|out| out.stdout_text().lines().next().map(str::to_string))
            .and_then(|line| line.split(',').next().map(str::to_string));
        Ok(json!({ "at": at }))
    }

    fn run(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        before: &Value,
        locks: &[RawFd],
    ) -> Result<Value, Failure> {
        let name = op.plan["workspace_name"].as_str().unwrap_or_default();
        let folder = folder(op);
        let listed = super::create::workspace_names(cx, &op.root_path)?.contains(&name.to_string());
        if listed && folder.is_dir() {
            return Ok(json!({ "workspace": folder }));
        }
        let Some(at) = before["at"].as_str() else {
            return Err(Failure::failed(
                "no_revision",
                "kiki could not find the workspace's last working revision",
            ));
        };
        if listed {
            cx.outside
                .jj
                .run(
                    &op.root_path,
                    &["--ignore-working-copy", "workspace", "forget", name],
                    locks,
                )
                .map_err(|error| error.into_failure("jj_failed"))?;
        }
        crate::cleanup::prune_worktrees(cx, op);
        cx.outside
            .jj
            .run(
                &op.root_path,
                &[
                    "workspace",
                    "add",
                    "--name",
                    name,
                    "-r",
                    at,
                    &folder.to_string_lossy(),
                ],
                locks,
            )
            .map_err(|error| error.into_failure("jj_failed"))?;
        Ok(json!({ "workspace": folder, "at": at }))
    }

    fn check(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
    ) -> Result<Option<Value>, Failure> {
        let name = op.plan["workspace_name"].as_str().unwrap_or_default();
        let done = folder(op).is_dir()
            && super::create::workspace_names(cx, &op.root_path)?.contains(&name.to_string());
        Ok(done.then(|| json!({ "workspace": folder(op) })))
    }

    fn undo(
        &self,
        _cx: &Context<'_>,
        _op: &OperationRow,
        _before: &Value,
        _locks: &[RawFd],
    ) -> Result<(), Failure> {
        Err(Failure::failed(
            "cannot_undo",
            "a made folder is not taken away again",
        ))
    }
}

/// Step 4: proves the folder and the workspace are there.
struct Prove;

impl Step for Prove {
    fn run(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        before: &Value,
        _locks: &[RawFd],
    ) -> Result<Value, Failure> {
        Recreate.check(cx, op, before)?.ok_or_else(|| {
            Failure::failed("not_proved", "the folder or the workspace is still missing")
        })
    }

    fn check(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        before: &Value,
    ) -> Result<Option<Value>, Failure> {
        Recreate.check(cx, op, before)
    }

    fn undo(
        &self,
        _cx: &Context<'_>,
        _op: &OperationRow,
        _before: &Value,
        _locks: &[RawFd],
    ) -> Result<(), Failure> {
        Ok(())
    }
}

fn folder(op: &OperationRow) -> PathBuf {
    PathBuf::from(op.plan["workspace_path"].as_str().unwrap_or_default())
}

/// Whether a stuck operation may still be undone: it was going forward,
/// and had not yet passed the step after which it only goes forward.
fn can_undo(store: &Store, operation_id: &str, _kind: &str) -> Result<bool, Failure> {
    let Some((op, _)) = operations::load(store, operation_id)? else {
        return Ok(false);
    };
    let Some(kind) = operations::kind_of(&op) else {
        return Ok(false);
    };
    let (name, needs) = match kind.point() {
        Point::StepStarted(name) => (name, "started"),
        Point::StepDone(name) => (name, "done"),
    };
    let state: Option<String> = store
        .reader()
        .query_row(
            "SELECT state FROM operation_steps WHERE operation_id = ?1 AND kind = ?2",
            params![operation_id, name],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("read the operation's steps"))?;
    let passed = matches!(
        (state.as_deref(), needs),
        (Some("done"), _) | (Some("started"), "started")
    );
    let undoing: bool = store
        .reader()
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM events WHERE kind = 'operation_undoing'
               AND json_extract(detail, '$.operation_id') = ?1)",
            [operation_id],
            |row| row.get(0),
        )
        .map_err(db("read the operation's events"))?;
    Ok(!passed && !undoing)
}

/// Adds a problem for each thread with two live harness processes, and
/// for each harness that outlived the Rex server it was started in.
///
/// A harness counts while its process is not known to be gone, so one
/// kiki cannot read still shows. Each choice ends one run: `end-<attempt>`
/// for two harnesses, or `end` for one that outlived its server.
fn harness_problems(
    cx: &Context<'_>,
    store: &Store,
    threads: &[view::Row],
    found: &mut Vec<Problem>,
) -> Result<(), Failure> {
    let conn = store.reader();
    let server: Option<String> = conn
        .query_row(
            "SELECT instance_id FROM rex_server WHERE state = 'running'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("read the Rex server"))?
        .flatten();
    for row in threads {
        let runs = live_harnesses(cx, store, &row.thread_id)?;
        if runs.len() > 1 {
            let claimed = runs.iter().map(|run| run.attempt).max().unwrap_or(0);
            found.push(Problem {
                key: format!(
                    "two_harnesses:{}:{}",
                    row.thread_id,
                    runs.iter()
                        .map(|run| run.session_id.as_str())
                        .collect::<Vec<_>>()
                        .join(",")
                ),
                kind: "two_harnesses",
                thread_id: Some(row.thread_id.clone()),
                thread_name: Some(row.slug.clone()),
                what: format!("{} harness processes run for this thread", runs.len()),
                choices: runs
                    .iter()
                    .map(|run| Choice {
                        name: format!("end-{}", run.attempt),
                        text: format!(
                            "end process {} of attempt {}{}",
                            run.pid,
                            run.attempt,
                            if run.attempt == claimed {
                                ", the newest claim"
                            } else {
                                ""
                            }
                        ),
                        owner_only: true,
                    })
                    .collect(),
                advice: Vec::new(),
            });
        }
        for run in &runs {
            let Some(instance) = &run.rex_instance else {
                continue;
            };
            if server.as_ref() == Some(instance) {
                continue;
            }
            found.push(Problem {
                key: format!("outlived:{}", run.session_id),
                kind: "agent_outlived_server",
                thread_id: Some(row.thread_id.clone()),
                thread_name: Some(row.slug.clone()),
                what: format!(
                    "harness process {} still runs, but the Rex server it started in is gone",
                    run.pid
                ),
                choices: vec![Choice {
                    name: "end".to_string(),
                    text: format!("end process {}", run.pid),
                    owner_only: true,
                }],
                advice: Vec::new(),
            });
        }
    }
    Ok(())
}

/// One live harness run of a thread.
struct LiveHarness {
    session_id: String,
    attempt: i64,
    pid: i32,
    rex_instance: Option<String>,
}

/// The thread's harness runs that may still be going: a live row whose
/// process is not known to be gone, or an ended row whose process surely
/// still runs.
fn live_harnesses(
    cx: &Context<'_>,
    store: &Store,
    thread_id: &str,
) -> Result<Vec<LiveHarness>, Failure> {
    let conn = store.reader();
    let mut statement = conn
        .prepare(
            "SELECT session_id, attempt, pid, start_time, rex_instance, state FROM sessions
             WHERE thread_id = ?1 AND pid IS NOT NULL ORDER BY attempt",
        )
        .map_err(db("list the harnesses"))?;
    let rows: Vec<(LiveHarness, Option<i64>, String)> = statement
        .query_map([thread_id], |row| {
            Ok((
                LiveHarness {
                    session_id: row.get(0)?,
                    attempt: row.get(1)?,
                    pid: row.get::<_, i64>(2)? as i32,
                    rex_instance: row.get(4)?,
                },
                row.get(3)?,
                row.get(5)?,
            ))
        })
        .map_err(db("list the harnesses"))?
        .collect::<Result<_, _>>()
        .map_err(db("list the harnesses"))?;
    Ok(rows
        .into_iter()
        .filter(|(run, start_time, state)| {
            start_time.is_some_and(|start_time| {
                let liveness = cx.outside.processes.liveness(crate::outside::ProcessId {
                    pid: run.pid,
                    start_time,
                });
                if matches!(state.as_str(), "claimed" | "running") {
                    liveness != crate::outside::Liveness::Gone
                } else {
                    liveness == crate::outside::Liveness::Running
                }
            })
        })
        .map(|(run, _, _)| run)
        .collect())
}

/// The session row that choice `name` of a harness problem ends.
fn session_for(problem: &Problem, name: &str) -> Result<String, Failure> {
    let sessions: Vec<&str> = match problem.kind {
        "agent_outlived_server" => vec![problem.key.trim_start_matches("outlived:")],
        _ => problem
            .key
            .rsplit(':')
            .next()
            .unwrap_or_default()
            .split(',')
            .collect(),
    };
    let index = problem
        .choices
        .iter()
        .position(|choice| choice.name == name);
    match (problem.kind, index) {
        ("agent_outlived_server", Some(_)) => Ok(sessions[0].to_string()),
        (_, Some(at)) if at < sessions.len() => Ok(sessions[at].to_string()),
        _ => Err(Failure::new(
            4,
            "changed",
            "the harness changed; look again",
        )),
    }
}

/// Ends one harness run, for a harness problem.
fn end_one(
    cx: &Context<'_>,
    store: &mut Store,
    thread_id: &str,
    session_id: &str,
    key: &str,
    actor: &str,
) -> Result<String, Failure> {
    let depth = operations::depth(store, thread_id)?;
    let mut held = Held::new(&cx.locks);
    close::lock_thread(&mut held, thread_id, depth)?;
    let ended = super::ending::end_harness(cx, thread_id, session_id, "kk repair")?;
    let now = cx.now();
    store.write(|tx| repair_event(tx, thread_id, key, "end", actor, now))?;
    Ok(match ended.forced {
        Some(signal) => format!("the harness was ended with {signal}"),
        None => "the harness was ended".to_string(),
    })
}

fn running(store: &Store, thread_id: &str) -> Result<bool, Failure> {
    store
        .reader()
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM operations WHERE thread_id = ?1
               AND state IN ('running','undoing','stuck'))",
            [thread_id],
            |row| row.get(0),
        )
        .map_err(db("look for a running operation"))
}

fn last_event(store: &Store, thread_id: &str, kind: &str) -> Result<Option<i64>, Failure> {
    store
        .reader()
        .query_row(
            "SELECT MAX(seq) FROM events WHERE thread_id = ?1 AND kind = ?2",
            params![thread_id, kind],
            |row| row.get(0),
        )
        .map_err(db("read the events"))
}

fn left(store: &Store, key: &str) -> Result<bool, Failure> {
    store
        .reader()
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM events WHERE kind = 'repair_applied'
               AND json_extract(detail, '$.key') = ?1
               AND json_extract(detail, '$.choice') = 'leave')",
            [key],
            |row| row.get(0),
        )
        .map_err(db("read the events"))
}

fn last_plan(store: &Store, thread_id: &str, kind: &str) -> Result<Option<Value>, Failure> {
    let text: Option<String> = store
        .reader()
        .query_row(
            "SELECT plan FROM operations WHERE thread_id = ?1 AND kind = ?2
             ORDER BY operation_id DESC LIMIT 1",
            params![thread_id, kind],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("read the operation"))?;
    Ok(text.and_then(|text| serde_json::from_str(&text).ok()))
}

/// A held trash entry that was this thread's folder, if any.
fn held_entry_for(store: &Store, row: &view::Row) -> Result<Option<trash::Entry>, Failure> {
    Ok(trash::entries(store.reader(), None)?
        .into_iter()
        .filter(|entry| {
            entry.thread_id == row.thread_id
                && entry.state == "held"
                && entry.original_path == row.workspace
        })
        .max_by_key(|entry| entry.moved_at))
}

/// Where `restore-beside` puts an entry: next to its old path, with the
/// entry's short name added.
fn beside(entry: &trash::Entry) -> PathBuf {
    let mut path = entry.original_path.clone().into_os_string();
    path.push(format!("-late-{}", entry.short()));
    PathBuf::from(path)
}

fn row(store: &Store, thread_id: &str) -> Result<view::Row, Failure> {
    view::row(store.reader(), thread_id)?
        .ok_or_else(|| Failure::new(2, "no_thread", format!("there is no thread {thread_id}")))
}

fn repair_event(
    tx: &Transaction<'_>,
    thread_id: &str,
    key: &str,
    choice: &str,
    actor: &str,
    now: i64,
) -> Result<(), Failure> {
    let repo_id: Option<String> = tx
        .query_row(
            "SELECT repo_id FROM threads WHERE thread_id = ?1",
            [thread_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("read the thread"))?;
    record_event(
        tx,
        &Event {
            at: now,
            repo_id: repo_id.as_deref(),
            thread_id: Some(thread_id),
            actor,
            kind: "repair_applied",
            level: "silent",
            detail: json!({ "key": key, "choice": choice }),
        },
    )?;
    Ok(())
}

fn query<T>(
    store: &Store,
    sql: &str,
    map: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>, Failure> {
    let conn = store.reader();
    let mut statement = conn.prepare(sql).map_err(db("read the journal"))?;
    statement
        .query_map([], map)
        .map_err(db("read the journal"))?
        .collect::<Result<_, _>>()
        .map_err(db("read the journal"))
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
