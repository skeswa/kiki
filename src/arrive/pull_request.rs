//! Pull requests to trunk, where the owner turned them on. See
//! `docs/reference/book/07-publishing.md#pull-requests` and
//! `docs/reference/book/07-publishing.md#what-kiki-sends-to-github`.
//!
//! Kiki pushes a thread's bookmark and opens a pull request only when
//! `[github] prs = true` is in the owner's own file, and either the owner
//! typed `kk close --pr` or `[arrive.trunk] approval = "pr"` is set. It
//! never merges, never comments, and never edits a title or body that is
//! already on GitHub (`02-invariants.md#your-words-are-yours`).
//!
//! `kk close` marks the arrival as one that ends in a pull request
//! ([`mark_wanted`]). Its gates run as usual. Once they pass, the arrival
//! is `ready`, and a caller that may act ([`step`]) does this, in order:
//!
//! 1. Refuse if the thread has a parent that has not landed.
//! 2. Refuse if its bookmark is gone, or somebody else moved it.
//! 3. Refuse if a revision to push has no description, since jj will not
//!    push it.
//! 4. Push the bookmark. If the branch on GitHub moved, jj refuses.
//! 5. Use the open pull request from that branch, if there is one.
//! 6. Otherwise open one with `gh pr create`. Its title is the first line
//!    of the oldest revision's description, and its body is every
//!    description, oldest first.
//!
//! A refusal sends the thread back to `active` with the reason, and drops
//! the wish to arrive. The thread stays `proposed` while its pull request
//! is open, and trunk updates wait, so reviewers see a branch that holds
//! still ([`crate::catchup::behind`]). Landing detection notices the merge
//! ([`super::landing`]).
//!
//! **No journal.** These steps are not an operation in the journal,
//! because each one can be repeated safely, like asking a shop twice
//! whether your order arrived. A second push of the same commit changes
//! nothing, and step 5 finds a pull request that a crash kept kiki from
//! recording, so no second one opens. The `ready` arrival with no
//! `pr_url` is the record that the work is still due. The thread lock
//! keeps two callers from opening two pull requests at once.
//!
//! Known limit: the push runs under the repo lock, because `jj git push`
//! writes to the repo. A slow network holds that lock for as long as the
//! push takes.

use std::path::Path;

use rusqlite::{Connection, params};
use serde_json::json;

use super::{Arrival, Next, Thread, db, event, give_back};
use crate::chain::{self, Bookmark};
use crate::failure::Failure;
use crate::operations::Context;
use crate::operations::locks::{CATCH_UP_WAIT, Held, Taken};
use crate::outside::jj;
use crate::store::Store;

/// The `meta` key that marks an arrival as one that ends in a pull
/// request. The `arrivals` table has no column for it: its `approval`
/// says who decides, and with `approval = "human"` and `--pr` the owner
/// approves first and the pull request comes after.
fn wanted_key(arrival_id: &str) -> String {
    format!("arrive_pr.{arrival_id}")
}

/// The `meta` key that holds the trunk commit at which kiki last asked
/// GitHub about the arrival's pull request.
fn asked_key(arrival_id: &str) -> String {
    format!("pr_asked.{arrival_id}")
}

/// Marks the arrival as one that ends in a pull request.
pub fn mark_wanted(tx: &rusqlite::Transaction<'_>, arrival_id: &str) -> Result<(), Failure> {
    crate::store::set_meta(tx, &wanted_key(arrival_id), "1")
}

/// Whether the arrival ends in a pull request.
pub fn wanted(conn: &Connection, arrival_id: &str) -> Result<bool, Failure> {
    Ok(crate::store::meta(conn, &wanted_key(arrival_id))?.is_some())
}

/// A condition, for SQL about a thread `t`: its open arrival was pushed
/// to GitHub. Trunk updates then wait (`07-publishing.md#pull-requests`).
pub fn pushed_condition() -> String {
    format!(
        "EXISTS (SELECT 1 FROM arrivals a WHERE a.thread_id = t.thread_id
           AND a.pushed_tip IS NOT NULL AND a.state IN ({}))",
        super::OPEN
    )
}

