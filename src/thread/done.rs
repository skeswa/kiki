//! Finishing work: `kk done`. See
//! `docs/reference/book/03-threads.md#finishing-work` and
//! `docs/reference/book/09-commands.md#kk-done`.
//!
//! `kk done -m <text>` commits the working revision `@` with that
//! description. Its steps:
//!
//! 1. Save the folder with jj (a snapshot). Refuse with exit code 4 a
//!    stale workspace, a `diverged` thread, one in `recovery`, an empty
//!    `@`, or a conflict anywhere in the owned chain. Refuse once work
//!    that undoes the last base update ([`super::undone`]).
//! 2. Run `[done] check`, if it is set, holding no repo lock. If it fails,
//!    nothing is committed. If files changed while it ran, stop.
//! 3. `jj commit -m <text>`.
//! 4. Catch up. Catch-up moves kiki's bookmark to the new finished tip
//!    and writes each child's waiting base update
//!    ([`crate::catchup::behind`]).
//!
//! Step 4 is ordinary catch-up, the same that follows a plain `jj commit`.
//! So a `kk done` killed after step 3 needs no journal: the next command
//! or hook finishes it.

use std::path::Path;

use rusqlite::OptionalExtension;

use super::{unsaved, view, which};
use crate::catchup::{self, Repo, Scope};
use crate::chain::{self, Bookmark, Chain};
use crate::config;
use crate::failure::Failure;
use crate::operations::locks::{COMMAND_WAIT, Held, Taken};
use crate::operations::{self, Context};
use crate::outside::{self, OutsideError};
use crate::store::Store;

/// What `kk done` made.
#[derive(Debug, Clone)]
pub struct Finished {
    pub thread_id: String,
    pub repo: Repo,
    /// The finished revision's commit id.
    pub commit: String,
    pub title: String,
    /// Child threads whose base update now waits, by name.
    pub will_update: Vec<String>,
    /// Files that jj left out, which stay unfinished work.
    pub left_out: Vec<String>,
    /// Problems that did not stop it, such as a bookmark someone moved.
    pub warnings: Vec<String>,
}

/// Finishes the working revision of the thread meant by `thread` and
/// `cwd`, as `kk done -m <message>` does.
pub fn done(
    cx: &Context<'_>,
    store: &mut Store,
    cwd: &Path,
    thread: Option<&str>,
    message: &str,
) -> Result<Finished, Failure> {
    if message.trim().is_empty() {
        return Err(Failure::new(
            2,
            "no_message",
            "kk done needs a description: kk done -m \"<what and why>\"",
        ));
    }
    let thread_id = which::one(store, thread, cwd, "kk done")?;
    own_thread_only(&thread_id, "kk done")?;
    let row = view::row(store.reader(), &thread_id)?
        .ok_or_else(|| Failure::new(2, "no_thread", format!("there is no thread {thread_id}")))?;
    check_row(store, &row)?;
    let repo = super::close::repo_of(store, &row.repo_id)?;
    let settings = config::Config::load()?.settings(Some(&repo.root_path));

    let depth = operations::depth(store, &thread_id)?;
    let mut held = Held::new(&cx.locks);
    take(held.thread(&thread_id, depth, COMMAND_WAIT))?;
    take(held.repo(&repo.repo_id, COMMAND_WAIT))?;
    let (chain, left_out) = look(cx, store, &held, &repo, &row)?;
    let head = chain.head.clone().map(|(commit, _)| commit);
    let on_purpose = super::undone::refuse_once(cx, store, &repo, &row, &chain)?;

    // The check may run for minutes, so it never holds the repo lock
    // (`docs/reference/book/13-architecture/crates.md#locks`).
    let check = settings.done.check.trim();
    if !check.is_empty() {
        held.release_repo();
        run_check(check, &row.workspace, settings.done.check_timeout)?;
        take(held.repo(&repo.repo_id, COMMAND_WAIT))?;
        let (again, _) = look(cx, store, &held, &repo, &row)?;
        if again.head.map(|(commit, _)| commit) != head {
            return Err(Failure::new(
                4,
                "changed_during_check",
                "files changed while [done] check ran, so kiki did not commit; run kk done again",
            ));
        }
    }

    cx.stop("done.commit:before");
    cx.outside
        .jj
        .run(&row.workspace, &["commit", "-m", message], &held.fds())
        .map_err(|error| error.into_failure("jj_failed"))?;
    cx.stop("done.commit:after");
    let finished = read_head_parent(cx, &row.workspace, &held)?;
    drop(held);
    if let Some(on_purpose) = &on_purpose {
        super::undone::record(cx, store, &row, on_purpose, &finished.0)?;
    }

    // The same catch-up that follows a plain `jj commit`: it moves the
    // bookmark and writes each child's waiting update.
    let report = catchup::catch_up_only(
        cx,
        store,
        &Scope::Command {
            cwd: row.workspace.clone(),
        },
    )?;
    let mut warnings = report.warnings;
    if let Some(words) = bookmark_words(cx, store, &repo, &row)? {
        warnings.push(words);
    }
    Ok(Finished {
        thread_id,
        repo,
        commit: finished.0,
        title: finished.1,
        will_update: waiting_children(store, &row.thread_id)?,
        left_out,
        warnings,
    })
}

