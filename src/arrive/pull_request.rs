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
//! the wish to arrive. A push that fails for another reason, such as no
//! network, keeps the arrival `ready`, so a later caller pushes again; the
//! command says so with exit code 5. The thread stays `proposed` while its
//! pull request is open, and trunk updates wait, so reviewers see a branch
//! that holds still ([`crate::catchup::behind`]). Landing detection
//! notices the merge ([`super::landing`]).
//!
//! **The journal.** Steps 2 and 4 change jj and GitHub, so they are one
//! operation in the journal ([`PUSH_FOR_PR`]): `move_bookmark`, then
//! `push`. It is undone until the push is done. After a crash, catch-up
//! checks whether the branch on the remote is at the tip, and if so
//! records the push (`pushed_tip`) without pushing again, so trunk updates
//! never move a branch that reviewers already see. Steps 5 and 6 only ask
//! GitHub, or open a pull request that step 5 finds again after a crash,
//! like asking a shop twice whether your order arrived. So they stay out
//! of the journal: the `ready` arrival with a `pushed_tip` and no `pr_url`
//! is the record that they are still due. The thread lock keeps two
//! callers from opening two pull requests at once.
//!
//! The push itself holds no repo lock, since a slow network could hold
//! it for long, and the repo lock covers only short runs of jj
//! (`13-architecture/crates.md#locks`). jj keeps a push and another jj
//! command apart by itself, and kiki joins any operation heads they leave.

use std::os::fd::RawFd;
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};

use super::{Arrival, Next, Thread, db, event, give_back};
use crate::chain::{self, Bookmark};
use crate::failure::Failure;
use crate::operations::locks::{CATCH_UP_WAIT, Held, Taken};
use crate::operations::{Context, OperationKind, OperationRow, Outcome, Point, Step};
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
    // 4. Push, in the journal, unless this tip was pushed already and
    // only the pull request is still due. A bookmark that kiki left below
    // the tip moves up first, as catch-up would have done for an `active`
    // thread.
    held.release_repo();
    if arrival.pushed_tip.as_deref() != Some(arrival.tip.as_str()) {
        let plan_json = json!({
            "what": WHAT,
            "arrival_id": arrival.arrival_id,
            "tip": arrival.tip,
            "bookmark": plan.bookmark,
            "move_from": plan.move_from,
            "remote": plan.remote,
        });
        let now = cx.now();
        let operation_id = store.write(|tx| {
            crate::operations::begin(
                tx,
                &PUSH_FOR_PR,
                &thread.repo_id,
                &thread.thread_id,
                "kiki",
                &plan_json,
                now,
            )
        })?;
        let outcome = crate::operations::drive(
            cx,
            store,
            &operation_id,
            &mut held,
            crate::operations::Mode::Live,
        )?;
        match outcome {
            Outcome::Done => {}
            Outcome::Undone => {
                let error = operation_error(store, &operation_id)?;
                return Err(Failure::outside(
                    "push_failed",
                    format!(
                        "jj could not push {}, so it waits to be pushed again: {error}",
                        plan.bookmark
                    ),
                ));
            }
            Outcome::Failed(failure) => return Err(failure),
            Outcome::Busy | Outcome::Waiting => return Ok(Next::Stop),
            Outcome::Stuck => {
                return Err(Failure::failed(
                    "operation_stuck",
                    format!("the push of {} is stuck; see kk repair", plan.bookmark),
                ));
            }
        }
    }
    let Some(arrival) = super::load(store, &arrival.arrival_id)? else {
        return Ok(Next::Stop);
    };
    // The remote refused the push: the finish sent the thread back.
    if arrival.state != "ready" || arrival.pushed_tip.as_deref() != Some(arrival.tip.as_str()) {
        return Ok(Next::Stop);
    }

    // 5. An open pull request from this branch is the one. This also
    // covers a reply that was lost, or a crash after `gh pr create`.
    let github = &cx.outside.github;
    let found = github
        .find_pr(&thread.root, &plan.bookmark)
        .map_err(gh_failed)?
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
                .map_err(gh_failed)?;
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
        .map_err(gh_failed)?;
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

/// The push for a pull request, as one operation of the journal: step 2's
/// bookmark move and step 4's push. The book's list of operation kinds
/// calls it `arrive`, as it calls a fold; its plan says
/// `"what": "pull_request"` ([`crate::operations::kind_of`]).
pub struct PushForPr;

pub static PUSH_FOR_PR: PushForPr = PushForPr;

/// What the plan of a [`PUSH_FOR_PR`] operation says it is.
pub const WHAT: &str = "pull_request";

const PUSH_STEPS: &[&str] = &["move_bookmark", "push"];