/// The `ready` step of a trunk arrival that ends in a pull request. Only
/// a command that names the thread, or the watcher, may push
/// (`may_push`); anyone else leaves it for them.
pub(super) fn step(
    cx: &Context<'_>,
    store: &mut Store,
    arrival: &Arrival,
    thread: &Thread,
    may_push: bool,
) -> Result<Next, Failure> {
    if !may_push {
        return Ok(Next::Stop);
    }
    // A settings file with a mistake turns pull requests off, since the
    // owner may have meant to.
    let prs = crate::config::Config::load()
        .map(|config| config.settings(Some(&thread.root)).github.prs)
        .unwrap_or(false);
    let open = arrival.pr_url.is_some() && arrival.pushed_tip.as_deref() == Some(&arrival.tip);
    if open {
        if prs {
            follow(cx, store, arrival, thread, false)?;
        }
        return Ok(Next::Stop);
    }
    if !prs {
        refuse(
            store,
            arrival,
            thread,
            "pull requests were turned off before it was pushed",
            cx.now(),
        )?;
        return Ok(Next::Stop);
    }
    publish(cx, store, arrival, thread)
}

/// What steps 1 to 3 found: what to push, and where to open the pull
/// request.
#[derive(Debug)]
pub struct Plan {
    pub bookmark: String,
    /// Where kiki's bookmark is now, when it must first move up to the tip.
    pub move_from: Option<String>,
    /// The branch that trunk is on GitHub, such as `main`, and its remote.
    pub base_branch: String,
    pub remote: String,
    pub title: String,
    pub body: String,
}

/// Steps 1 to 3, read at jj operation `op`: refuses with exit code 4 and
/// the reason if the work cannot be pushed. `kk close` runs it before it
/// proposes, and the push runs it again, since the checks take time.
pub fn plan(
    cx: &Context<'_>,
    conn: &Connection,
    thread: &Thread,
    op: &str,
    tip: &str,
    base: &str,
) -> Result<Plan, Failure> {
    let refuse = |reason: &'static str, message: String| Failure::new(4, reason, message);
    // 1. A parent that landed gave its children to trunk, so any parent
    // here has not landed. Pull requests into a parent's branch wait for a
    // probe (`15-build-sequencing.md#observations`).
    if thread.parent_id.is_some() {
        return Err(refuse(
            "pr_needs_trunk",
            format!(
                "{} has a parent thread that has not landed; only work on trunk gets a pull request",
                thread.slug
            ),
        ));
    }
    // 2. The bookmark must be kiki's, as kiki left it.
    let Some(name) = thread.bookmark.clone() else {
        return Err(refuse(
            "bookmark_gone",
            format!("{} has no bookmark to push", thread.slug),
        ));
    };
    let chain = chain::read_thread(cx, conn, &thread.root, op, &thread.thread_id)?;
    let move_from = match chain.as_ref().map(|chain| &chain.bookmark) {
        Some(Bookmark::Ours { at }) if at == tip => None,
        Some(Bookmark::Ours { at }) if below(cx, &thread.root, op, at, tip)? => Some(at.clone()),
        Some(Bookmark::Gone | Bookmark::None) | None => {
            return Err(refuse(
                "bookmark_gone",
                format!("the bookmark {name} of {} is gone", thread.slug),
            ));
        }
        Some(Bookmark::Ours { .. } | Bookmark::Moved { .. }) => {
            return Err(refuse(
                "bookmark_moved",
                format!(
                    "somebody else moved the bookmark {name} of {}, so kiki will not push it",
                    thread.slug
                ),
            ));
        }
    };
    // 3. jj will not push a revision with no description.
    let revisions = descriptions(cx, &thread.root, op, base, tip)?;
    if let Some((commit, _)) = revisions.iter().find(|(_, text)| text.trim().is_empty()) {
        return Err(refuse(
            "no_description",
            format!(
                "revision {} of {} has no description, and jj will not push it; describe it \
                 with jj describe, then close the thread again",
                chain::short(commit),
                thread.slug
            ),
        ));
    }
    let (base_branch, remote) = trunk_branch(cx, &thread.root, op)?.ok_or_else(|| {
        refuse(
            "no_trunk_branch",
            "trunk() is not a branch on a remote, so kiki cannot tell where to open the pull \
             request"
                .to_string(),
        )
    })?;
    let (title, body) = words(&revisions);
    Ok(Plan {
        bookmark: name,
        move_from,
        base_branch,
        remote,
        title,
        body,
    })
}

