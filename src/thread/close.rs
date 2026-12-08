//! Closing a thread: `kk close`, without gates. See
//! `docs/reference/book/03-threads.md#closing-a-thread` and
//! `docs/reference/book/09-commands.md#kk-close`.
//!
//! Close catches up, saves the folder with jj (a "snapshot"), reads the
//! thread's chain of revisions, and then uses the first row of the book's
//! table that fits:
//!
//! | The thread has                        | What close does                           |
//! | ------------------------------------- | ----------------------------------------- |
//! | unfinished work, no `--unfinished`    | refuse, naming the files and `kk done`    |
//! | work that arrived                     | cleanup, and the bookmark goes            |
//! | no changes ever                       | cleanup, and the bookmark goes            |
//! | only unfinished work, `--unfinished`  | cleanup; the revisions stay in jj         |
//! | finished work, no parent, `--keep`    | keep revisions and bookmark, cleanup      |
//! | finished work, no parent, no flag     | show the plan and ask, then as `--keep`   |
//!
//! Gates, folds, and pull requests come with Stage 3 of
//! `docs/reference/book/15-build-sequencing.md`, and child threads with
//! Stage 2. Until then, close refuses the rows that need them with exit
//! code 4 and says so.
//!
//! Close never asks while it holds a lock. After the owner answers, it
//! takes the locks again, saves and reads again, and works out the plan
//! once more. If the plan changed, it does nothing and exits with code 4
//! (`docs/reference/book/04-authority.md#confirming-destructive-commands`).

use std::path::{Path, PathBuf};

use rusqlite::OptionalExtension;
use serde_json::{Value, json};

use super::{unsaved, view, which};
use crate::catchup::{self, Repo};
use crate::chain::{self, Chain};
use crate::cleanup::{self, Plan, trash};
use crate::config::{self, Approval, Settings};
use crate::failure::Failure;
use crate::operations::locks::{COMMAND_WAIT, Held, Taken};
use crate::operations::{self, Context, Outcome};
use crate::outside::clock::utc_text;
use crate::outside::jj;
use crate::store::Store;

/// What `kk close` was asked for.
#[derive(Debug, Clone, Default)]
pub struct Request {
    pub thread: Option<String>,
    pub fold: bool,
    pub keep: bool,
    pub pr: bool,
    pub unfinished: bool,
    pub cancel: bool,
    pub with_children: bool,
}

/// What `kk close` did.
#[derive(Debug, Clone)]
pub struct Closed {
    pub thread_id: String,
    pub name: String,
    /// `kept`, `no_changes`, `unfinished_only`, or `arrived`.
    pub how: String,
    /// Finished revisions that stay in jj, newest first.
    pub kept: Vec<String>,
    /// Unfinished revisions that stay in jj, as `{commit, change}`.
    pub unfinished: Vec<Value>,
    /// The bookmark that stays, if any.
    pub bookmark: Option<String>,
    pub trash_path: Option<PathBuf>,
    pub delete_after: Option<i64>,
    /// Problems that did not stop the close.
    pub warnings: Vec<String>,
}

/// Asks the owner a question at the terminal: `(plan, question, flag)`.
pub type Ask<'a> = &'a mut dyn FnMut(&str, &str, Option<&str>) -> Result<bool, Failure>;

