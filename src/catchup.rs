//! Catch-up: compares the world with the database, and finishes or undoes
//! interrupted work. Every command and hook runs it first, because kiki has
//! no server that watches all the time. See
//! `docs/reference/book/13-architecture/op-log-watcher.md#what-catch-up-does`.
//!
//! The steps, in order:
//!
//! 1. Read what changed in jj ([`look_at_repo`]): trunk, and each
//!    thread's chain, finished tip, and bookmark ([`crate::chain`]). Before
//!    saving it, notice work that landed on trunk
//!    ([`crate::arrive::landing`]).
//! 2. Look at processes, Rex terminals, and the trash. [`agents`] looks
//!    at the Rex server, launch attempts, and harness processes.
//!    [`crate::cleanup::trash::look`] looks at the trash and its disk.
//! 3. Record what it saw, one event for each change, in one short
//!    transaction. That includes the waiting base update of each child
//!    whose parent finished more work ([`behind`]).
//! 4. Finish or undo interrupted work ([`crate::operations::recover`]).
//! 5. Start work that is due, if this caller may. So far that is moving
//!    kiki's own bookmarks forward to their finished tips, and, in the
//!    watcher only, base updates at an idle moment
//!    ([`crate::update::due`]), wakes ([`crate::note::wake`]), and
//!    deleting trash entries past their day.
//! 6. Start the watcher if it is missing ([`crate::watch::start_if_missing`]).
//!    Only a command or a hook does this; the watcher is already running.
//!
//! Catch-up is safe to repeat. A problem with one repo or thread never
//! stops the rest; it becomes a warning in the [`Report`].

use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{OptionalExtension, params};
use serde_json::json;

use crate::failure::Failure;
use crate::operations::locks::{CATCH_UP_WAIT, Held, Taken};
use crate::operations::{self, Context, Within};
use crate::outside::jj;
use crate::store::{Event, Store, record_event};

pub mod agents;
pub mod behind;

/// Who is catching up. It decides how much catch-up looks at and does
/// (the table in `op-log-watcher.md#what-catch-up-does`).
#[derive(Debug, Clone)]
pub enum Scope {
    /// A hook: its own thread, and its repo's jj.
    Hook { thread_id: String },
    /// A command run in `cwd`: the managed repo that holds `cwd`, or every
    /// repo when `cwd` is in none.
    Command { cwd: PathBuf },
    /// The watcher: every repo.
    Watcher,
}

/// What catch-up could not do. Each line is one plain sentence for a
/// person; a command prints them on standard error.
#[derive(Debug, Default)]
pub struct Report {
    pub warnings: Vec<String>,
}

/// One registered repo.
#[derive(Debug, Clone)]
pub struct Repo {
    pub repo_id: String,
    /// The main folder.
    pub root_path: PathBuf,
    /// The folder of jj's operation heads, `<main>/.jj/repo/op_heads/heads`.
    pub op_heads_path: PathBuf,
}

/// Runs catch-up for `scope`, then starts the watcher if a command or hook
/// finds it missing.
pub fn catch_up(cx: &Context<'_>, store: &mut Store, scope: &Scope) -> Result<Report, Failure> {
    let report = catch_up_only(cx, store, scope)?;
    if !matches!(scope, Scope::Watcher) {
        crate::watch::start_if_missing(cx);
    }
    Ok(report)
}