/// The newest jj operation of the repo, or a refusal with exit code 6
/// while jj has several, which the next jj command joins.
pub fn newest_op(store: &Store, repo_id: &str) -> Result<String, Failure> {
    let repo = crate::thread::close::repo_of(store, repo_id)?;
    let heads = jj::list_op_heads(&repo.op_heads_path)
        .map_err(|problem| Failure::outside("jj_unreadable", problem))?;
    match heads.as_slice() {
        [op] => Ok(op.clone()),
        _ => Err(Failure::new(
            6,
            "several_heads",
            "jj has several operation heads right now; try again",
        )),
    }
}

/// Steps 1 to 6 for one `ready` arrival, under the thread lock.
fn publish(
    cx: &Context<'_>,
    store: &mut Store,
    arrival: &Arrival,
    thread: &Thread,
) -> Result<Next, Failure> {
    let depth = crate::operations::depth(store, &thread.thread_id)?;
    let mut held = Held::new(&cx.locks);
    match held.thread(&thread.thread_id, depth, CATCH_UP_WAIT) {
        Ok(()) => {}
        Err(Taken::Busy) => return Ok(Next::Stop),
        Err(Taken::Failed(failure)) => return Err(failure),
    }
    // Another caller may have pushed while this one waited for the lock.
    let Some(arrival) = super::load(store, &arrival.arrival_id)? else {
        return Ok(Next::Stop);
    };
    if arrival.state != "ready" {
        return Ok(Next::Again);
    }
    if arrival.pr_url.is_some() && arrival.pushed_tip.as_deref() == Some(&arrival.tip) {
        return Ok(Next::Stop);
    }
    match held.repo(&thread.repo_id, CATCH_UP_WAIT) {
        Ok(()) => {}
        Err(Taken::Busy) => return Ok(Next::Stop),
        Err(Taken::Failed(failure)) => return Err(failure),
    }
    let op = match newest_op(store, &thread.repo_id) {
        Ok(op) => op,
        Err(_) => return Ok(Next::Stop),
    };
    let plan = match plan(cx, store.reader(), thread, &op, &arrival.tip, &arrival.base) {
        Ok(plan) => plan,
        Err(failure) if failure.code == 4 => {
            refuse(store, &arrival, thread, &failure.message, cx.now())?;
            return Ok(Next::Stop);
        }
        Err(failure) => return Err(failure),
    };
    // 4. Push. A bookmark that kiki left below the tip moves up first,
    // as catch-up would have done for an `active` thread.
    if let Some(from) = &plan.move_from {
        cx.stop("pull_request.bookmark:before");
        chain::set_bookmark(
            cx,
            &thread.root,
            &plan.bookmark,
            &arrival.tip,
            false,
            &held.fds(),
        )?;
        let now = cx.now();
        store.write(|tx| {
            tx.execute(
                "UPDATE threads SET bookmark_commit = ?1 WHERE thread_id = ?2",
                params![arrival.tip, thread.thread_id],
            )
            .map_err(db("save where the bookmark is"))?;
            event(
                tx,
                thread,
                "kiki",
                "bookmark_moved",
                "silent",
                json!({ "bookmark": plan.bookmark, "from": from, "to": arrival.tip }),
                now,
            )?;
            Ok(())
        })?;
    }
    cx.stop("pull_request.push:before");
    let pattern = format!("exact:{}", plan.bookmark);
    let pushed = cx.outside.jj.run(
        &thread.root,
        &[
            "--ignore-working-copy",
            "git",
            "push",
            "--remote",
            &plan.remote,
            "--bookmark",
            &pattern,
        ],
        &held.fds(),
    );
    if let Err(error) = pushed {
        // The branch on GitHub moved, or the push failed some other way.
        // Nothing new is on GitHub, so the thread goes back to `active`.
        let detail = match &error {
            crate::outside::OutsideError::Failed { stderr, .. } => stderr.trim().to_string(),
            other => other.to_string(),
        };
        refuse(
            store,
            &arrival,
            thread,
            &format!("jj did not push {}: {detail}", plan.bookmark),
            cx.now(),
        )?;
        return Ok(Next::Stop);
    }
    cx.stop("pull_request.push:after");
    held.release_repo();
    let now = cx.now();
    store.write(|tx| {
        tx.execute(
            "UPDATE arrivals SET pushed_tip = ?1 WHERE arrival_id = ?2",
            params![arrival.tip, arrival.arrival_id],
        )
        .map_err(db("record the push"))?;
        event(
            tx,
            thread,
            "kiki",
            "pushed",
            "silent",
            json!({
                "arrival_id": arrival.arrival_id,
                "bookmark": plan.bookmark,
                "remote": plan.remote,
                "tip": arrival.tip,
            }),
            now,
        )?;
        Ok(())
    })?;

    // 5. An open pull request from this branch is the one. This also
    // covers a reply that was lost, or a crash after `gh pr create`.
    let github = &cx.outside.github;
    let found = github
        .find_pr(&thread.root, &plan.bookmark)
        .map_err(|error| error.into_failure("gh_failed"))?
        .filter(|pr| pr.state == "OPEN");
    let (pr, opened) = match found {
        Some(pr) => (pr, false),
        None => {
            // 6. Open one, with words from the descriptions alone.
            cx.stop("pull_request.create:before");
            let pr = github
                .create_pr(
                    &thread.root,
                    &plan.bookmark,
                    &plan.base_branch,
                    &plan.title,
                    &plan.body,
                )
                .map_err(|error| error.into_failure("gh_failed"))?;
            cx.stop("pull_request.create:after");
            (pr, true)
        }
    };
    let trunk = saved_trunk(store.reader(), &thread.repo_id)?;
    let now = cx.now();
    store.write(|tx| {
        tx.execute(
            "UPDATE arrivals SET pr_url = ?1 WHERE arrival_id = ?2",
            params![pr.url, arrival.arrival_id],
        )
        .map_err(db("record the pull request"))?;
        if let Some(trunk) = &trunk {
            crate::store::set_meta(tx, &asked_key(&arrival.arrival_id), trunk)?;
        }
        event(
            tx,
            thread,
            "kiki",
            if opened { "pr_opened" } else { "pr_reused" },
            "silent",
            json!({
                "arrival_id": arrival.arrival_id,
                "number": pr.number,
                "url": pr.url,
                "tip": arrival.tip,
            }),
            now,
        )?;
        Ok(())
    })?;
    Ok(Next::Stop)
}