/// Closes a thread, as `kk close` does.
pub fn close(
    cx: &Context<'_>,
    store: &mut Store,
    cwd: &Path,
    request: &Request,
    ask: Ask<'_>,
) -> Result<Closed, Failure> {
    let thread_id = which::one(store, request.thread.as_deref(), cwd, "kk close")?;
    let row = view::row(store.reader(), &thread_id)?
        .ok_or_else(|| Failure::new(2, "no_thread", format!("there is no thread {thread_id}")))?;
    let repo = repo_of(store, &row.repo_id)?;
    let settings = config::Config::load()?.settings(Some(&repo.root_path));
    let actor = super::create::caller_name();

    check_caller(store, &row, request)?;
    check_flags(store, &row, request, &settings)?;
    check_state(store, &row, request)?;
    if row.workspace.symlink_metadata().is_err() {
        return Err(Failure::new(
            4,
            "folder_missing",
            format!(
                "the folder of {}, {}, is missing",
                row.slug,
                row.workspace.display()
            ),
        )
        .with_next(format!("kk repair {}", row.slug)));
    }
    trash::check_same_disk(&row.workspace, &settings.paths.trash_dir)?;

    let depth = operations::depth(store, &thread_id)?;
    let mut held = Held::new(&cx.locks);
    lock_thread(&mut held, &thread_id, depth)?;
    let mut decided = decide(cx, store, &mut held, &repo, &row, request, &settings)?;

    if let Some(question) = decided.question.clone() {
        // Never hold a lock while a person reads.
        drop(held);
        if !ask(&question, "Close it?", Some("--keep"))? {
            return Err(Failure::failed("declined", "nothing was done"));
        }
        held = Held::new(&cx.locks);
        lock_thread(&mut held, &thread_id, depth)?;
        let again = decide(
            cx,
            store,
            &mut held,
            &repo,
            &row,
            &Request {
                keep: true,
                ..request.clone()
            },
            &settings,
        )?;
        let ending = ending_text(cx, store, &row)?;
        let shown_again = plan_text(&row, &again.plan, &settings, cx.now(), ending.as_deref());
        if shown_again != question {
            return Err(Failure::new(
                4,
                "plan_changed",
                format!(
                    "the plan changed while you read it, so nothing was done. The new plan:\n{shown_again}"
                ),
            ));
        }
        decided = again;
    }

    let now = cx.now();
    let trash_dir = settings.paths.trash_dir.clone();
    let days = settings.cleanup.trash_days;
    let operation_id = store
        .write(|tx| cleanup::begin(tx, &thread_id, &actor, &decided.plan, &trash_dir, days, now))?
        .ok_or_else(|| {
            Failure::new(
                4,
                "thread_changed",
                format!("{} changed while kiki looked at it; try again", row.slug),
            )
        })?;
    let outcome = cleanup::drive(cx, store, &operation_id, &mut held)?;
    let (plan, error, ended) = finished_op(store, &operation_id)?;
    match outcome {
        Outcome::Done => {}
        Outcome::Undone => {
            let error = error.unwrap_or_else(|| "an unknown error".to_string());
            let code = if error.contains("late edit") { 4 } else { 1 };
            return Err(Failure::new(
                code,
                if code == 4 {
                    "late_edit"
                } else {
                    "cleanup_failed"
                },
                format!("{} was not closed: {error}", row.slug),
            )
            .with_next(format!("kk status {}", row.slug)));
        }
        Outcome::Stuck => {
            return Err(Failure::failed(
                "operation_stuck",
                format!(
                    "closing {} is stuck: {}",
                    row.slug,
                    error.unwrap_or_default()
                ),
            )
            .with_next(format!("kk repair {}", row.slug)));
        }
        Outcome::Failed(failure) => return Err(failure),
        Outcome::Waiting | Outcome::Busy => {
            return Err(Failure::new(
                6,
                "repo_lock_busy",
                "another kk kept the repo lock for too long; catch-up finishes this close",
            ));
        }
    }
    let mut warnings = Vec::new();
    for pid in ended["left_in_folder"].as_array().into_iter().flatten() {
        warnings.push(format!(
            "process {pid} was still working in {}; kiki left it alone, and it may write into the trash",
            row.workspace.display()
        ));
    }
    if decided.plan.how == "kept" {
        warnings.push(format!(
            "{} kept {} finished revision(s){}; nothing was proposed or landed",
            row.slug,
            decided.plan.kept.len(),
            row.bookmark
                .as_ref()
                .map_or_else(String::new, |b| format!(" and bookmark {b}"))
        ));
    }
    let delete_after: Option<i64> = store
        .reader()
        .query_row(
            "SELECT delete_after FROM trash WHERE entry_id = ?1",
            [plan["entry_id"].as_str()],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("read the trash entry"))?
        .flatten();
    let bookmark: Option<String> = store
        .reader()
        .query_row(
            "SELECT bookmark FROM threads WHERE thread_id = ?1",
            [&thread_id],
            |row| row.get(0),
        )
        .map_err(db("read the bookmark"))?;
    Ok(Closed {
        thread_id,
        name: row.slug.clone(),
        how: decided.plan.how.clone(),
        kept: decided.plan.kept.clone(),
        unfinished: decided.plan.unfinished.clone(),
        bookmark,
        trash_path: plan["trash_path"].as_str().map(PathBuf::from),
        delete_after,
        warnings,
    })
}

/// The decision, and the question to ask first if there is one.
struct Decided {
    plan: Plan,
    question: Option<String>,
}