/// Catch-up without its last step: it never starts the watcher.
/// `kk watch --status` and `--stop` use it, so asking about the watcher,
/// or stopping it, does not start a new one
/// (`docs/reference/book/09-commands.md#kk-watch`).
pub fn catch_up_only(
    cx: &Context<'_>,
    store: &mut Store,
    scope: &Scope,
) -> Result<Report, Failure> {
    let mut report = Report::default();
    let (repos, within) = match scope {
        Scope::Command { cwd } => {
            let repos = repos_for(store, cwd)?;
            let ids = repos.iter().map(|repo| repo.repo_id.clone()).collect();
            (repos, Within::Repos(ids))
        }
        Scope::Hook { thread_id } => {
            let repos = repos(store)?
                .into_iter()
                .filter(|repo| {
                    thread_repo(store, thread_id).ok().flatten().as_ref() == Some(&repo.repo_id)
                })
                .collect();
            (repos, Within::Thread(thread_id.clone()))
        }
        Scope::Watcher => (repos(store)?, Within::Everywhere),
    };

    // A hook looks at jj for its own thread only, and never blocks
    // (`13-architecture/op-log-watcher.md`). So it runs only the landing
    // tests that its own trunk update waits for: its thread's, and those
    // of the parents below it, which land first. It runs no GitHub
    // lookup, which goes over the network. Commands and the watcher test
    // every thread.
    let lineage = match scope {
        Scope::Hook { thread_id } => lineage(store, thread_id)?,
        Scope::Command { .. } | Scope::Watcher => Vec::new(),
    };
    let landing = match scope {
        Scope::Hook { .. } => Landing::Own(&lineage),
        Scope::Command { .. } | Scope::Watcher => Landing::All,
    };
    for repo in &repos {
        let mut look = look_at_repo(cx, store, repo, landing, &mut report.warnings)?;
        if let Look::Saved(due) = &look
            && !due.is_empty()
        {
            // Kiki's own bookmarks follow the finished tips. A hook moves
            // only its own thread's. Each move is a new jj operation, so
            // kiki then looks once more, to save the heads after it.
            let mut moved = false;
            for due in due {
                if let Scope::Hook { thread_id } = scope
                    && *thread_id != due.thread_id
                {
                    continue;
                }
                match crate::chain::move_bookmark(cx, store, repo, due) {
                    Ok(done) => moved |= done,
                    Err(failure) => report.warnings.push(format!(
                        "could not move bookmark {}: {}",
                        due.bookmark, failure.message
                    )),
                }
            }
            if moved {
                look = look_at_repo(cx, store, repo, landing, &mut report.warnings)?;
            }
        }
        match look {
            Look::Unchanged | Look::Saved(_) => {}
            Look::Busy => report.warnings.push(format!(
                "skipped {}: another kk holds its repo lock",
                repo.root_path.display()
            )),
            Look::Unreadable(problem) => report
                .warnings
                .push(format!("skipped {}: {problem}", repo.root_path.display())),
            Look::GaveUp => report.warnings.push(format!(
                "skipped {}: other callers kept changing what kiki saw of it",
                repo.root_path.display()
            )),
        }
    }

    if let Err(failure) = agents::look(cx, store, &within) {
        report
            .warnings
            .push(format!("could not look at agents: {}", failure.message));
    }

    let recovered = operations::recover(cx, store, &within)?;
    for thread_id in recovered.busy {
        report.warnings.push(format!(
            "skipped thread {thread_id}: another kk holds its lock"
        ));
    }
    for (operation_id, message) in recovered.failed {
        report.warnings.push(format!(
            "operation {operation_id} did not finish: {message}"
        ));
    }
    for (operation_id, message) in recovered.stuck {
        report.warnings.push(format!(
            "operation {operation_id} is stuck: {message}; run `kk inbox`"
        ));
    }

    // Arrivals: collect check results and follow what changed. The
    // watcher also starts checks, folds, and cleans up; a hook starts its
    // own thread's checks (`crate::arrive`).
    report.warnings.extend(crate::arrive::look(
        cx,
        store,
        &within,
        matches!(scope, Scope::Watcher),
    ));

    // Only the watcher starts base updates for every thread: a command or
    // hook that notices one leaves it to the watcher, and a hook runs its
    // own thread's at a safe moment (`05-cascade.md#idle-agents`).
    if matches!(scope, Scope::Watcher) {
        match crate::update::due::run_all(cx, store) {
            Ok(warnings) => report.warnings.extend(warnings),
            Err(failure) => report
                .warnings
                .push(format!("could not run due updates: {}", failure.message)),
        }
        // Wakes come after updates, so a wake for an update's conflicts
        // goes out in the same pass (`crate::note::wake`).
        match crate::note::wake::run_all(cx, store) {
            Ok(warnings) => report.warnings.extend(warnings),
            Err(failure) => report
                .warnings
                .push(format!("could not send wakes: {}", failure.message)),
        }
        // Cleanup comes last, so a child that an update just moved off a
        // landed thread no longer holds that thread back.
        match crate::cleanup::automatic::run_all(cx, store) {
            Ok(warnings) => report.warnings.extend(warnings),
            Err(failure) => report
                .warnings
                .push(format!("could not clean up: {}", failure.message)),
        }
    }

    // The trash: keep and report entries that changed after they were
    // moved there, and, in the watcher, delete those past their day.
    let ids: Vec<String> = repos.iter().map(|repo| repo.repo_id.clone()).collect();
    let in_repos = match within {
        Within::Everywhere => None,
        _ => Some(ids.as_slice()),
    };
    // A hook looks only at its own thread, and the trash is no thread's.
    let delete_due = matches!(scope, Scope::Watcher);
    if !matches!(scope, Scope::Hook { .. }) {
        match crate::cleanup::trash::look(cx, store, in_repos, delete_due) {
            Ok(warnings) => report.warnings.extend(warnings),
            Err(failure) => report
                .warnings
                .push(format!("could not look at the trash: {}", failure.message)),
        }
    }
    Ok(report)
}