/// Learns whether the owner closed the pull request on GitHub without
/// merging it. If so, the thread goes back to `active` with that reason
/// (`07-publishing.md#pull-requests`). A merge is left to landing
/// detection, which also checks that trunk holds it.
///
/// Kiki asks once for each time trunk moves, as the landing lookup does,
/// or at once when `now` is set, as for `kk close` on the thread. If `gh`
/// fails, it waits for the next time trunk moves.
fn follow(
    cx: &Context<'_>,
    store: &mut Store,
    arrival: &Arrival,
    thread: &Thread,
    now: bool,
) -> Result<(), Failure> {
    let (Some(url), Some(bookmark)) = (&arrival.pr_url, &thread.bookmark) else {
        return Ok(());
    };
    let key = asked_key(&arrival.arrival_id);
    let trunk = saved_trunk(store.reader(), &thread.repo_id)?;
    if !now && crate::store::meta(store.reader(), &key)? == trunk {
        return Ok(());
    }
    if let Some(trunk) = &trunk {
        store.write(|tx| crate::store::set_meta(tx, &key, trunk))?;
    }
    let found = cx
        .outside
        .github
        .find_pr(&thread.root, bookmark)
        .map_err(|error| error.into_failure("gh_failed"))?;
    if let Some(pr) = found
        && pr.url == *url
        && pr.state == "CLOSED"
    {
        give_back(
            store,
            arrival,
            thread,
            "returned",
            &format!("its pull request {url} was closed without merging"),
            cx.now(),
        )?;
    }
    Ok(())
}

