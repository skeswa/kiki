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
//! | finished work, `--keep`               | keep revisions and bookmark, cleanup      |
//! | finished work, parent, by an agent    | fold: propose it to the parent            |
//! | finished work, parent, by the owner   | ask whether to fold, or exit 3            |
//! | finished work, no parent, no flag     | show the plan and ask; then trunk gates, if set, then as `--keep` |
//! | finished work, no parent, `--pr`, or `approval = "pr"` | trunk gates, then a pull request, if `[github] prs = true` |
//!
//! A fold, a pull request, or a trunk gate makes the thread `proposed`,
//! and the gates go on in the background ([`crate::arrive`]). Close does
//! what it can at once and does not wait: with no gates and an idle
//! parent, the fold happens before it returns, and with no gates the pull
//! request opens before it returns
//! ([`crate::arrive::pull_request`]).
//!
//! Kept work with children waits for them to move off it first: the
//! thread is `closing` until each child sits on its base
//! ([`crate::cleanup::children`]). A trial move comes first, and a child
//! whose move would conflict stops the close before anything moves.
//!
//! Close never asks while it holds a lock. After the owner answers, it
//! takes the locks again, saves and reads again, and works out the plan
//! once more. If the plan changed, it does nothing and exits with code 4
//! (`docs/reference/book/04-authority.md#confirming-destructive-commands`).

use std::path::{Path, PathBuf};

use rusqlite::{OptionalExtension, params};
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
    /// The owner already said yes to the plan or the fold. Only close
    /// itself sets it, when it works out the plan again after asking.
    pub confirmed: bool,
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
    /// For `proposed`: the arrival, as [`proposal`] describes it.
    pub proposal: Option<Value>,
    /// For `folded`: what the fold did.
    pub folded: Option<Value>,
    /// For `closing`: the children that move off it first, by name, and
    /// the commit they move onto.
    pub moving: Vec<String>,
    pub moving_onto: Option<String>,
}

/// The flag named by the question for the owner's own child, which may
/// fold or be kept. The TUI's card offers both keys for it.
pub const FOLD_OR_KEEP: &str = "--fold or --keep";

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
    if request.cancel {
        return cancel(cx, store, &row, &actor);
    }
    if request.with_children && !request.confirmed {
        return with_children(cx, store, cwd, &row, request, ask);
    }
    check_flags(store, &row, request, &settings)?;
    if row.lifecycle == "proposed" {
        if request.pr
            && let Some(open) = crate::arrive::open_of(store.reader(), &row.thread_id)?
            && !crate::arrive::pull_request::wanted(store.reader(), &open.arrival_id)?
        {
            return Err(Failure::new(
                4,
                "proposed",
                format!(
                    "{} is already proposed without a pull request; drop the wish to arrive \
                     first, then close it with --pr",
                    row.slug
                ),
            )
            .with_next(format!("kk close {} --cancel", row.slug)));
        }
        // `--keep` means: do not fold, and run no gates. The gates already
        // run, so kiki does not guess which the owner wants to stop.
        if request.keep {
            return Err(Failure::new(
                4,
                "proposed",
                format!(
                    "{} is proposed and its gates run; drop the wish to arrive first, then keep it",
                    row.slug
                ),
            )
            .with_next(format!("kk close {} --cancel", row.slug))
            .with_next(format!("kk close {} --keep", row.slug)));
        }
        return still_proposed(cx, store, &row);
    }
    if row.lifecycle == "closing" && cleanup::children::waits(store.reader(), &row.thread_id)? {
        return closing_with_children(cx, store, &row);
    }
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

    if let Some(first) = decided.question.clone() {
        // Never hold a lock while a person reads.
        drop(held);
        let mut question = first;
        while !ask(&question.plan, &question.ask, Some(question.flag))? {
            match question.otherwise.take() {
                Some(next) => question = *next,
                None => return Err(Failure::failed("declined", "nothing was done")),
            }
        }
        held = Held::new(&cx.locks);
        lock_thread(&mut held, &thread_id, depth)?;
        let again = decide(cx, store, &mut held, &repo, &row, &question.then, &settings)?;
        if question.compare {
            let ending = ending_text(cx, store, &row)?;
            let moving = moving_line(&again.children, again.base.as_deref());
            let shown_again = plan_text(
                &row,
                &again.plan,
                &settings,
                cx.now(),
                ending.as_deref(),
                &moving,
            );
            if shown_again != question.plan {
                return Err(Failure::new(
                    4,
                    "plan_changed",
                    format!(
                        "the plan changed while you read it, so nothing was done. The new plan:\n{shown_again}"
                    ),
                ));
            }
        }
        decided = again;
    }

    match decided.plan.how.as_str() {
        "fold" => {
            drop(held);
            return fold(cx, store, &row, &decided.plan, &actor);
        }
        "trunk" | "pr" => {
            if decided.plan.how == "trunk" && !decided.children.is_empty() {
                let base = decided.base.as_deref().unwrap_or_default();
                try_moves(cx, store, &mut held, &repo, &row, base)?;
            }
            drop(held);
            let pr = decided.plan.how == "pr";
            return propose_to_trunk(cx, store, &row, &decided.plan, &settings, &actor, pr);
        }
        _ => {}
    }

    if decided.plan.how == "kept" && !decided.children.is_empty() {
        return keep_with_children(cx, store, &mut held, &repo, &row, &decided, &actor);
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
        proposal: None,
        folded: None,
        moving: Vec::new(),
        moving_onto: None,
    })
}