/// Reads one repo's jj again and saves what changed, with nothing else
/// that catch-up does: no bookmark moves, no recovery, no updates.
///
/// An update calls it once it holds the thread lock, so it reads its
/// target again there (`05-cascade.md#waiting-updates-merge`). When jj's
/// heads have not moved, it costs one folder listing and runs no jj. It
/// runs no landing test: an update may run inside a hook, and a thread
/// that waits for its test keeps waiting until the next command or the
/// watcher tests it ([`crate::arrive::landing::waiting_for_test`]).
pub fn look_again(cx: &Context<'_>, store: &mut Store, repo_id: &str) -> Result<(), Failure> {
    let Some(repo) = repos(store)?
        .into_iter()
        .find(|repo| repo.repo_id == repo_id)
    else {
        return Ok(());
    };
    // Its warnings concern other threads; the caller's own work goes on.
    let mut warnings = Vec::new();
    match look_at_repo(cx, store, &repo, Landing::Skip, &mut warnings)? {
        Look::Unchanged | Look::Saved(_) => Ok(()),
        Look::Busy => Err(Failure::new(
            4,
            "repo_lock_busy",
            "another kk holds the repo lock, so kiki could not read the target again",
        )),
        Look::Unreadable(problem) => Err(Failure::new(4, "repo_unreadable", problem)),
        Look::GaveUp => Err(Failure::new(
            4,
            "repo_changing",
            "jj kept changing while kiki read the target again",
        )),
    }
}

/// Every registered repo, oldest first.
pub fn repos(store: &Store) -> Result<Vec<Repo>, Failure> {
    repos_with(store.reader())
}

/// [`repos`], read through an open connection.
pub fn repos_with(conn: &rusqlite::Connection) -> Result<Vec<Repo>, Failure> {
    let mut statement = conn
        .prepare(
            "SELECT repo_id, root_path, op_heads_path FROM repos
             WHERE unregistered_at IS NULL ORDER BY repo_id",
        )
        .map_err(db("list the repos"))?;
    statement
        .query_map([], |row| {
            Ok(Repo {
                repo_id: row.get(0)?,
                root_path: PathBuf::from(row.get::<_, String>(1)?),
                op_heads_path: PathBuf::from(row.get::<_, String>(2)?),
            })
        })
        .map_err(db("list the repos"))?
        .collect::<Result<_, _>>()
        .map_err(db("list the repos"))
}

