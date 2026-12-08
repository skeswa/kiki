//! The repair problems that kiki finds only by asking jj or Rex, plus a
//! cleanup that found its folder in two places
//! (`docs/reference/book/03-threads.md#repair`):
//!
//! | Problem                           | Choices                                   |
//! | --------------------------------- | ----------------------------------------- |
//! | the workspace is missing in jj    | `add-again`: copy the folder to a         |
//! |                                   | recovery copy, then add the workspace     |
//! | the terminal is missing           | `restart`: a new terminal resumes         |
//! | two terminals                     | `end-<n>` one, owner only                 |
//! | folder both in place and in trash | `use-folder` or `use-trash`; the other    |
//! |                                   | stays in the trash as its own entry       |
//!
//! Asking jj and Rex costs a program run and a socket call for each repo,
//! so only `kk repair` and the watcher, `kk watch`, look for the first
//! three. The watcher saves what it finds with the time of the check
//! ([`super::findings`]). `kk ls` and the attention list read those saved
//! results and never ask jj or Rex themselves (D-0037).

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use super::{Choice, Problem, repair_event, resume, running};
use crate::catchup::Repo;
use crate::cleanup::trash;
use crate::failure::Failure;
use crate::operations::{self, Context};
use crate::store::Store;
use crate::thread::{rex_server, view};

/// How long to wait for the Rex server to answer.
const CALL_WAIT: Duration = Duration::from_secs(5);

/// The problems found by asking jj and Rex, for open threads with no
/// operation running.
pub fn problems(
    cx: &Context<'_>,
    store: &Store,
    repos: &[Repo],
    thread: Option<&str>,
) -> Result<Vec<Problem>, Failure> {
    Ok(check(cx, store, repos, thread)?.problems)
}

/// What one round of deep checks found, and which checks it finished.
pub struct Checked {
    pub problems: Vec<Problem>,
    /// Each thread and check that ran to the end: `workspace` or
    /// `terminal`. A check that could not run, say because Rex did not
    /// answer, is not here, so its earlier result is kept.
    pub done: Vec<(String, &'static str)>,
}

/// The problem kinds that each check looks for.
pub fn kinds_of(check: &str) -> &'static [&'static str] {
    match check {
        "workspace" => &["workspace_unknown"],
        "terminal" => &["terminal_missing", "two_terminals"],
        _ => &[],
    }
}

/// Runs the deep checks and says which ones finished.
pub fn check(
    cx: &Context<'_>,
    store: &Store,
    repos: &[Repo],
    thread: Option<&str>,
) -> Result<Checked, Failure> {
    let mut done = Vec::new();
    let mut found = Vec::new();
    let conn = store.reader();
    let mut open = Vec::new();
    for repo in repos {
        let rows: Vec<view::Row> = view::rows(conn, &repo.repo_id, false)?
            .into_iter()
            .filter(|row| thread.is_none_or(|id| id == row.thread_id))
            .filter(|row| matches!(row.lifecycle.as_str(), "active" | "proposed" | "arrived"))
            .collect();
        let mut idle = Vec::new();
        for row in rows {
            if !running(store, &row.thread_id)? {
                idle.push(row);
            }
        }
        if idle.is_empty() {
            continue;
        }
        // Listing changes nothing, so jj is read at its one operation
        // head. With several heads, kiki skips this check until catch-up
        // has joined them (`02-invariants.md#looking-changes-nothing`).
        if let Some(names) = workspace_names_now(cx, repo) {
            for row in &idle {
                if row.workspace.is_dir() && !names.contains(&row.workspace_name) {
                    found.push(workspace_unknown(row));
                }
                done.push((row.thread_id.clone(), "workspace"));
            }
        }
        open.extend(idle);
    }
    terminals(cx, store, &open, &mut found, &mut done)?;
    Ok(Checked {
        problems: found,
        done,
    })
}