/// A close with nothing more to clean up: what it says about `row`.
fn closed_as(row: &view::Row, how: &str) -> Closed {
    Closed {
        thread_id: row.thread_id.clone(),
        name: row.slug.clone(),
        how: how.to_string(),
        kept: Vec::new(),
        unfinished: Vec::new(),
        bookmark: row.bookmark.clone(),
        trash_path: None,
        delete_after: None,
        warnings: Vec::new(),
        proposal: None,
        folded: None,
        moving: Vec::new(),
        moving_onto: None,
    }
}

/// `kk close --cancel`: drops the wish to arrive.
fn cancel(
    cx: &Context<'_>,
    store: &mut Store,
    row: &view::Row,
    actor: &str,
) -> Result<Closed, Failure> {
    let thread = crate::arrive::thread(store.reader(), &row.thread_id)?
        .ok_or_else(|| Failure::new(2, "no_thread", format!("there is no thread {}", row.slug)))?;
    let open = crate::arrive::open_of(store.reader(), &row.thread_id)?;
    if open
        .as_ref()
        .is_some_and(|arrival| arrival.state == "moving")
    {
        return Err(Failure::new(
            4,
            "folding",
            format!(
                "{} is folding right now, so it cannot be cancelled",
                row.slug
            ),
        ));
    }
    let who = if crate::caller::is_agent() {
        "an agent"
    } else {
        "the owner"
    };
    if !crate::arrive::cancel(
        store,
        &thread,
        actor,
        &format!("{who} cancelled the close"),
        cx.now(),
    )? {
        return Err(Failure::new(
            4,
            "not_proposed",
            format!(
                "{} is not proposed, so there is nothing to cancel",
                row.slug
            ),
        ));
    }
    Ok(closed_as(row, "cancelled"))
}

/// `kk close` on a thread that is already `proposed`: a new close starts
/// the count of failed attempts again, and the gates go on.
fn still_proposed(cx: &Context<'_>, store: &mut Store, row: &view::Row) -> Result<Closed, Failure> {
    // You may have closed its pull request on GitHub; ask now, since you
    // asked about the thread.
    crate::arrive::pull_request::ask_now(cx, store, &row.thread_id)?;
    store.write(|tx| {
        tx.execute(
            &format!(
                "UPDATE arrivals SET check_tries = 0 WHERE thread_id = ?1
                 AND state IN ({})",
                crate::arrive::OPEN
            ),
            [&row.thread_id],
        )
        .map_err(db("reset the failed attempts"))?;
        Ok(())
    })?;
    after_proposing(cx, store, row, &Plan::default())
}