/// The repos a command run in `cwd` means: the one whose main folder or
/// open thread folder holds `cwd`, or else all of them
/// (`docs/reference/book/09-commands.md#kk-ls`).
pub fn repos_for(store: &Store, cwd: &Path) -> Result<Vec<Repo>, Failure> {
    let all = repos(store)?;
    let cwd = std::fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf());
    let conn = store.reader();
    let mut statement = conn
        .prepare(
            "SELECT workspace_path FROM threads
             WHERE repo_id = ?1 AND lifecycle NOT IN ('closed','failed')",
        )
        .map_err(db("list the workspaces"))?;
    for repo in &all {
        let folders: Vec<String> = statement
            .query_map([&repo.repo_id], |row| row.get(0))
            .map_err(db("list the workspaces"))?
            .collect::<Result<_, _>>()
            .map_err(db("list the workspaces"))?;
        let inside = cwd.starts_with(&repo.root_path)
            || folders.iter().any(|folder| cwd.starts_with(folder));
        if inside {
            return Ok(vec![repo.clone()]);
        }
    }
    Ok(all)
}

/// A thread and each parent below it, nearest first.
fn lineage(store: &Store, thread_id: &str) -> Result<Vec<String>, Failure> {
    let mut found = vec![thread_id.to_string()];
    // A loop of parents is impossible, but the limit keeps a bad row from
    // stalling a hook.
    while found.len() < 64 {
        let parent: Option<String> = store
            .reader()
            .query_row(
                "SELECT parent_id FROM threads WHERE thread_id = ?1",
                [found.last().unwrap()],
                |row| row.get(0),
            )
            .optional()
            .map_err(db("read a thread's parent"))?
            .flatten();
        match parent {
            Some(parent) if !found.contains(&parent) => found.push(parent),
            _ => break,
        }
    }
    Ok(found)
}

fn thread_repo(store: &Store, thread_id: &str) -> Result<Option<String>, Failure> {
    store
        .reader()
        .query_row(
            "SELECT repo_id FROM threads WHERE thread_id = ?1",
            [thread_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("find a thread's repo"))
}

/// What kiki last saw of a repo's jj: one `jj_seen` row.
#[derive(Debug, Clone, Default)]
pub struct Seen {
    /// Raised by each caller that saves new facts. A caller saves only if
    /// it is still the number it read.
    pub counter: i64,
    /// Whether the row exists yet.
    pub exists: bool,
    pub op_heads: Vec<String>,
    pub trunk: Option<String>,
    pub problem: Option<String>,
}

/// Reads the `jj_seen` row of a repo.
pub fn seen(store: &Store, repo_id: &str) -> Result<Seen, Failure> {
    seen_with(store.reader(), repo_id)
}

/// [`seen`], read through an open connection.
pub fn seen_with(conn: &rusqlite::Connection, repo_id: &str) -> Result<Seen, Failure> {
    let row = conn
        .query_row(
            "SELECT counter, op_heads, trunk, problem FROM jj_seen WHERE repo_id = ?1",
            [repo_id],
            |row| {
                Ok(Seen {
                    counter: row.get(0)?,
                    exists: true,
                    op_heads: serde_json::from_str(&row.get::<_, String>(1)?).unwrap_or_default(),
                    trunk: row.get(2)?,
                    problem: row.get(3)?,
                })
            },
        )
        .optional()
        .map_err(db("read what kiki saw of jj"))?;
    Ok(row.unwrap_or_default())
}

/// How looking at one repo went.
#[derive(Debug)]
enum Look {
    /// jj's heads are the ones kiki last saw, so no jj ran.
    Unchanged,
    /// New facts were saved. These bookmark moves are due.
    Saved(Vec<crate::chain::Due>),
    /// Several heads needed joining, and the repo lock was busy.
    Busy,
    /// The repo could not be read. The reason is saved in `jj_seen`.
    Unreadable(String),
    /// Three times, another caller saved first. The next caller goes on.
    GaveUp,
}

/// Which threads a look at a repo runs landing detection's tests for
/// ([`crate::arrive::landing::look`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Landing<'a> {
    /// Every thread that waits for one, with the GitHub lookup. Commands
    /// and the watcher.
    All,
    /// Only these threads, with no GitHub lookup: a hook's thread and
    /// its parents.
    Own(&'a [String]),
    /// None, and jj is not read again only because a thread waits for
    /// one. A quick reread.
    Skip,
}

impl Landing<'_> {
    fn scope(&self) -> crate::arrive::landing::Testing<'_> {
        match self {
            Landing::All => crate::arrive::landing::Testing::All,
            Landing::Own(threads) => crate::arrive::landing::Testing::Own(threads),
            Landing::Skip => crate::arrive::landing::Testing::None,
        }
    }
}