impl OperationKind for PushForPr {
    fn name(&self) -> &'static str {
        "arrive"
    }

    fn steps(&self) -> &'static [&'static str] {
        PUSH_STEPS
    }

    /// Undone until the push is done: before then nothing new is on the
    /// remote, and the arrival stays `ready` for the next try.
    fn point(&self) -> Point {
        Point::StepDone("push")
    }

    fn step(&self, name: &str) -> Option<&'static dyn Step> {
        match name {
            "move_bookmark" => Some(&MoveBookmark),
            "push" => Some(&Push),
            _ => None,
        }
    }

    /// Records the push, or, if the remote refused it, sends the thread
    /// back to `active` with the reason.
    fn finish(&self, tx: &Transaction<'_>, op: &OperationRow, now: i64) -> Result<(), Failure> {
        let Some(thread) = super::thread(tx, &op.thread_id)? else {
            return Ok(());
        };
        let arrival_id = plan_text(&op.plan, "arrival_id")?;
        let tip = plan_text(&op.plan, "tip")?;
        let bookmark = plan_text(&op.plan, "bookmark")?;
        let pushed = step_result(tx, &op.operation_id, "push")?;
        if let Some(reason) = pushed["refused"].as_str() {
            let reason = format!("jj did not push {bookmark}: {reason}");
            let changed = super::give_back_in(
                tx,
                &arrival_id,
                "ready",
                &tip,
                &thread,
                "returned",
                &reason,
                now,
            )?;
            if changed {
                event(
                    tx,
                    &thread,
                    "kiki",
                    "pr_refused",
                    "loud",
                    json!({ "arrival_id": arrival_id, "reason": reason }),
                    now,
                )?;
            }
            return Ok(());
        }
        if let Some(from) = op.plan["move_from"].as_str() {
            tx.execute(
                "UPDATE threads SET bookmark_commit = ?1 WHERE thread_id = ?2",
                params![tip, op.thread_id],
            )
            .map_err(db("save where the bookmark is"))?;
            event(
                tx,
                &thread,
                "kiki",
                "bookmark_moved",
                "silent",
                json!({ "bookmark": bookmark, "from": from, "to": tip }),
                now,
            )?;
        }
        tx.execute(
            "UPDATE arrivals SET pushed_tip = ?1 WHERE arrival_id = ?2",
            params![tip, arrival_id],
        )
        .map_err(db("record the push"))?;
        event(
            tx,
            &thread,
            "kiki",
            "pushed",
            "silent",
            json!({
                "arrival_id": arrival_id,
                "bookmark": bookmark,
                "remote": op.plan["remote"],
                "tip": tip,
            }),
            now,
        )?;
        Ok(())
    }

    /// Nothing reached the remote. The arrival stays `ready`, so the next
    /// caller that may push tries again; the event says why this one did
    /// not.
    fn undone(&self, tx: &Transaction<'_>, op: &OperationRow, now: i64) -> Result<(), Failure> {
        let Some(thread) = super::thread(tx, &op.thread_id)? else {
            return Ok(());
        };
        let error: Option<String> = tx
            .query_row(
                "SELECT error FROM operations WHERE operation_id = ?1",
                [&op.operation_id],
                |row| row.get(0),
            )
            .map_err(db("read the operation's error"))?;
        event(
            tx,
            &thread,
            "kiki",
            "push_failed",
            "silent",
            json!({ "arrival_id": op.plan["arrival_id"], "error": error }),
            now,
        )?;
        Ok(())
    }
}

/// Moves kiki's bookmark up to the tip, if it was below. Undone by moving
/// it back, so the bookmark stays where the row says kiki put it.
struct MoveBookmark;

impl Step for MoveBookmark {
    fn run(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        before: &Value,
        locks: &[RawFd],
    ) -> Result<Value, Failure> {
        if let Some(done) = self.check(cx, op, before)? {
            return Ok(done);
        }
        let (bookmark, tip) = (
            plan_text(&op.plan, "bookmark")?,
            plan_text(&op.plan, "tip")?,
        );
        chain::set_bookmark(cx, &op.root_path, &bookmark, &tip, false, locks)?;
        Ok(json!({ "moved": true }))
    }

    /// Done if the bookmark is at the tip, or never had to move.
    fn check(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
    ) -> Result<Option<Value>, Failure> {
        if op.plan["move_from"].is_null() {
            return Ok(Some(json!({ "moved": false })));
        }
        let at = bookmark_at(cx, &op.root_path, &plan_text(&op.plan, "bookmark")?, None)?;
        Ok(
            (at.as_deref() == Some(plan_text(&op.plan, "tip")?.as_str()))
                .then(|| json!({ "moved": true })),
        )
    }