/// Refuses an agent that names a thread other than its own: `kk done` and
/// `kk sync` are "own thread" commands (`docs/reference/book/09-commands.md`).
pub(crate) fn own_thread_only(thread_id: &str, command: &str) -> Result<(), Failure> {
    crate::caller::require_own_thread(thread_id, command)
}

/// The refusals that need only the database: a thread that is not open,
/// `diverged`, in `recovery`, or in the middle of an update.
fn check_row(store: &Store, row: &view::Row) -> Result<(), Failure> {
    if !matches!(row.lifecycle.as_str(), "active" | "proposed") {
        return Err(Failure::new(
            4,
            "not_open",
            format!(
                "{} is {}; only an open thread finishes work",
                row.slug, row.lifecycle
            ),
        ));
    }
    if let Some(why) = &row.diverged {
        return Err(diverged(&row.slug, why));
    }
    if let Some(state) = open_update(store, &row.thread_id)? {
        return Err(if state == "recovery" {
            Failure::new(
                4,
                "recovery",
                format!(
                    "{} is in recovery: kiki could not prove that an update kept every edit",
                    row.slug
                ),
            )
            .with_next(format!("kk repair {}", row.slug))
        } else {
            Failure::new(
                4,
                "updating",
                format!(
                    "kiki is moving the files of {}; run kk done again soon",
                    row.slug
                ),
            )
        });
    }
    Ok(())
}