/// Proposes a helper's finished tip to its parent, then moves it as far
/// as it goes now. The child must sit on its parent's newest finished
/// tip, with no conflicts: a waiting base update runs first
/// (`07-publishing.md#proposed-work`).
fn fold(
    cx: &Context<'_>,
    store: &mut Store,
    row: &view::Row,
    plan: &Plan,
    actor: &str,
) -> Result<Closed, Failure> {
    let parent_id = row
        .parent_id
        .clone()
        .ok_or_else(|| Failure::new(4, "no_parent", "there is no parent to fold into"))?;
    // Only the owner or the parent's own agent starts a fold
    // (`03-threads.md#closing-a-thread`).
    if let Some(agent) = crate::caller::current().agent_thread()
        && agent != parent_id
    {
        return Err(Failure::new(
            3,
            "not_parent_agent",
            format!(
                "only the owner or the agent of its parent may fold {}; you may close it with --keep",
                row.slug
            ),
        ));
    }
    let waiting: bool = store
        .reader()
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM base_updates WHERE thread_id = ?1
               AND state = 'waiting')",
            [&row.thread_id],
            |found| found.get(0),
        )
        .map_err(db("read the thread's updates"))?;
    if waiting {
        // The helper's update waits for its own safe moment, quiet period
        // included; only `kk sync` skips that (`05-cascade.md#safe-moments`).
        if let crate::update::due::Due::Ran(update) =
            crate::update::due::run(cx, store, &row.thread_id, None)?
            && update["conflicts"]
                .as_array()
                .is_some_and(|conflicts| !conflicts.is_empty())
        {
            return Err(conflicted(row));
        }
    }
    // The update moved its revisions: read them again.
    if waiting {
        catchup::look_again(cx, store, &row.repo_id)?;
    }
    let thread = crate::arrive::thread(store.reader(), &row.thread_id)?
        .ok_or_else(|| Failure::new(2, "no_thread", format!("there is no thread {}", row.slug)))?;
    if thread.conflicted {
        return Err(conflicted(row));
    }
    let tip = thread
        .tip_commit
        .clone()
        .or_else(|| plan.tip.clone())
        .ok_or_else(|| Failure::new(4, "nothing_finished", "there is no finished work"))?;
    let base = crate::arrive::target_base(store.reader(), &thread, Some(&parent_id))?
        .ok_or_else(|| Failure::new(4, "no_parent", "the parent thread is gone"))?;
    let gate = crate::arrive::gate(&thread.root, true);
    let approval = match gate.approval {
        // `pr` works only for trunk in v1 (`11-configuration.md#gates`).
        Approval::Pr => Approval::None,
        other => other,
    };
    let now = cx.now();
    store.write(|tx| {
        let arrival_id = crate::arrive::propose(
            tx,
            &thread,
            Some(&parent_id),
            &tip,
            &base,
            approval,
            actor,
            true,
            now,
        )?;
        keep_unfinished(tx, &arrival_id, plan)
    })?;
    after_proposing(cx, store, row, plan)
}

/// With `--unfinished`, records the unfinished revisions the close keeps
/// and the `@` it saw, for the arrival's cleanup: that work stays in jj
/// and does not arrive (`03-threads.md#closing-a-thread`). The cleanup
/// records their ids, and close prints them.
fn keep_unfinished(
    tx: &rusqlite::Transaction<'_>,
    arrival_id: &str,
    plan: &Plan,
) -> Result<(), Failure> {
    if plan.unfinished.is_empty() {
        return Ok(());
    }
    crate::store::set_meta(
        tx,
        &crate::arrive::fold::unfinished_key(arrival_id),
        &json!({ "covered_head": plan.covered_head, "unfinished": plan.unfinished }).to_string(),
    )
}

fn conflicted(row: &view::Row) -> Failure {
    Failure::new(
        4,
        "conflicted",
        format!(
            "{} has conflicts, and its work cannot fold until they are fixed",
            row.slug
        ),
    )
    .with_next(format!("kk status {}", row.slug))
}

/// Proposes a root thread's finished tip to the `[arrive.trunk]` gates.
/// Once they pass, its revisions and bookmark are kept for you to land,
/// or, with `pr`, pushed for a pull request.
fn propose_to_trunk(
    cx: &Context<'_>,
    store: &mut Store,
    row: &view::Row,
    plan: &Plan,
    settings: &Settings,
    actor: &str,
    pr: bool,
) -> Result<Closed, Failure> {
    let thread = crate::arrive::thread(store.reader(), &row.thread_id)?
        .ok_or_else(|| Failure::new(2, "no_thread", format!("there is no thread {}", row.slug)))?;
    let tip = thread
        .tip_commit
        .clone()
        .or_else(|| plan.tip.clone())
        .ok_or_else(|| Failure::new(4, "nothing_finished", "there is no finished work"))?;
    if pr {
        // Refuse now what the push would refuse later, so you hear it
        // from this command (`07-publishing.md#pull-requests`).
        let op = crate::arrive::pull_request::newest_op(store, &row.repo_id)?;
        crate::arrive::pull_request::plan(
            cx,
            store.reader(),
            &thread,
            &op,
            &tip,
            &thread.synced_base,
        )?;
    }
    let approval = match settings.arrive_trunk.approval {
        // With `human`, you approve before anything is pushed.
        Approval::Human => Approval::Human,
        // Otherwise the pull request is the approval.
        _ if pr => Approval::Pr,
        // Without `[github] prs`, `pr` asks for nothing.
        Approval::Pr => Approval::None,
        other => other,
    };
    let now = cx.now();
    store.write(|tx| {
        let arrival_id = crate::arrive::propose(
            tx,
            &thread,
            None,
            &tip,
            &thread.synced_base,
            approval,
            actor,
            true,
            now,
        )?;
        if pr {
            crate::arrive::pull_request::mark_wanted(tx, &arrival_id)?;
        }
        keep_unfinished(tx, &arrival_id, plan)
    })?;
    let closed = after_proposing(cx, store, row, plan)?;
    // A push refused at once ends the close with its reason.
    if pr
        && let Some(arrival) = &closed.proposal
        && arrival["state"] == "returned"
    {
        return Err(Failure::new(
            4,
            "pr_refused",
            format!(
                "{} is active again: {}",
                row.slug,
                arrival["reason"].as_str().unwrap_or("the push was refused")
            ),
        )
        .with_next(format!("kk status {}", row.slug)));
    }
    Ok(closed)
}