    fn undo(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
        locks: &[RawFd],
    ) -> Result<(), Failure> {
        let Some(from) = op.plan["move_from"].as_str() else {
            return Ok(());
        };
        let bookmark = plan_text(&op.plan, "bookmark")?;
        let at = bookmark_at(cx, &op.root_path, &bookmark, None)?;
        if at.as_deref() == Some(plan_text(&op.plan, "tip")?.as_str()) {
            chain::set_bookmark(cx, &op.root_path, &bookmark, from, true, locks)?;
        }
        Ok(())
    }
}

/// Pushes the bookmark. If the branch on the remote moved, or the remote
/// rejected the push, jj refuses: that is an answer, saved as `refused`,
/// and the finish sends the thread back. Any other failure, such as no
/// network, is an error, and the operation is undone.
struct Push;

impl Step for Push {
    /// A push can take as long as the network does, and jj keeps it
    /// apart from other jj commands by itself.
    fn needs_repo_lock(&self) -> bool {
        false
    }

    fn run(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        before: &Value,
        locks: &[RawFd],
    ) -> Result<Value, Failure> {
        if let Some(done) = self.check(cx, op, before)? {
            return Ok(done);
        }
        let (bookmark, remote) = (
            plan_text(&op.plan, "bookmark")?,
            plan_text(&op.plan, "remote")?,
        );
        let pattern = format!("exact:{bookmark}");
        let pushed = cx.outside.jj.run(
            &op.root_path,
            &[
                "--ignore-working-copy",
                "git",
                "push",
                "--remote",
                &remote,
                "--bookmark",
                &pattern,
            ],
            locks,
        );
        match pushed {
            Ok(_) => Ok(json!({ "pushed": true })),
            Err(crate::outside::OutsideError::Failed { stderr, .. }) if refused(&stderr) => {
                Ok(json!({ "refused": stderr.trim() }))
            }
            Err(error) => Err(error.into_failure("push_failed")),
        }
    }

    /// Done if the branch on the remote is at the tip, as jj last saw it.
    fn check(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
    ) -> Result<Option<Value>, Failure> {
        let (bookmark, remote) = (
            plan_text(&op.plan, "bookmark")?,
            plan_text(&op.plan, "remote")?,
        );
        let at = bookmark_at(cx, &op.root_path, &bookmark, Some(&remote))?;
        Ok(
            (at.as_deref() == Some(plan_text(&op.plan, "tip")?.as_str()))
                .then(|| json!({ "pushed": true })),
        )
    }

    /// A push cannot be taken back, and kiki never deletes a branch on a
    /// remote. Before the point, nothing was pushed, so there is nothing
    /// to undo.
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

/// Whether jj's words say that the remote refused the push, as when its
/// branch moved since the last fetch, rather than that it could not be
/// reached.
fn refused(stderr: &str) -> bool {
    stderr.contains("unexpectedly moved") || stderr.contains("rejected")
}

/// Where a bookmark is, locally or on `remote`, as jj sees it now.
fn bookmark_at(
    cx: &Context<'_>,
    root: &Path,
    bookmark: &str,
    remote: Option<&str>,
) -> Result<Option<String>, Failure> {
    let revset = match remote {
        Some(remote) => format!(
            "remote_bookmarks(exact:{}, exact:{})",
            chain::quote(bookmark),
            chain::quote(remote)
        ),
        None => format!("bookmarks(exact:{})", chain::quote(bookmark)),
    };
    Ok(crate::update::commits(cx, root, &revset)?
        .into_iter()
        .next())
}

fn plan_text(plan: &Value, key: &str) -> Result<String, Failure> {
    plan[key]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| Failure::failed("bad_plan", format!("the push's plan has no {key}")))
}

/// The saved result of one step of an operation.
fn step_result(conn: &Connection, operation_id: &str, step: &str) -> Result<Value, Failure> {
    let text: Option<String> = conn
        .query_row(
            "SELECT result FROM operation_steps WHERE operation_id = ?1 AND kind = ?2",
            params![operation_id, step],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("read a step's result"))?
        .flatten();
    Ok(text
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null))
}

fn operation_error(store: &Store, operation_id: &str) -> Result<String, Failure> {
    let error: Option<String> = store
        .reader()
        .query_row(
            "SELECT error FROM operations WHERE operation_id = ?1",
            [operation_id],
            |row| row.get(0),
        )
        .map_err(db("read the operation's error"))?;
    Ok(error.unwrap_or_else(|| "an unknown error".to_string()))
}

/// `gh` that is missing, signed out, or not answering is an outside tool
/// that failed, exit code 5 (`09-commands.md#exit-codes`), whatever code
/// `gh` itself ended with.
fn gh_failed(error: crate::outside::OutsideError) -> Failure {
    Failure::outside("gh_failed", error.to_string())
}