/// The state of a started update, `updating` or `recovery`, if any.
pub(crate) fn open_update(store: &Store, thread_id: &str) -> Result<Option<String>, Failure> {
    store
        .reader()
        .query_row(
            "SELECT state FROM base_updates
             WHERE thread_id = ?1 AND state IN ('updating','recovery') LIMIT 1",
            [thread_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("read the thread's updates"))
}

fn diverged(name: &str, why: &str) -> Failure {
    Failure::new(4, "diverged", format!("{name} is diverged: {why}"))
        .with_next(format!("kk repair {name}"))
}

/// Saves the folder, records its unsaved files, and reads the chain at the
/// operation that the save made. Refuses what step 1 refuses. Returns the
/// chain and the files that jj left out.
fn look(
    cx: &Context<'_>,
    store: &mut Store,
    held: &Held,
    repo: &Repo,
    row: &view::Row,
) -> Result<(Chain, Vec<String>), Failure> {
    let saved = match unsaved::snapshot(cx, &row.workspace, &held.fds()) {
        Ok(saved) => saved,
        Err(failure) if failure.message.contains("stale") => {
            // `jj workspace update-stale` once removed an unsaved file from
            // disk, so the agent must use kiki's own way
            // (`docs/reference/book/05-cascade.md#two-shapes-of-update`).
            return Err(Failure::new(
                4,
                "stale",
                format!(
                    "the workspace of {} is stale: jj changed its revisions, and its files are behind",
                    row.slug
                ),
            )
            .with_next("kk sync"));
        }
        Err(failure) => return Err(failure),
    };
    let now = cx.now();
    store.write(|tx| unsaved::record(tx, &row.thread_id, &saved.paths, now))?;
    let op = &crate::catchup::one_head(repo, "kk done")?;
    let chain = chain::read_thread(cx, store.reader(), &repo.root_path, op, &row.thread_id)?
        .ok_or_else(|| {
            Failure::new(
                4,
                "workspace_missing",
                format!("jj does not list the workspace of {}", row.slug),
            )
            .with_next(format!("kk repair {}", row.slug))
        })?;
    if let Some(why) = &chain.diverged {
        return Err(diverged(&row.slug, why));
    }
    refuse_conflicts(cx, repo, op, &chain)?;
    let working = chain.revisions.first().filter(|revision| revision.working);
    if working.is_none_or(|revision| revision.empty) {
        let mut message = format!("{} has no changes to finish", row.slug);
        if !saved.paths.is_empty() {
            message.push_str(&format!("; jj did not save {}", saved.paths.join(", ")));
        }
        return Err(Failure::new(4, "no_changes", message));
    }
    Ok((chain, saved.paths))
}

/// Refuses while any revision of the owned chain has a conflict.
///
/// A conflict counts where it first appears. Editing files fixes only
/// `@`, so for a revision beneath it, kk done prints the `jj squash`
/// that moves the fix down (`docs/reference/book/03-threads.md#finished-revisions`).
fn refuse_conflicts(cx: &Context<'_>, repo: &Repo, op: &str, chain: &Chain) -> Result<(), Failure> {
    // The lowest conflicted revision: jj lists the chain newest first.
    let Some(lowest) = chain
        .revisions
        .iter()
        .rev()
        .find(|revision| revision.conflict)
    else {
        return Ok(());
    };
    let files = conflicted_files(cx, repo, op, &lowest.commit)?;
    let short = chain::short(&lowest.commit);
    if lowest.working {
        return Err(Failure::new(
            4,
            "conflicted",
            format!(
                "refused: the working revision {short} still has a conflict in {}; fix the files first",
                files
            ),
        ));
    }
    Err(Failure::new(
        4,
        "conflicted",
        format!(
            "refused: {short} still has a conflict in {files}\nfix the file, then run: jj squash --into {short}"
        ),
    ))
}

/// The conflicted files of one commit, joined with commas.
fn conflicted_files(
    cx: &Context<'_>,
    repo: &Repo,
    op: &str,
    commit: &str,
) -> Result<String, Failure> {
    let output = cx
        .outside
        .jj
        .read_at(
            &repo.root_path,
            op,
            &[
                "file",
                "list",
                "-r",
                commit,
                "-T",
                r#"if(conflict, path ++ "\n")"#,
            ],
        )
        .map_err(|error| error.into_failure("jj_failed"))?;
    let files: Vec<String> = output.stdout_text().lines().map(str::to_string).collect();
    Ok(if files.is_empty() {
        "some file".to_string()
    } else {
        files.join(", ")
    })
}

/// Runs `[done] check` in the workspace. A failure prints its output and
/// ends `kk done` with exit code 1, with nothing committed.
fn run_check(command: &str, workspace: &Path, limit: std::time::Duration) -> Result<(), Failure> {
    match outside::run_shell(command, workspace, limit) {
        Ok(output) if output.success() => Ok(()),
        Ok(output) => {
            let code = output
                .code
                .map_or("a signal".to_string(), |code| format!("code {code}"));
            let mut message = format!("[done] check failed with {code}, so nothing was committed");
            let shown = format!("{}{}", output.stdout_text(), output.stderr_text());
            if !shown.trim().is_empty() {
                message.push('\n');
                message.push_str(shown.trim_end());
            }
            Err(Failure::failed("check_failed", message))
        }
        Err(OutsideError::TimedOut { after, .. }) => Err(Failure::failed(
            "check_timed_out",
            format!(
                "[done] check ran longer than {}s and was stopped, so nothing was committed",
                after.as_secs()
            ),
        )),
        Err(error) => Err(error.into_failure("check_failed")),
    }
}

/// The commit id and first line of `@-`, the revision `jj commit` just
/// finished.
fn read_head_parent(
    cx: &Context<'_>,
    workspace: &Path,
    held: &Held,
) -> Result<(String, String), Failure> {
    let output = cx
        .outside
        .jj
        .run(
            workspace,
            &[
                "--ignore-working-copy",
                "log",
                "--no-graph",
                "-r",
                "@-",
                "-T",
                r#"commit_id ++ "\t" ++ description.first_line() ++ "\n""#,
            ],
            &held.fds(),
        )
        .map_err(|error| error.into_failure("jj_failed"))?;
    let text = output.stdout_text();
    let (commit, title) = text
        .lines()
        .next()
        .and_then(|line| line.split_once('\t'))
        .ok_or_else(|| {
            Failure::outside("jj_unreadable", "jj did not show the finished revision")
        })?;
    Ok((commit.to_string(), title.to_string()))
}

/// A sentence about a bookmark that someone else moved or deleted, which
/// kiki leaves alone (`docs/reference/book/03-threads.md#the-bookmark`).
fn bookmark_words(
    cx: &Context<'_>,
    store: &Store,
    repo: &Repo,
    row: &view::Row,
) -> Result<Option<String>, Failure> {
    let Some(name) = &row.bookmark else {
        return Ok(None);
    };
    let seen = catchup::seen(store, &repo.repo_id)?;
    let Some(op) = seen.op_heads.first() else {
        return Ok(None);
    };
    let chain = chain::read_thread(cx, store.reader(), &repo.root_path, op, &row.thread_id)?;
    Ok(match chain.map(|chain| chain.bookmark) {
        Some(Bookmark::Moved { at }) => Some(format!(
            "bookmark {name} was moved by someone else, to {}; kiki leaves it there",
            at.iter()
                .map(|c| chain::short(c))
                .collect::<Vec<_>>()
                .join(" and ")
        )),
        Some(Bookmark::Gone) => Some(format!(
            "bookmark {name} was deleted or renamed by someone else; kiki leaves it"
        )),
        _ => None,
    })
}

/// The names of this thread's children whose base update waits.
pub(crate) fn waiting_children(store: &Store, thread_id: &str) -> Result<Vec<String>, Failure> {
    let mut statement = store
        .reader()
        .prepare(
            "SELECT t.slug FROM threads t JOIN base_updates u ON u.thread_id = t.thread_id
             WHERE t.parent_id = ?1 AND u.state = 'waiting'
               AND t.lifecycle IN ('active','proposed')
             ORDER BY t.created_at, t.thread_id",
        )
        .map_err(db("list the children"))?;
    statement
        .query_map([thread_id], |row| row.get(0))
        .map_err(db("list the children"))?
        .collect::<Result<_, _>>()
        .map_err(db("list the children"))
}

/// A lock that a command needs: busy for too long ends it with code 6.
pub(crate) fn take(taken: Result<(), Taken>) -> Result<(), Failure> {
    match taken {
        Ok(()) => Ok(()),
        Err(Taken::Busy) => Err(Failure::new(
            6,
            "lock_busy",
            "another kk kept the thread or repo busy for 30 seconds; try again",
        )),
        Err(Taken::Failed(failure)) => Err(failure),
    }
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