/// After a close proposed the thread: moves its arrival as far as it goes
/// now, then says where it stands.
fn after_proposing(
    cx: &Context<'_>,
    store: &mut Store,
    row: &view::Row,
    plan: &Plan,
) -> Result<Closed, Failure> {
    let folded = crate::arrive::drive_threads(cx, store, std::slice::from_ref(&row.thread_id))?;
    let now_row = view::row(store.reader(), &row.thread_id)?
        .ok_or_else(|| Failure::new(2, "no_thread", format!("there is no thread {}", row.slug)))?;
    let mut closed = closed_as(&now_row, "proposed");
    closed.unfinished = plan.unfinished.clone();
    closed.proposal = Some(proposal(cx, store, &row.thread_id)?);
    if let Some(folded) = folded {
        closed.how = "folded".to_string();
        closed.trash_path = folded["trash_path"].as_str().map(PathBuf::from);
        closed.delete_after = match &closed.trash_path {
            Some(path) => store
                .reader()
                .query_row(
                    "SELECT delete_after FROM trash WHERE trash_path = ?1",
                    [path.to_string_lossy()],
                    |found| found.get(0),
                )
                .optional()
                .map_err(db("read the trash entry"))?
                .flatten(),
            None => None,
        };
        closed.folded = Some(folded);
    } else if now_row.lifecycle == "closed" {
        // A trunk thread with nothing left to wait for was kept at once.
        closed.how = "kept".to_string();
    }
    Ok(closed)
}

/// Where a thread's newest arrival stands, for `kk close` and
/// `kk status`: its tip, base, target, revisions, and gates.
pub fn proposal(cx: &Context<'_>, store: &Store, thread_id: &str) -> Result<Value, Failure> {
    let found: Option<Value> = store
        .reader()
        .query_row(
            "SELECT a.arrival_id, p.slug, a.tip, a.base, a.state, a.approval, a.check_tries,
                    a.reason, a.pushed_tip, a.pr_url
             FROM arrivals a LEFT JOIN threads p ON p.thread_id = a.target_id
             WHERE a.thread_id = ?1 ORDER BY a.created_at DESC, a.rowid DESC LIMIT 1",
            [thread_id],
            |row| {
                Ok(json!({
                    "arrival_id": row.get::<_, String>(0)?,
                    "target": row.get::<_, Option<String>>(1)?,
                    "tip": row.get::<_, String>(2)?,
                    "base": row.get::<_, String>(3)?,
                    "state": row.get::<_, String>(4)?,
                    "approval": row.get::<_, String>(5)?,
                    "failed_attempts": row.get::<_, i64>(6)?,
                    "reason": row.get::<_, Option<String>>(7)?,
                    "pushed_tip": row.get::<_, Option<String>>(8)?,
                    "pr_url": row.get::<_, Option<String>>(9)?,
                }))
            },
        )
        .optional()
        .map_err(db("read the arrival"))?;
    let Some(mut answer) = found else {
        return Ok(Value::Null);
    };
    let text = |key: &str| answer[key].as_str().unwrap_or_default().to_string();
    let (arrival_id, tip, base, state) =
        (text("arrival_id"), text("tip"), text("base"), text("state"));
    let root: String = store
        .reader()
        .query_row(
            "SELECT r.root_path FROM threads t JOIN repos r USING (repo_id)
             WHERE t.thread_id = ?1",
            [thread_id],
            |row| row.get(0),
        )
        .map_err(db("read the repo"))?;
    let revisions = crate::update::commits(cx, Path::new(&root), &format!("{base}..{tip}"))
        .map(|list| list.len())
        .unwrap_or(0);
    let mut statement = store
        .reader()
        .prepare(
            "SELECT command, state FROM arrival_checks c WHERE arrival_id = ?1 AND tip = ?2
               AND try = (SELECT MAX(try) FROM arrival_checks d WHERE d.arrival_id = c.arrival_id
                          AND d.tip = c.tip AND d.position = c.position)
             ORDER BY position",
        )
        .map_err(db("read the checks"))?;
    let checks: Vec<Value> = statement
        .query_map(params![arrival_id, tip], |row| {
            Ok(json!({ "command": row.get::<_, String>(0)?, "state": row.get::<_, String>(1)? }))
        })
        .map_err(db("read the checks"))?
        .collect::<Result<_, _>>()
        .map_err(db("read the checks"))?;
    let waits = crate::store::meta(store.reader(), &format!("fold_waits.{thread_id}"))?;
    answer["revisions"] = json!(revisions);
    answer["checks"] = json!(checks);
    answer["waits"] = if state == "ready" {
        json!(waits)
    } else {
        Value::Null
    };
    Ok(answer)
}