/// Saves the folder, reads the chain, and picks the row of the table.
/// The caller holds the thread lock in `held`.
fn decide(
    cx: &Context<'_>,
    store: &mut Store,
    held: &mut Held,
    repo: &Repo,
    row: &view::Row,
    request: &Request,
    settings: &Settings,
) -> Result<Decided, Failure> {
    match held.repo(&repo.repo_id, COMMAND_WAIT) {
        Ok(()) => {}
        Err(Taken::Busy) => return Err(busy()),
        Err(Taken::Failed(failure)) => return Err(failure),
    }
    let read = (|| {
        unsaved::guard(
            cx,
            store,
            &row.thread_id,
            unsaved::Action::Close,
            &held.fds(),
        )?;
        let heads = jj::list_op_heads(&repo.op_heads_path)
            .map_err(|problem| Failure::outside("jj_unreadable", problem))?;
        let [op] = heads.as_slice() else {
            return Err(Failure::new(
                6,
                "several_heads",
                "jj has several operation heads right now; run kk close again",
            ));
        };
        tip_not_below(cx, repo, op, row)?;
        chain::read_thread(cx, store.reader(), &repo.root_path, op, &row.thread_id)?.ok_or_else(
            || {
                Failure::new(
                    4,
                    "workspace_missing",
                    format!("jj does not list the workspace of {}", row.slug),
                )
                .with_next(format!("kk repair {}", row.slug))
            },
        )
    })();
    held.release_repo();
    let chain = read?;
    let ending = ending_text(cx, store, row)?;
    pick(row, &chain, request, settings, cx.now(), ending.as_deref())
}

/// What a close will end, for the plan's `end` line, such as
/// `1 agent, 2 terminals` (`docs/reference/book/09-commands.md#confirmation`).
/// Rex is asked how many terminals the thread's session has; if it cannot
/// be asked, only the agents are counted.
fn ending_text(
    cx: &Context<'_>,
    store: &Store,
    row: &view::Row,
) -> Result<Option<String>, Failure> {
    let agents = super::ending::live_runs(cx, store, &row.thread_id)?.len();
    let terminals = row
        .rex_session
        .as_deref()
        .map_or(0, |session| super::ending::count_terminals(cx, session));
    let plural = |n: usize, word: &str| format!("{n} {word}{}", if n == 1 { "" } else { "s" });
    Ok(match (agents, terminals) {
        (0, 0) => None,
        (agents, 0) => Some(plural(agents, "agent")),
        (0, terminals) => Some(plural(terminals, "terminal")),
        (agents, terminals) => Some(format!(
            "{}, {}",
            plural(agents, "agent"),
            plural(terminals, "terminal")
        )),
    })
}