/// How many times a reader starts again when another caller saved first.
const READ_TRIES: usize = 3;

/// How many more times it reads jj because landing detection changed
/// something: a landing, a merge test, or a tip it may test only once the
/// tip is saved.
const LANDING_PASSES: usize = 3;

/// Reads what changed in one repo's jj and saves it.
///
/// Looking takes no lock, so ten hooks may look at once, and a slow one
/// could save old facts over new ones. So each save is a compare-and-swap,
/// like a ticket number at a counter. A reader notes `jj_seen.counter`
/// before it reads jj, and saves only if the counter has not moved since.
/// Saving raises it by one. A reader that lost throws its facts away and
/// looks again. Each change then gets exactly one event, however many
/// callers noticed it.
/// compare-and-swap: https://en.wikipedia.org/wiki/Compare-and-swap
fn look_at_repo(
    cx: &Context<'_>,
    store: &mut Store,
    repo: &Repo,
    landing: Landing<'_>,
    warnings: &mut Vec<String>,
) -> Result<Look, Failure> {
    // After landing detection saved something, the chains are saved again
    // even if jj's heads did not move, so the threads' updates follow it.
    let mut force = false;
    let mut tested_after_save = false;
    for _ in 0..READ_TRIES + LANDING_PASSES {
        let before = seen(store, &repo.repo_id)?;
        let heads = match jj::list_op_heads(&repo.op_heads_path) {
            Ok(heads) if heads.len() == 1 => heads,
            Ok(heads) => match join_heads(cx, store, repo, heads)? {
                Joined::One(heads) => heads,
                Joined::Busy => return Ok(Look::Busy),
                Joined::Problem(problem) => {
                    return save_problem(cx, store, repo, &before, problem);
                }
            },
            Err(problem) => return save_problem(cx, store, repo, &before, problem),
        };
        if heads == before.op_heads
            && before.problem.is_none()
            && !force
            && !crate::arrive::landing::pending_any(
                store.reader(),
                &repo.repo_id,
                before.trunk.as_deref(),
                landing.scope(),
            )?
        {
            return Ok(Look::Unchanged);
        }
        let (mut chains, read_with_chains) = match crate::chain::read_repo_and_trunk(
            cx,
            store.reader(),
            &repo.root_path,
            &heads[0],
            &repo.repo_id,
        ) {
            Ok(read) => read,
            Err(failure) => {
                // The operation may be gone because someone trimmed jj's
                // operation log after kiki listed it. Then the heads have
                // changed too, and kiki looks again.
                if jj::list_op_heads(&repo.op_heads_path).is_ok_and(|now| now != heads) {
                    continue;
                }
                return save_problem(cx, store, repo, &before, failure.message);
            }
        };
        // The graph read above names trunk too. A repo with no open thread
        // reads no graph, so then trunk is read on its own.
        let trunk = match read_with_chains {
            Some(trunk) => Some(trunk),
            None => match read_trunk(cx, repo, &heads[0]) {
                Ok(trunk) => trunk,
                Err(problem) => {
                    if jj::list_op_heads(&repo.op_heads_path).is_ok_and(|now| now != heads) {
                        continue;
                    }
                    return save_problem(cx, store, repo, &before, problem);
                }
            },
        };
        // Landing detection comes before any trunk update, so a thread
        // whose work trunk holds is not moved onto it. Its merge tests are
        // jj operations, so jj is read again after it saved anything.
        let looked = crate::arrive::landing::look(
            cx,
            store,
            repo,
            &heads[0],
            trunk.as_deref(),
            &chains,
            landing.scope(),
            warnings,
        )?;
        if looked.read_again {
            force = true;
            continue;
        }
        // A folder that kiki cannot check counts as not stale, so a
        // failure here only leaves an update unqueued until the next look.
        let _ = crate::chain::mark_stale(
            cx,
            store,
            &repo.root_path,
            &heads[0],
            &repo.repo_id,
            &mut chains,
        );
        // While a bookmark move is due, the old heads stay saved. So the
        // next caller looks again, even if this one dies before the move or
        // may not make it.
        let due = due_moves(store, &chains)?;
        let facts = Facts {
            heads: if due.is_empty() {
                &heads
            } else {
                &before.op_heads
            },
            trunk: trunk.as_deref(),
            chains: Some(&chains),
        };
        if save(cx, store, repo, &before, &facts, None)? {
            // A thread whose new tip was just saved can be tested now.
            if looked.after_save && !tested_after_save {
                tested_after_save = true;
                force = true;
                continue;
            }
            return Ok(Look::Saved(due));
        }
    }
    Ok(Look::GaveUp)
}