/// `kk close --with-children`: shows the plan, asks the owner, then closes
/// the deepest threads first, each by the same table. It stops at the
/// first one that refuses or is still `proposed`. Those already closed
/// stay closed, and running it again goes on from there.
fn with_children(
    cx: &Context<'_>,
    store: &mut Store,
    cwd: &Path,
    row: &view::Row,
    request: &Request,
    ask: Ask<'_>,
) -> Result<Closed, Failure> {
    let plan = children_plan(store, row)?;
    if !ask(&plan, "Close them all?", None)? {
        return Err(Failure::failed("declined", "nothing was done"));
    }
    if children_plan(store, row)? != plan {
        return Err(Failure::new(
            4,
            "plan_changed",
            format!(
                "the plan changed while you read it, so nothing was done. The new plan:\n{}",
                children_plan(store, row)?
            ),
        ));
    }
    let mut order = open_descendants(store, &row.thread_id)?
        .into_iter()
        .map(|(id, name)| Ok((operations::depth(store, &id)?, id, name)))
        .collect::<Result<Vec<_>, Failure>>()?;
    // Deepest first; among equals, the oldest first.
    order.sort_by_key(|a| std::cmp::Reverse(a.0));
    let mut done = Vec::new();
    for (_, id, name) in order.into_iter().chain(std::iter::once((
        0,
        row.thread_id.clone(),
        row.slug.clone(),
    ))) {
        let one = Request {
            thread: Some(id.clone()),
            with_children: false,
            confirmed: false,
            // Only the thread you named is on trunk; the ones below it
            // have parents, and fold or are kept.
            pr: request.pr && id == row.thread_id,
            ..request.clone()
        };
        let closed = close(cx, store, cwd, &one, ask).map_err(|failure| {
            let mut message = format!("{name} was not closed: {}", failure.message);
            if !done.is_empty() {
                message.push_str(&format!(
                    ". Already closed: {}. Run the same command again to go on",
                    done.join(", ")
                ));
            }
            Failure { message, ..failure }
        })?;
        if closed.how == "proposed" {
            return Err(Failure::new(
                4,
                "child_proposed",
                format!(
                    "{name} is proposed and waits for its gates, so kiki stopped there. \
                     Run the same command again once it has arrived"
                ),
            ));
        }
        if id == row.thread_id {
            return Ok(closed);
        }
        done.push(name);
    }
    unreachable!("the thread itself is the last one closed")
}

/// The plan `--with-children` shows: every open thread below, deepest
/// first, then the thread itself.
fn children_plan(store: &Store, row: &view::Row) -> Result<String, Failure> {
    let mut below = open_descendants(store, &row.thread_id)?
        .into_iter()
        .map(|(id, name)| Ok((operations::depth(store, &id)?, name)))
        .collect::<Result<Vec<_>, Failure>>()?;
    below.sort_by_key(|a| std::cmp::Reverse(a.0));
    let mut lines = vec![format!(
        "close {} and {} thread(s) below it, deepest first:",
        row.slug,
        below.len()
    )];
    for (_, name) in below {
        lines.push(format!("  close   {name}"));
    }
    lines.push(format!("  close   {}", row.slug));
    lines.push("Each is closed by the usual rules; work that folds may wait for its gates.".into());
    Ok(lines.join("\n"))
}

/// The decision, and the question to ask first if there is one.
struct Decided {
    plan: Plan,
    question: Option<Question>,
    /// The commit the thread sits on: where kept work's children move.
    base: Option<String>,
    /// Open children that must move off kept work first, by name.
    children: Vec<String>,
}