/// Picks the row of the close table for a chain that was just read.
fn pick(
    row: &view::Row,
    chain: &Chain,
    request: &Request,
    settings: &Settings,
    now: i64,
    ending: Option<&str>,
) -> Result<Decided, Failure> {
    if let Some(why) = &chain.diverged {
        return Err(
            Failure::new(4, "diverged", format!("{} is diverged: {why}", row.slug))
                .with_next(format!("kk repair {}", row.slug)),
        );
    }
    let covered_head = chain.revisions.first().map(|rev| rev.commit.clone());
    let tip_at = chain
        .tip
        .as_ref()
        .and_then(|tip| chain.revisions.iter().position(|rev| &rev.commit == tip))
        .unwrap_or(chain.revisions.len());
    let unfinished: Vec<Value> = chain.revisions[..tip_at]
        .iter()
        .filter(|rev| !rev.empty)
        .map(|rev| json!({ "commit": rev.commit, "change": rev.change }))
        .collect();
    let kept: Vec<String> = chain.revisions[tip_at..]
        .iter()
        .filter(|rev| rev.finished)
        .map(|rev| rev.commit.clone())
        .collect();

    if !chain.unfinished_files.is_empty() && !request.unfinished {
        let files: Vec<&String> = chain.unfinished_files.iter().collect();
        return Err(Failure::new(
            4,
            "unfinished",
            format!(
                "{} has unfinished work in {} file(s): {}. Finish it with kk done, \
                 or keep it unfinished with --unfinished",
                row.slug,
                files.len(),
                files
                    .iter()
                    .map(|file| file.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        )
        .with_next("kk done -m \"<what and why>\"")
        .with_next(format!("kk close {} --unfinished", row.slug)));
    }

    let mut plan = Plan {
        covered_head,
        tip: chain.tip.clone(),
        kept: kept.clone(),
        unfinished: unfinished.clone(),
        from: row.lifecycle.clone(),
        ..Plan::default()
    };
    if row.lifecycle == "arrived" {
        plan.how = "arrived".to_string();
        plan.delete_bookmark = true;
        return Ok(Decided {
            plan,
            question: None,
        });
    }
    if kept.is_empty() {
        if unfinished.is_empty() {
            plan.how = "no_changes".to_string();
            plan.delete_bookmark = true;
        } else {
            plan.how = "unfinished_only".to_string();
        }
        return Ok(Decided {
            plan,
            question: None,
        });
    }

    // Finished work with no parent thread. Children, and so folds, come
    // with Stage 2; `check_flags` refused `--fold` already.
    plan.how = "kept".to_string();
    if request.keep {
        return Ok(Decided {
            plan,
            question: None,
        });
    }
    let gate = &settings.arrive_trunk;
    if gate.approval == Approval::Pr {
        return Err(not_built(
            "pull requests to trunk are not built yet (Stage 3); pass --keep to keep the work",
        ));
    }
    if !gate.checks.is_empty() || gate.approval == Approval::Human {
        return Err(not_built(
            "the [arrive.trunk] gates are not built yet (Stage 3); pass --keep to keep the work without them",
        ));
    }
    let question = plan_text(row, &plan, settings, now, ending);
    Ok(Decided {
        plan,
        question: Some(question),
    })
}

/// The plan that the owner reads before a close that keeps work.
fn plan_text(
    row: &view::Row,
    plan: &Plan,
    settings: &Settings,
    now: i64,
    ending: Option<&str>,
) -> String {
    let until = utc_text(now + i64::from(settings.cleanup.trash_days) * trash::DAY_MS);
    let mut lines = vec![format!(
        "{} has {} finished revision(s) that are not on trunk.",
        row.slug,
        plan.kept.len()
    )];
    let shorts: Vec<&str> = plan.kept.iter().map(|commit| short(commit)).collect();
    lines.push(format!(
        "  keep    revisions {}{}",
        shorts.join(", "),
        row.bookmark
            .as_ref()
            .map_or_else(String::new, |b| format!(" and bookmark {b}"))
    ));
    if !plan.unfinished.is_empty() {
        let ids: Vec<&str> = plan
            .unfinished
            .iter()
            .filter_map(|rev| rev["commit"].as_str().map(short))
            .collect();
        lines.push(format!("  keep    unfinished revisions {}", ids.join(", ")));
    }
    if let Some(ending) = ending {
        lines.push(format!("  end     {ending}"));
    }
    lines.push(format!(
        "  trash   {} (until {}), with its ignored files",
        row.workspace.display(),
        &until[..10]
    ));
    lines.join("\n")
}

/// Who may close: the owner, or an autonomous agent for threads in its
/// reach, and never its own
/// (`docs/reference/book/04-authority.md#what-an-agent-may-do`).
///
/// A thread that the owner started on top of a helper is in no agent's
/// reach. So while one sits anywhere below the helper, only the owner
/// may close that helper.
fn check_caller(store: &Store, row: &view::Row, request: &Request) -> Result<(), Failure> {
    let Some(agent) = crate::caller::current().agent_thread().map(str::to_string) else {
        return Ok(());
    };
    crate::caller::require_descendant(store, &row.thread_id, "kk close")?;
    crate::caller::require_owner_flag(request.pr, "--pr")?;
    crate::caller::require_owner_flag(request.with_children, "--with-children")?;
    for below in open_descendants(store, &row.thread_id)? {
        if !crate::caller::in_reach(store.reader(), &agent, &below.0)? {
            return Err(Failure::new(
                3,
                "owner_thread_on_top",
                format!(
                    "the owner's thread {} sits on {}, so only the owner may close it",
                    below.1, row.slug
                ),
            ));
        }
    }
    Ok(())
}

/// Every open thread below `thread_id`, as `(thread_id, name)`: its
/// children, their children, and so on.
fn open_descendants(store: &Store, thread_id: &str) -> Result<Vec<(String, String)>, Failure> {
    let mut statement = store
        .reader()
        .prepare(
            "WITH RECURSIVE below(id) AS (
               SELECT thread_id FROM threads WHERE parent_id = ?1
               UNION SELECT t.thread_id FROM threads t JOIN below b ON t.parent_id = b.id
             )
             SELECT t.thread_id, t.slug FROM threads t JOIN below b ON t.thread_id = b.id
             WHERE t.lifecycle NOT IN ('closed','failed')
             ORDER BY t.created_at, t.thread_id",
        )
        .map_err(db("list the threads below"))?;
    statement
        .query_map([thread_id], |found| Ok((found.get(0)?, found.get(1)?)))
        .map_err(db("list the threads below"))?
        .collect::<Result<_, _>>()
        .map_err(db("list the threads below"))
}

fn check_flags(
    store: &Store,
    row: &view::Row,
    request: &Request,
    settings: &Settings,
) -> Result<(), Failure> {
    if request.cancel {
        return Err(Failure::new(
            4,
            "not_proposed",
            format!(
                "{} is not proposed, so there is nothing to cancel",
                row.slug
            ),
        ));
    }
    if request.fold && request.keep {
        return Err(Failure::new(
            2,
            "bad_flags",
            "--fold and --keep cannot be used together",
        ));
    }
    if request.fold && row.parent_id.is_none() {
        return Err(Failure::new(
            4,
            "no_parent",
            format!(
                "{} sits on trunk, so there is no parent thread to fold into",
                row.slug
            ),
        ));
    }
    if request.fold {
        return Err(not_built(
            "folding into a parent is not built yet (Stage 3)",
        ));
    }
    if request.pr {
        if row.parent_id.is_some() {
            return Err(Failure::new(
                4,
                "pr_needs_trunk",
                format!(
                    "{} has a parent thread; only work on trunk gets a pull request",
                    row.slug
                ),
            ));
        }
        if !settings.github.prs {
            return Err(Failure::new(
                4,
                "prs_off",
                "pull requests are off; set [github] prs = true to use --pr",
            ));
        }
        return Err(not_built("pull requests are not built yet (Stage 3)"));
    }
    let children = live_children(store, &row.thread_id)?;
    if !children.is_empty() && !request.with_children {
        return Err(Failure::new(
            4,
            "child_running",
            format!(
                "{} has a child with a running harness: {}",
                row.slug,
                children.join(", ")
            ),
        )
        .with_next(format!("kk close {} --with-children", row.slug)));
    }
    if request.with_children && !children_of(store, &row.thread_id)?.is_empty() {
        return Err(not_built(
            "closing children with --with-children is not built yet (Stage 2)",
        ));
    }
    Ok(())
}

fn check_state(store: &Store, row: &view::Row, _request: &Request) -> Result<(), Failure> {
    match row.lifecycle.as_str() {
        "active" | "arrived" => {}
        "closed" => {
            return Err(Failure::new(
                4,
                "already_closed",
                format!("{} is already closed", row.slug),
            ));
        }
        "failed" => {
            return Err(Failure::new(
                4,
                "creation_failed",
                format!(
                    "{} failed while it was created; kk repair offers what to do",
                    row.slug
                ),
            )
            .with_next(format!("kk repair {}", row.slug)));
        }
        "proposed" => {
            return Err(not_built("closing a proposed thread is not built yet"));
        }
        other => {
            return Err(Failure::new(
                4,
                "operation_running",
                format!("{} is {other}; wait for it to end", row.slug),
            ));
        }
    }
    let running: Option<(String, String)> = store
        .reader()
        .query_row(
            "SELECT kind, state FROM operations
             WHERE thread_id = ?1 AND state IN ('running','undoing','stuck') LIMIT 1",
            [&row.thread_id],
            |found| Ok((found.get(0)?, found.get(1)?)),
        )
        .optional()
        .map_err(db("look for a running operation"))?;
    if let Some((kind, state)) = running {
        return Err(Failure::new(
            4,
            "operation_running",
            format!(
                "another operation on {} has not ended: {kind} is {state}",
                row.slug
            ),
        )
        .with_next(format!("kk repair {}", row.slug)));
    }
    if let Some(why) = &row.diverged {
        return Err(
            Failure::new(4, "diverged", format!("{} is diverged: {why}", row.slug))
                .with_next(format!("kk repair {}", row.slug)),
        );
    }
    let update: Option<String> = store
        .reader()
        .query_row(
            "SELECT state FROM base_updates
             WHERE thread_id = ?1 AND state IN ('updating','recovery') LIMIT 1",
            [&row.thread_id],
            |found| found.get(0),
        )
        .optional()
        .map_err(db("read the thread's updates"))?;
    if let Some(state) = update {
        return Err(Failure::new(
            4,
            "updating",
            format!("{} is in {state}; wait, or see kk repair", row.slug),
        ));
    }
    let agent = view::agent(store.reader(), &row.thread_id)?;
    if agent.display == "working" {
        return Err(Failure::new(
            4,
            "agent_working",
            format!(
                "the agent of {} is working, and kiki will not cut off a turn. \
                 For a hung agent, end it in its terminal first",
                row.slug
            ),
        )
        .with_next(format!("kk switch {}", row.slug)));
    }
    Ok(())
}

/// Refuses while the remembered finished tip is still in jj but not below
/// `@`, as after `jj edit` of an older revision: "a tip that seems to go
/// backward" (`docs/reference/book/03-threads.md#finished-revisions`).
/// Closing then would leave that work out of the plan. A tip that was
/// really abandoned is gone from jj, and does not stop the close.
///
/// In this build only a close remembers a tip, so this guards a reopened
/// thread. `kk done` remembers it too from Stage 2 on.
fn tip_not_below(cx: &Context<'_>, repo: &Repo, op: &str, row: &view::Row) -> Result<(), Failure> {
    let Some(tip) = &row.tip_commit else {
        return Ok(());
    };
    let revset = format!("present({tip}) & all() & ~::{}@", row.workspace_name);
    let output = cx
        .outside
        .jj
        .read_at(
            &repo.root_path,
            op,
            &["log", "--no-graph", "-r", &revset, "-T", "commit_id"],
        )
        .map_err(|error| error.into_failure("jj"))?;
    if output.stdout_text().trim().is_empty() {
        return Ok(());
    }
    Err(Failure::new(
        4,
        "tip_above",
        format!(
            "the finished tip {} of {} is above @, as after jj edit of an older \
             revision; closing now would leave it out",
            short(tip),
            row.slug
        ),
    )
    .with_next(format!("jj new {}", short(tip))))
}

/// The names of child threads that have a live harness.
fn live_children(store: &Store, thread_id: &str) -> Result<Vec<String>, Failure> {
    let conn = store.reader();
    let mut statement = conn
        .prepare(
            "SELECT DISTINCT t.slug FROM threads t JOIN sessions s ON s.thread_id = t.thread_id
             WHERE t.parent_id = ?1 AND s.state IN ('claimed','running')",
        )
        .map_err(db("list running children"))?;
    statement
        .query_map([thread_id], |row| row.get(0))
        .map_err(db("list running children"))?
        .collect::<Result<_, _>>()
        .map_err(db("list running children"))
}

fn children_of(store: &Store, thread_id: &str) -> Result<Vec<String>, Failure> {
    let conn = store.reader();
    let mut statement = conn
        .prepare(
            "SELECT slug FROM threads WHERE parent_id = ?1
             AND lifecycle NOT IN ('closed','failed')",
        )
        .map_err(db("list children"))?;
    statement
        .query_map([thread_id], |row| row.get(0))
        .map_err(db("list children"))?
        .collect::<Result<_, _>>()
        .map_err(db("list children"))
}

/// The plan, error, and `end_terminals` result of an operation that ended.
fn finished_op(
    store: &Store,
    operation_id: &str,
) -> Result<(Value, Option<String>, Value), Failure> {
    let (plan, error): (String, Option<String>) = store
        .reader()
        .query_row(
            "SELECT plan, error FROM operations WHERE operation_id = ?1",
            [operation_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(db("read the operation"))?;
    let ended: Option<String> = store
        .reader()
        .query_row(
            "SELECT result FROM operation_steps
             WHERE operation_id = ?1 AND kind = 'end_terminals'",
            [operation_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("read the operation"))?
        .flatten();
    Ok((
        serde_json::from_str(&plan).unwrap_or(Value::Null),
        error,
        ended
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or(Value::Null),
    ))
}

pub(crate) fn lock_thread(held: &mut Held, thread_id: &str, depth: usize) -> Result<(), Failure> {
    match held.thread(thread_id, depth, COMMAND_WAIT) {
        Ok(()) => Ok(()),
        Err(Taken::Busy) => Err(busy()),
        Err(Taken::Failed(failure)) => Err(failure),
    }
}

fn busy() -> Failure {
    Failure::new(
        6,
        "lock_busy",
        "another kk kept the thread or repo busy for 30 seconds; try again",
    )
}

pub(crate) fn repo_of(store: &Store, repo_id: &str) -> Result<Repo, Failure> {
    catchup::repos(store)?
        .into_iter()
        .find(|repo| repo.repo_id == repo_id)
        .ok_or_else(|| Failure::new(2, "no_repo", "the thread's repo is not registered"))
}

fn not_built(message: &str) -> Failure {
    Failure::new(4, "not_built", message.to_string())
}

pub(crate) fn short(commit: &str) -> &str {
    &commit[..commit.len().min(8)]
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