/// The names of the workspaces jj knows, read at its one operation head.
fn workspace_names_now(cx: &Context<'_>, repo: &Repo) -> Option<Vec<String>> {
    let op = crate::catchup::one_head(repo, "kk repair").ok()?;
    let output = cx
        .outside
        .jj
        .read_at(
            &repo.root_path,
            &op,
            &["workspace", "list", "-T", r#"name ++ "\n""#],
        )
        .ok()?;
    Some(output.stdout_text().lines().map(str::to_string).collect())
}

fn workspace_unknown(row: &view::Row) -> Problem {
    Problem {
        key: format!("workspace_unknown:{}", row.thread_id),
        kind: "workspace_unknown",
        thread_id: Some(row.thread_id.clone()),
        thread_name: Some(row.slug.clone()),
        what: format!(
            "jj no longer knows its workspace {}, but the folder {} is there",
            row.workspace_name,
            row.workspace.display()
        ),
        choices: vec![Choice {
            name: "add-again".to_string(),
            text: "copy the folder to a recovery copy, then add the workspace again at its \
                   newest finished revision"
                .to_string(),
            owner_only: false,
        }],
        advice: Vec::new(),
    }
}

/// Terminal problems. Kiki asks Rex only when its server runs and some
/// thread has a terminal; a server that does not answer is its own
/// problem, `rex_server_bad`.
fn terminals(
    cx: &Context<'_>,
    store: &Store,
    open: &[view::Row],
    found: &mut Vec<Problem>,
    done: &mut Vec<(String, &'static str)>,
) -> Result<(), Failure> {
    let (with_terminal, without): (Vec<&view::Row>, Vec<&view::Row>) =
        open.iter().partition(|row| row.rex_session.is_some());
    // A thread with no terminal has no terminal problem to find.
    for row in without {
        done.push((row.thread_id.clone(), "terminal"));
    }
    if with_terminal.is_empty() || rex_server::bad_now(store.reader())?.is_some() {
        return Ok(());
    }
    let socket = rex_server::spec(&cx.state_dir).socket;
    let Ok(mut connection) = cx.outside.rex.connect(&socket, CALL_WAIT) else {
        return Ok(());
    };
    let Ok(listed) = connection.call("session.list", json!({})) else {
        return Ok(());
    };
    let sessions: Vec<&str> = listed["sessions"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|session| session["session_id"].as_str())
                .collect()
        })
        .unwrap_or_default();
    for row in with_terminal {
        let session = row.rex_session.as_deref().unwrap_or_default();
        if !sessions.contains(&session) {
            found.push(Problem {
                key: format!("terminal_missing:{}:{session}", row.thread_id),
                kind: "terminal_missing",
                thread_id: Some(row.thread_id.clone()),
                thread_name: Some(row.slug.clone()),
                what: format!("its terminal, Rex session {session}, is gone"),
                choices: vec![Choice {
                    name: "restart".to_string(),
                    text: "make a new terminal and resume the agent's conversation".to_string(),
                    owner_only: false,
                }],
                advice: Vec::new(),
            });
            done.push((row.thread_id.clone(), "terminal"));
            continue;
        }
        let Ok(reply) = connection.call("session.list_blocks", json!({ "session_id": session }))
        else {
            continue;
        };
        done.push((row.thread_id.clone(), "terminal"));
        let blocks: Vec<String> = reply["blocks"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|block| block["block_id"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        if blocks.len() < 2 {
            continue;
        }
        // The terminal of the newest attempt is the one that claimed it.
        let claimed: Option<String> = store
            .reader()
            .query_row(
                "SELECT rex_block FROM sessions WHERE thread_id = ?1
                 ORDER BY attempt DESC LIMIT 1",
                [&row.thread_id],
                |r| r.get(0),
            )
            .ok()
            .flatten();
        found.push(Problem {
            key: format!(
                // Rex ids hold colons, so `|` separates the parts.
                "two_terminals:{}|{session}|{}",
                row.thread_id,
                blocks.join(",")
            ),
            kind: "two_terminals",
            thread_id: Some(row.thread_id.clone()),
            thread_name: Some(row.slug.clone()),
            what: format!("its Rex session {session} has {} terminals", blocks.len()),
            choices: blocks
                .iter()
                .map(|block| Choice {
                    name: choice_name(block),
                    text: format!(
                        "end terminal {block}{}",
                        if claimed.as_deref() == Some(block) {
                            ", which claimed the newest attempt"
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
    Ok(())
}

/// `end-3` for the terminal `block:3`.
fn choice_name(block: &str) -> String {
    format!("end-{}", block.rsplit(':').next().unwrap_or(block))
}

/// The folder and trash path of a stuck cleanup whose folder is in both
/// places, as when someone copied the folder back by hand.
pub fn both_present(
    store: &Store,
    operation_id: &str,
) -> Result<Option<(PathBuf, PathBuf)>, Failure> {
    let Some((op, _)) = operations::load(store, operation_id)? else {
        return Ok(None);
    };
    let (Some(folder), Some(target)) = (
        op.plan["workspace_path"].as_str(),
        op.plan["trash_path"].as_str(),
    ) else {
        return Ok(None);
    };
    let (folder, target) = (PathBuf::from(folder), PathBuf::from(target));
    let both = folder.symlink_metadata().is_ok() && target.symlink_metadata().is_ok();
    Ok(both.then_some((folder, target)))
}

pub fn both_problem(
    operation_id: &str,
    thread_id: String,
    thread_name: Option<String>,
    (folder, target): (PathBuf, PathBuf),
) -> Problem {
    Problem {
        key: format!("both_present:{operation_id}"),
        kind: "both_present",
        thread_id: Some(thread_id),
        thread_name,
        what: format!(
            "its cleanup found the folder both in place at {} and in the trash at {}; look at \
             both, then pick one",
            folder.display(),
            target.display()
        ),
        choices: vec![
            Choice {
                name: "use-folder".to_string(),
                text: "the folder in place is the thread's; the copy in the trash stays there \
                       as its own entry"
                    .to_string(),
                owner_only: false,
            },
            Choice {
                name: "use-trash".to_string(),
                text: "the copy in the trash is the thread's; the folder in place goes to the \
                       trash as its own entry"
                    .to_string(),
                owner_only: false,
            },
        ],
        advice: Vec::new(),
    }
}

/// Moves the copy not picked into the trash as an entry of its own, then
/// lets the cleanup go on with the picked one.
pub fn pick_copy(
    cx: &Context<'_>,
    store: &mut Store,
    problem: &Problem,
    choice: &str,
) -> Result<String, Failure> {
    let operation_id = problem.key.trim_start_matches("both_present:").to_string();
    let Some((folder, target)) = both_present(store, &operation_id)? else {
        return Err(Failure::new(
            4,
            "changed",
            "the folder is no longer in both places, so nothing was done",
        ));
    };
    let (op, _) = operations::load(store, &operation_id)?
        .ok_or_else(|| Failure::new(4, "changed", "the cleanup is gone"))?;
    let trash_dir = PathBuf::from(op.plan["trash_dir"].as_str().unwrap_or_default());
    let days = op.plan["trash_days"].as_u64().unwrap_or(7) as u32;
    let other = if choice == "use-folder" {
        &target
    } else {
        &folder
    };
    let moved = trash::move_in(
        cx,
        &op.repo_id,
        &op.thread_id,
        other,
        &trash_dir,
        days,
        None,
    )?;
    let done = resume(cx, store, &operation_id, false, &problem.key)?;
    Ok(format!(
        "{} is in the trash at {}; {done}",
        other.display(),
        moved.display()
    ))
}

/// Starts the `repair` operation that copies the folder aside and adds
/// the workspace again.
pub fn add_again_plan(cx: &Context<'_>, row: &view::Row, key: &str) -> Result<Value, Failure> {
    let at = row
        .tip_commit
        .clone()
        .unwrap_or_else(|| row.synced_base.clone());
    let recovery = cx.state_dir.join("recovery");
    crate::update::save::private_folder(&recovery)?;
    Ok(json!({
        "choice": "add-again",
        "key": key,
        "workspace_name": row.workspace_name,
        "workspace_path": row.workspace,
        "copy": recovery.join(crate::store::new_id()),
        "at": at,
    }))
}

/// Moves `from` to `to`: a rename, or a copy and delete across disks.
pub fn move_folder(from: &Path, to: &Path) -> Result<(), Failure> {
    let failed = |error: std::io::Error| {
        Failure::failed(
            "copy_failed",
            format!(
                "could not copy {} to {}: {error}",
                from.display(),
                to.display()
            ),
        )
    };
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    if to.exists() {
        std::fs::remove_dir_all(to).map_err(failed)?;
    }
    copy_tree(from, to).map_err(failed)?;
    std::fs::remove_dir_all(from).map_err(failed)
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else if kind.is_symlink() {
            std::os::unix::fs::symlink(std::fs::read_link(entry.path())?, &target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

/// Makes a new terminal for the thread and resumes its agent.
pub fn restart(
    cx: &Context<'_>,
    store: &mut Store,
    row: &view::Row,
    key: &str,
    actor: &str,
) -> Result<String, Failure> {
    let now = cx.now();
    store.write(|tx| repair_event(tx, &row.thread_id, key, "restart", actor, now))?;
    let restarted =
        super::super::restart::restart(cx, store, &row.workspace, Some(&row.slug), None, false)?;
    Ok(format!(
        "a new terminal resumes its agent, with account {}",
        restarted.account
    ))
}

/// Ends one of two terminals in the thread's Rex session.
pub fn end_terminal(
    cx: &Context<'_>,
    store: &mut Store,
    thread_id: &str,
    problem: &Problem,
    choice: &str,
    actor: &str,
) -> Result<String, Failure> {
    let mut parts = problem.key.split('|');
    let (Some(session), Some(blocks)) = (parts.nth(1), parts.next()) else {
        return Err(Failure::new(
            4,
            "changed",
            "the terminals changed; look again",
        ));
    };
    let Some(block) = blocks.split(',').find(|block| choice_name(block) == choice) else {
        return Err(Failure::new(
            4,
            "changed",
            "the terminals changed; look again",
        ));
    };
    let socket = rex_server::spec(&cx.state_dir).socket;
    let mut connection = cx
        .outside
        .rex
        .connect(&socket, CALL_WAIT)
        .map_err(|error| Failure::new(5, "rex_unavailable", error.to_string()))?;
    connection
        .call(
            "block.close",
            json!({ "session_id": session, "block_id": block }),
        )
        .map_err(|error| Failure::new(5, "rex_unavailable", error.to_string()))?;
    let now = cx.now();
    store.write(|tx| repair_event(tx, thread_id, &problem.key, choice, actor, now))?;
    Ok(format!("terminal {block} was ended"))
}