/// A question close asks before it acts.
#[derive(Clone)]
struct Question {
    /// The plan shown above the question.
    plan: String,
    /// The question itself.
    ask: String,
    /// The flag that answers it when there is no terminal.
    flag: &'static str,
    /// The request to decide again with after a yes.
    then: Request,
    /// Whether the plan must be the same when decided again: a close
    /// that keeps work checks the plan again before it acts
    /// (`docs/reference/book/04-authority.md#confirming-destructive-commands`).
    compare: bool,
    /// The question to ask after a no, if there is one.
    otherwise: Option<Box<Question>>,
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
    let parent: Option<String> = match &row.parent_id {
        Some(id) => store
            .reader()
            .query_row(
                "SELECT slug FROM threads WHERE thread_id = ?1",
                [id],
                |found| found.get(0),
            )
            .optional()
            .map_err(db("read the parent"))?,
        None => None,
    };
    let shown = Shown {
        settings,
        now: cx.now(),
        ending: ending.as_deref(),
        parent: parent.as_deref(),
    };
    pick(store, row, &chain, request, &shown)
}

/// What the plan shown to the owner needs besides the chain.
struct Shown<'a> {
    settings: &'a Settings,
    now: i64,
    ending: Option<&'a str>,
    parent: Option<&'a str>,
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
    store: &Store,
    row: &view::Row,
    chain: &Chain,
    request: &Request,
    shown: &Shown<'_>,
) -> Result<Decided, Failure> {
    let Shown {
        settings,
        now,
        ending,
        parent,
    } = *shown;
    if let Some(why) = &chain.diverged {
        return Err(
            Failure::new(4, "diverged", format!("{} is diverged: {why}", row.slug))
                .with_next(format!("kk repair {}", row.slug)),
        );
    }
    let covered_head = chain.revisions.first().map(|rev| rev.commit.clone());
    let base = chain.sits_on.clone();
    let children = moving_children(store, &row.thread_id)?;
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
            base: base.clone(),
            children: children.clone(),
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
            base: base.clone(),
            children: children.clone(),
            plan,
            question: None,
        });
    }

    // Finished work. `--keep` keeps it as it is.
    plan.how = "kept".to_string();
    // `approval = "pr"` has no effect unless `[github] prs = true`
    // (`11-configuration.md#gates`).
    let wants_pr = row.parent_id.is_none()
        && !request.keep
        && (request.pr || (settings.arrive_trunk.approval == Approval::Pr && settings.github.prs));
    if request.keep {
        return Ok(Decided {
            base: base.clone(),
            children: children.clone(),
            plan,
            question: None,
        });
    }
    if row.parent_id.is_some() {
        // A helper an agent made folds by default; the owner's own child
        // folds only when the owner says so (`03-threads.md#closing-a-thread`).
        if request.fold || request.confirmed || row.created_by.is_some() {
            plan.how = "fold".to_string();
            return Ok(Decided {
                base: base.clone(),
                children: children.clone(),
                plan,
                question: None,
            });
        }
        let parent = parent.unwrap_or("its parent");
        let fold_plan = fold_text(row, &plan, parent, &settings.arrive_parent);
        let keep_plan = plan_text(
            row,
            &plan,
            settings,
            now,
            ending,
            &moving_line(&children, base.as_deref()),
        );
        let question = Question {
            plan: fold_plan,
            ask: format!("Fold it into {parent}?"),
            flag: FOLD_OR_KEEP,
            then: Request {
                fold: true,
                confirmed: true,
                ..request.clone()
            },
            compare: false,
            otherwise: Some(Box::new(Question {
                plan: keep_plan,
                ask: "Keep its revisions instead, and close it?".to_string(),
                flag: "--keep",
                then: Request {
                    keep: true,
                    confirmed: true,
                    ..request.clone()
                },
                compare: true,
                otherwise: None,
            })),
        };
        return Ok(Decided {
            base: base.clone(),
            children: children.clone(),
            plan,
            question: Some(question),
        });
    }
    if wants_pr {
        plan.how = "pr".to_string();
        return Ok(Decided {
            base: base.clone(),
            children: children.clone(),
            plan,
            question: None,
        });
    }
    let gate = &settings.arrive_trunk;
    let gated = !gate.checks.is_empty() || gate.approval == Approval::Human;
    if request.confirmed {
        if gated {
            plan.how = "trunk".to_string();
        }
        return Ok(Decided {
            base: base.clone(),
            children: children.clone(),
            plan,
            question: None,
        });
    }
    let question = Question {
        plan: plan_text(
            row,
            &plan,
            settings,
            now,
            ending,
            &moving_line(&children, base.as_deref()),
        ),
        ask: "Close it?".to_string(),
        flag: "--keep",
        then: Request {
            confirmed: true,
            ..request.clone()
        },
        compare: true,
        otherwise: None,
    };
    Ok(Decided {
        base: base.clone(),
        children: children.clone(),
        plan,
        question: Some(question),
    })
}