/// `kk close` on a thread whose pull request is open: asks GitHub now
/// whether it was closed without merging.
pub fn ask_now(cx: &Context<'_>, store: &mut Store, thread_id: &str) -> Result<(), Failure> {
    let (Some(arrival), Some(thread)) = (
        super::open_of(store.reader(), thread_id)?,
        super::thread(store.reader(), thread_id)?,
    ) else {
        return Ok(());
    };
    let prs = crate::config::Config::load()
        .map(|config| config.settings(Some(&thread.root)).github.prs)
        .unwrap_or(false);
    if !prs || arrival.pr_url.is_none() {
        return Ok(());
    }
    follow(cx, store, &arrival, &thread, true)
}

/// A refusal: the thread goes back to `active` with the reason, and the
/// wish to arrive is dropped. The owner, who asked for the pull request,
/// sees it as an attention event.
fn refuse(
    store: &mut Store,
    arrival: &Arrival,
    thread: &Thread,
    reason: &str,
    now: i64,
) -> Result<(), Failure> {
    give_back(store, arrival, thread, "returned", reason, now)?;
    store.write(|tx| {
        event(
            tx,
            thread,
            "kiki",
            "pr_refused",
            "loud",
            json!({ "arrival_id": arrival.arrival_id, "reason": reason }),
            now,
        )?;
        Ok(())
    })
}

/// The trunk commit that catch-up last saved for the repo.
fn saved_trunk(conn: &Connection, repo_id: &str) -> Result<Option<String>, Failure> {
    use rusqlite::OptionalExtension;
    Ok(conn
        .query_row(
            "SELECT trunk FROM jj_seen WHERE repo_id = ?1",
            [repo_id],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()
        .map_err(db("read trunk"))?
        .flatten())
}

/// Whether `at` is below `tip`, so moving the bookmark there goes forward.
fn below(cx: &Context<'_>, root: &Path, op: &str, at: &str, tip: &str) -> Result<bool, Failure> {
    Ok(
        !crate::update::commits_at(cx, root, Some(op), &format!("present({at}) & ::{tip}"))?
            .is_empty(),
    )
}

/// Each revision from just above `base` up to `tip`, oldest first, as
/// `(commit, description)`.
fn descriptions(
    cx: &Context<'_>,
    root: &Path,
    op: &str,
    base: &str,
    tip: &str,
) -> Result<Vec<(String, String)>, Failure> {
    let out = crate::update::read_op(
        cx,
        root,
        Some(op),
        &[
            "log",
            "--no-graph",
            "--reversed",
            "-r",
            &format!("{base}..{tip}"),
            "-T",
            r#"commit_id ++ "\x1f" ++ description ++ "\x1e""#,
        ],
    )?;
    Ok(out
        .split('\x1e')
        .filter_map(|entry| entry.split_once('\x1f'))
        .map(|(commit, text)| (commit.trim().to_string(), text.to_string()))
        .collect())
}

/// The branch and remote that trunk is, such as `main` on `origin`.
/// jj's own record of the colocated Git repo, `git`, is not a remote.
fn trunk_branch(
    cx: &Context<'_>,
    root: &Path,
    op: &str,
) -> Result<Option<(String, String)>, Failure> {
    let out = crate::update::read_op(
        cx,
        root,
        Some(op),
        &[
            "log",
            "--no-graph",
            "-r",
            "trunk()",
            "-T",
            r#"remote_bookmarks.filter(|b| b.remote() != "git").map(|b| b.name() ++ "\x1f" ++ b.remote()).join("\n") ++ "\n""#,
        ],
    )?;
    Ok(out
        .lines()
        .find_map(|line| line.split_once('\x1f'))
        .map(|(name, remote)| (name.to_string(), remote.to_string())))
}

/// The title and body of a new pull request, from the descriptions alone
/// (`02-invariants.md#your-words-are-yours`). The title is the first line
/// of the oldest description, and the body is every description, oldest
/// first, with a blank line between them.
fn words(revisions: &[(String, String)]) -> (String, String) {
    let title = revisions
        .first()
        .and_then(|(_, text)| text.lines().next())
        .unwrap_or_default()
        .trim()
        .to_string();
    let body = revisions
        .iter()
        .map(|(_, text)| text.trim())
        .collect::<Vec<_>>()
        .join("\n\n");
    (title, body)
}