fn save_problem(
    cx: &Context<'_>,
    store: &mut Store,
    repo: &Repo,
    before: &Seen,
    problem: String,
) -> Result<Look, Failure> {
    if before.problem.as_deref() != Some(problem.as_str()) {
        // If another caller saved first, it saw the same folder, so its
        // word stands; either way the repo is reported as unreadable.
        let facts = Facts {
            heads: &before.op_heads,
            trunk: before.trunk.as_deref(),
            chains: None,
        };
        save(cx, store, repo, before, &facts, Some(&problem))?;
    }
    Ok(Look::Unreadable(problem))
}

/// What one look at a repo's jj found.
struct Facts<'a> {
    heads: &'a [String],
    trunk: Option<&'a str>,
    /// Each thread's chain, or `None` when jj could not be read.
    chains: Option<&'a crate::chain::Chains>,
}

/// The bookmark moves that the chains just saved make due.
fn due_moves(
    store: &Store,
    chains: &crate::chain::Chains,
) -> Result<Vec<crate::chain::Due>, Failure> {
    let mut due = Vec::new();
    for (thread_id, chain) in chains {
        let row: Option<(String, Option<String>)> = store
            .reader()
            .query_row(
                "SELECT lifecycle, bookmark FROM threads WHERE thread_id = ?1",
                [thread_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(db("read a thread"))?;
        if let Some((lifecycle, bookmark)) = row
            && lifecycle == "active"
            && let Some(one) = crate::chain::due_move(thread_id, bookmark.as_deref(), chain)
        {
            due.push(one);
        }
    }
    Ok(due)
}

/// Saves new facts, if `jj_seen.counter` is still the one in `before`,
/// with one event for each change. Returns false if another caller saved
/// first.
fn save(
    cx: &Context<'_>,
    store: &mut Store,
    repo: &Repo,
    before: &Seen,
    facts: &Facts<'_>,
    problem: Option<&str>,
) -> Result<bool, Failure> {
    let now = cx.now();
    let heads_json = json!(facts.heads).to_string();
    let trunk = facts.trunk;
    store.write(|tx| {
        // Check the counter before writing anything, so a lost race
        // leaves no thread row half saved.
        let counter: Option<i64> = tx
            .query_row(
                "SELECT counter FROM jj_seen WHERE repo_id = ?1",
                [&repo.repo_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(db("read what kiki saw of jj"))?;
        if counter != before.exists.then_some(before.counter) {
            return Ok(false);
        }
        // If a thread row changed since the chains were read, nothing is
        // saved, and the caller reads again.
        if let Some(chains) = facts.chains {
            if !crate::chain::record(tx, &repo.repo_id, now, chains)? {
                return Ok(false);
            }
            // A child whose parent's finished tip moved is now `behind`,
            // and so is a root thread when trunk moved.
            behind::record(tx, &repo.repo_id, now, chains, trunk)?;
        }
        let changed = if before.exists {
            tx.execute(
                "UPDATE jj_seen SET counter = counter + 1, op_heads = ?1, trunk = ?2, problem = ?3
                 WHERE repo_id = ?4 AND counter = ?5",
                params![heads_json, trunk, problem, repo.repo_id, before.counter],
            )
        } else {
            tx.execute(
                "INSERT INTO jj_seen (repo_id, counter, op_heads, trunk, problem)
                 VALUES (?1, 1, ?2, ?3, ?4) ON CONFLICT (repo_id) DO NOTHING",
                params![repo.repo_id, heads_json, trunk, problem],
            )
        }
        .map_err(db("save what kiki saw of jj"))?;
        if changed == 0 {
            return Ok(false);
        }
        let event = |kind: &str, detail| {
            record_event(
                tx,
                &Event {
                    at: now,
                    repo_id: Some(&repo.repo_id),
                    thread_id: None,
                    actor: "kiki",
                    kind,
                    level: "silent",
                    detail,
                },
            )
        };
        if let (Some(old), Some(new)) = (before.trunk.as_deref(), trunk)
            && old != new
        {
            event("trunk_moved", json!({ "from": old, "to": new }))?;
        }
        if problem.is_some() && problem != before.problem.as_deref() {
            event("repo_unreadable", json!({ "problem": problem }))?;
        }
        if problem.is_none() && before.problem.is_some() {
            event("repo_readable", json!({}))?;
        }
        Ok(true)
    })
}

/// How many times to list the heads before joining them, and how long to
/// wait between lists. A list taken while jj swaps heads can show two for
/// an instant.
const HEAD_LISTS: usize = 5;
const BETWEEN_LISTS: Duration = Duration::from_millis(20);

enum Joined {
    One(Vec<String>),
    Busy,
    Problem(String),
}

/// The one operation head of `repo`, for a command that reads jj in the
/// middle of its work, after its own catch-up joined any extra heads.
///
/// Another jj command that ran just now may have left a second head. Then
/// kiki cannot tell which one to read. That is exit code 5, "an outside
/// tool is not answering", and the same command run again joins the heads
/// at its catch-up. `again` names that command.
pub fn one_head(repo: &Repo, again: &str) -> Result<String, Failure> {
    let heads = jj::list_op_heads(&repo.op_heads_path)
        .map_err(|problem| Failure::outside("jj_unreadable", problem))?;
    match <[String; 1]>::try_from(heads) {
        Ok([op]) => Ok(op),
        Err(_) => Err(Failure::outside(
            "several_heads",
            format!("jj has several operation heads right now; run {again} again"),
        )),
    }
}

/// Turns several operation heads, or none, into one.
///
/// Two jj commands that run at once can each leave a head. jj joins them
/// the next time an ordinary command runs. So kiki lists again a few
/// times, then runs one ordinary, harmless command under the repo lock:
/// `jj op log -n1 --ignore-working-copy`. On jj 0.46.0 it joined the heads
/// and left files alone. See
/// `docs/reference/book/13-architecture/op-log-watcher.md#several-operation-heads`.
fn join_heads(
    cx: &Context<'_>,
    store: &mut Store,
    repo: &Repo,
    mut heads: Vec<String>,
) -> Result<Joined, Failure> {
    for _ in 1..HEAD_LISTS {
        if heads.len() == 1 {
            return Ok(Joined::One(heads));
        }
        std::thread::sleep(BETWEEN_LISTS);
        heads = match jj::list_op_heads(&repo.op_heads_path) {
            Ok(heads) => heads,
            Err(problem) => return Ok(Joined::Problem(problem)),
        };
    }
    if heads.len() == 1 {
        return Ok(Joined::One(heads));
    }

    let mut held = Held::new(&cx.locks);
    match held.repo(&repo.repo_id, CATCH_UP_WAIT) {
        Ok(()) => {}
        Err(Taken::Busy) => return Ok(Joined::Busy),
        Err(Taken::Failed(failure)) => return Err(failure),
    }
    let found = match jj::list_op_heads(&repo.op_heads_path) {
        Ok(found) if found.len() == 1 => return Ok(Joined::One(found)),
        Ok(found) => found,
        Err(problem) => return Ok(Joined::Problem(problem)),
    };
    if let Err(error) = cx.outside.jj.run(
        &repo.root_path,
        &["op", "log", "-n1", "--ignore-working-copy"],
        &held.fds(),
    ) {
        return Ok(Joined::Problem(format!(
            "jj could not join its {} operation heads: {error}",
            found.len()
        )));
    }
    let after = match jj::list_op_heads(&repo.op_heads_path) {
        Ok(after) => after,
        Err(problem) => return Ok(Joined::Problem(problem)),
    };
    if after.len() != 1 {
        return Ok(Joined::Problem(format!(
            "jj has {} operation heads, even after kiki asked it to join them",
            after.len()
        )));
    }
    // The join happened once, under the repo lock, so its event is saved
    // here and not in the compare-and-swap save that follows.
    let now = cx.now();
    store.write(|tx| {
        record_event(
            tx,
            &Event {
                at: now,
                repo_id: Some(&repo.repo_id),
                thread_id: None,
                actor: "kiki",
                kind: "operation_heads_joined",
                level: "silent",
                detail: json!({ "heads": found, "head": after[0] }),
            },
        )
    })?;
    Ok(Joined::One(after))
}

/// Reads trunk's commit at one exact jj operation, without saving any
/// files ("Looking changes nothing", `docs/reference/book/02-invariants.md`).
/// `None` means jj resolved no trunk.
fn read_trunk(cx: &Context<'_>, repo: &Repo, head: &str) -> Result<Option<String>, String> {
    let output = cx
        .outside
        .jj
        .read_at(
            &repo.root_path,
            head,
            &[
                "log",
                "--no-graph",
                "-r",
                "trunk()",
                "-T",
                r#"commit_id ++ "\n""#,
            ],
        )
        .map_err(|error| format!("jj could not read it: {error}"))?;
    Ok(output.stdout_text().lines().next().map(str::to_string))
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}

/// What a look at jj's operation heads found, without running jj.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewestOperation {
    /// `dir` is not inside a jj repository.
    NoRepo,
    /// The one newest operation, by its id.
    One(String),
    /// None, or several at once, or a folder kiki could not read.
    ///
    /// Several heads are normal for an instant, until the next jj command
    /// joins them. Only full catch-up joins them itself, under the repo
    /// lock ([`catch_up`]). A caller that only looks leaves them alone.
    Unclear,
}

/// Finds jj's newest operation for the repository that holds `dir`.
///
/// It only lists a folder and runs no jj, so a hook with nothing to do
/// stays fast. See
/// `docs/reference/book/13-architecture/op-log-watcher.md#cost`.
pub fn newest_operation(dir: &Path) -> NewestOperation {
    let Some(heads) = jj::op_heads_dir(dir) else {
        return NewestOperation::NoRepo;
    };
    match jj::list_op_heads(&heads) {
        Ok(mut ids) if ids.len() == 1 => NewestOperation::One(ids.remove(0)),
        _ => NewestOperation::Unclear,
    }
}