/// The plan that the owner reads before folding a child they made.
fn fold_text(row: &view::Row, plan: &Plan, parent: &str, gate: &config::Gate) -> String {
    let shorts: Vec<&str> = plan.kept.iter().map(|commit| short(commit)).collect();
    let mut lines = vec![format!(
        "{} has {} finished revision(s): {}.",
        row.slug,
        plan.kept.len(),
        shorts.join(", ")
    )];
    lines.push(format!(
        "  fold    into {parent}, whose finished tip becomes {}",
        plan.tip.as_deref().map(short).unwrap_or("its tip")
    ));
    for check in &gate.checks {
        lines.push(format!("  check   {check}"));
    }
    if gate.approval == Approval::Human {
        lines.push("  approve by you, with kk approve".to_string());
    }
    lines.push(format!(
        "  then    close {}, and move its folder to the trash",
        row.slug
    ));
    lines.join("\n")
}

/// The plan that the owner reads before a close that keeps work.
fn plan_text(
    row: &view::Row,
    plan: &Plan,
    settings: &Settings,
    now: i64,
    ending: Option<&str>,
    moving: &str,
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
    if row.parent_id.is_none() {
        let gate = &settings.arrive_trunk;
        for check in &gate.checks {
            lines.push(format!("  check   {check}"));
        }
        if gate.approval == Approval::Human {
            lines.push("  approve by you, with kk approve".to_string());
        }
    }
    if !moving.is_empty() {
        lines.push(moving.to_string());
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

/// The plan's line for children that move off kept work first, or an
/// empty string when there are none.
fn moving_line(children: &[String], base: Option<&str>) -> String {
    if children.is_empty() {
        return String::new();
    }
    format!(
        "  move    {} onto {} first, each at its safe moment",
        children.join(", "),
        base.map(short).unwrap_or("its base")
    )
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
    // `--pr` is owner only, whichever thread it names, so it is checked
    // first: the agent hears that rule, not a rule about its reach.
    crate::caller::require_owner_flag(request.pr, "--pr")?;
    crate::caller::require_descendant(store, &row.thread_id, "kk close")?;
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
    if request.pr && (request.keep || request.fold) {
        return Err(Failure::new(
            2,
            "bad_flags",
            "--pr cannot be used with --keep or --fold",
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

/// Keeps finished work that has children: tries each child's move first,
/// then makes the thread `closing` until they have all moved
/// ([`crate::cleanup::children`]). The caller holds the thread's lock.
fn keep_with_children(
    cx: &Context<'_>,
    store: &mut Store,
    held: &mut Held,
    repo: &Repo,
    row: &view::Row,
    decided: &Decided,
    actor: &str,
) -> Result<Closed, Failure> {
    let base = decided.base.clone().ok_or_else(|| {
        Failure::new(
            4,
            "no_base",
            format!("kiki cannot tell what {} sits on", row.slug),
        )
    })?;
    try_moves(cx, store, held, repo, row, &base)?;
    let now = cx.now();
    let began = store.write(|tx| {
        cleanup::children::begin(
            tx,
            &row.thread_id,
            &row.lifecycle,
            &decided.plan,
            &base,
            actor,
            &decided.children,
            now,
        )
    })?;
    if !began {
        return Err(Failure::new(
            4,
            "thread_changed",
            format!("{} changed while kiki looked at it; try again", row.slug),
        ));
    }
    Ok(Closed {
        how: "closing".to_string(),
        kept: decided.plan.kept.clone(),
        unfinished: decided.plan.unfinished.clone(),
        moving: decided.children.clone(),
        moving_onto: Some(base),
        ..closed_as(row, "closing")
    })
}

/// `kk close` of a thread that is already `closing` while its children
/// move off it: begins the cleanup once they all have, or says who is
/// left.
fn closing_with_children(
    cx: &Context<'_>,
    store: &mut Store,
    row: &view::Row,
) -> Result<Closed, Failure> {
    use cleanup::children::{Finished, finish};
    match finish(cx, store, &row.thread_id)? {
        Finished::Waits(children) => Ok(Closed {
            how: "closing".to_string(),
            moving: children,
            ..closed_as(row, "closing")
        }),
        Finished::Nothing => Err(Failure::new(
            4,
            "thread_changed",
            format!("{} changed while kiki looked at it; try again", row.slug),
        )),
        Finished::Cleaned(operation_id, outcome) => {
            let (plan, error, _) = finished_op(store, &operation_id)?;
            match outcome {
                Outcome::Done => Ok(Closed {
                    how: plan["how"].as_str().unwrap_or("kept").to_string(),
                    kept: plan["kept"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|commit| commit.as_str().map(str::to_string))
                        .collect(),
                    trash_path: plan["trash_path"].as_str().map(PathBuf::from),
                    ..closed_as(row, "kept")
                }),
                _ => Err(Failure::failed(
                    "cleanup_failed",
                    format!(
                        "{} was not closed: {}",
                        row.slug,
                        error.unwrap_or_else(|| "an unknown error".to_string())
                    ),
                )
                .with_next(format!("kk status {}", row.slug))),
            }
        }
    }
}

/// Makes a trial copy of each child's own revisions on `base`, then
/// abandons the copies. If any copy has a conflict, it refuses and names
/// that child, and nothing has moved
/// (`docs/reference/book/03-threads.md#closing-a-thread`).
///
/// Each child's folder is saved first (a jj snapshot), so the trial
/// covers its newest edits. The copies are made with `jj duplicate` under
/// the repo lock, and found again as the commits that jj did not have at
/// the operation before.
fn try_moves(
    cx: &Context<'_>,
    store: &mut Store,
    held: &mut Held,
    repo: &Repo,
    row: &view::Row,
    base: &str,
) -> Result<(), Failure> {
    let children: Vec<(String, String, String)> = {
        let mut statement = store
            .reader()
            .prepare(
                "SELECT thread_id, slug, workspace_name FROM threads
                 WHERE parent_id = ?1 AND lifecycle NOT IN ('closed','failed','arrived')
                 ORDER BY created_at, thread_id",
            )
            .map_err(db("list children"))?;
        statement
            .query_map([&row.thread_id], |found| {
                Ok((found.get(0)?, found.get(1)?, found.get(2)?))
            })
            .map_err(db("list children"))?
            .collect::<Result<_, _>>()
            .map_err(db("list children"))?
    };
    match held.repo(&repo.repo_id, COMMAND_WAIT) {
        Ok(()) => {}
        Err(Taken::Busy) => return Err(busy()),
        Err(Taken::Failed(failure)) => return Err(failure),
    }
    let tried = (|| {
        let root = &repo.root_path;
        let fds = held.fds();
        let jj_write = |args: &[&str]| -> Result<String, Failure> {
            let mut all = vec!["--ignore-working-copy"];
            all.extend_from_slice(args);
            cx.outside
                .jj
                .run(root, &all, &fds)
                .map(|out| out.stdout_text())
                .map_err(|error| error.into_failure("jj_failed"))
        };
        for (child_id, slug, workspace_name) in &children {
            unsaved::guard(cx, store, child_id, unsaved::Action::Close, &fds).map_err(
                |failure| Failure {
                    message: format!("{slug} must move off {}: {}", row.slug, failure.message),
                    ..failure
                },
            )?;
            let own = format!(
                "::{}@ ~ ::{}@",
                chain::quote(workspace_name),
                chain::quote(&row.workspace_name)
            );
            let op = jj_write(&["op", "log", "-n", "1", "--no-graph", "-T", "id"])?;
            let op = op.trim();
            jj_write(&["duplicate", "-r", &own, "--onto", base])?;
            let copies = format!("({base}:: ~ ::at_operation({op}, visible_heads()))");
            let conflicts = crate::update::commits(cx, root, &format!("conflicts() & {copies}"))?;
            let paths = if conflicts.is_empty() {
                String::new()
            } else {
                crate::update::read(
                    cx,
                    root,
                    &[
                        "log",
                        "--no-graph",
                        "-r",
                        &format!("conflicts() & {copies}"),
                        "-T",
                        r#"conflicted_files.map(|f| f.path()).join(", ") ++ "\n""#,
                    ],
                )
                .unwrap_or_default()
            };
            jj_write(&["abandon", &copies])?;
            if !conflicts.is_empty() {
                return Err(Failure::new(
                    4,
                    "child_conflict",
                    format!(
                        "moving {slug} off {} onto {} would conflict{}; nothing moved",
                        row.slug,
                        short(base),
                        match paths.trim() {
                            "" => String::new(),
                            files => format!(" in {}", files.replace('\n', ", ")),
                        }
                    ),
                )
                .with_next(format!("kk close {slug}"))
                .with_next(format!("kk close {} --with-children", row.slug)));
            }
        }
        Ok(())
    })();
    held.release_repo();
    tried
}

/// The names of open children that would have to move off this thread:
/// all but those whose work already arrived.
fn moving_children(store: &Store, thread_id: &str) -> Result<Vec<String>, Failure> {
    let conn = store.reader();
    let mut statement = conn
        .prepare(
            "SELECT slug FROM threads WHERE parent_id = ?1
             AND lifecycle NOT IN ('closed','failed','arrived')",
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
