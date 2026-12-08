//! Landing detection: noticing that trunk already holds a thread's
//! finished work, by reading jj alone. See
//! `docs/reference/book/07-publishing.md#noticing-a-landing` and
//! `docs/reference/book/09-commands.md#kk-landed`.
//!
//! You land work yourself, with jj or on GitHub. Kiki never reads commit
//! messages to guess (`02-invariants.md`). A squash merge makes one new
//! commit, so the thread's own commits never reach trunk. So kiki also
//! looks for their content. Before any trunk update, for each thread with
//! unlanded finished work, it tries these in order:
//!
//! 1. **Ancestor.** A finished revision is already in trunk, as after a
//!    merge or a fast-forward.
//! 2. **Merge test.** For each new trunk commit, oldest first, kiki makes a
//!    throwaway merge of a finished revision into it. Like holding a
//!    stencil over a finished drawing, no difference and no conflict means
//!    the commit already holds the work.
//! 3. **GitHub lookup.** Only for a thread whose bookmark was pushed, kiki
//!    asks `gh` once for its merged pull requests ([`github_lookup`]). One
//!    counts if its head commit is exactly a finished revision and its merge
//!    commit is in the fetched trunk. This is the one network call that is
//!    on by default (`02-invariants.md#nothing-leaves-the-machine-unless-you-turn-it-on`).
//!    It only reads, and `[github] lookup = false` turns it off.
//! 4. **You say so**, with `kk close --landed` ([`landed`]).
//!
//! Each finished revision is tried, newest first, so a thread whose `r2`
//! landed while its agent finished `r3` is still noticed. A revision with
//! no change over the base never counts, since it would match anything.
//!
//! `threads.landing_seen` is the last trunk commit tested against the
//! thread's tip, so a crash skips no commit. A new tip clears it
//! ([`crate::chain`]). Until it reaches trunk, the thread's trunk update
//! waits ([`crate::catchup::behind`]), because moving a thread onto its own
//! squash would empty its revisions.
//!
//! Each merge test is a temporary commit, made and abandoned under the
//! repo lock, and recorded in the operations journal as [`LANDING_TEST`].
//! It runs with `--ignore-working-copy`, so no folder changes.
//!
//! A thread that already sits on trunk's newest commit has nothing new to
//! test, so most catch-ups run no test at all.
//!
//! **Skipping a commit that cannot matter.** A merge test costs a few jj
//! runs, and most new trunk commits touch other files. Say trunk is a line
//! `from`, X1, X2, and revision `r` changed the files F since the base.
//! The merge of `r` into X2 differs from its merge into X1 only in files
//! that X2 itself changed. So if X2 changed none of F, it gives the same
//! answer as X1, which already said no. Like a spelling check that only
//! rereads the pages you edited, kiki then skips X2. That holds only when
//! each commit has one parent, the line starts right at `from`, and the
//! base is at or below `from`, so every merge has the same base. Otherwise
//! every commit is tested ([`skips_allowed`]).
//!
//! A landing is saved only under the thread's lock, and only if no
//! action that names the thread is under way. An update that read the
//! thread's base before a landing changed it compares the base again when
//! it begins ([`crate::update`]), so it never moves a thread onto its own
//! squash.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::os::fd::RawFd;
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};

use crate::catchup::Repo;
use crate::chain::{Chain, Chains, quote, short};
use crate::failure::Failure;
use crate::operations::locks::{CATCH_UP_WAIT, COMMAND_WAIT, Held, Taken};
use crate::operations::{self, Context, Mode, OperationKind, OperationRow, Outcome, Point, Step};
use crate::store::{Event, Store, new_id, record_event};

/// The merge test, as one operation of the journal.
///
/// The book's list of operation kinds has no name for it
/// (`13-architecture/schema.md#operations`), so it is saved as a `check`:
/// it checks whether trunk holds the work, and like a check it changes no
/// folder, so it never stands in the way of an update. Its plan says
/// `"what": "landing_test"`.
pub struct LandingTest;

pub static LANDING_TEST: LandingTest = LandingTest;

const STEPS: &[&str] = &["merge", "abandon"];

/// The start of the description of each temporary merge commit. The
/// operation id follows, so a later caller finds exactly its own commit.
/// Kiki reads this description only to find its own commit, never to
/// guess a landing.
const MARK: &str = "kiki landing test";

impl OperationKind for LandingTest {
    fn name(&self) -> &'static str {
        "check"
    }

    fn steps(&self) -> &'static [&'static str] {
        STEPS
    }

    /// Until the temporary commit is gone, an interrupted test is undone:
    /// the commit is abandoned, and the next look tests again.
    fn point(&self) -> Point {
        Point::StepDone("abandon")
    }

    fn step(&self, name: &str) -> Option<&'static dyn Step> {
        match name {
            "merge" => Some(&Merge),
            "abandon" => Some(&Abandon),
            _ => None,
        }
    }

    /// It touches no folder, but the tested thread's lock keeps two
    /// callers from running one test at once.
    fn threads(&self, op: &OperationRow) -> Vec<String> {
        vec![op.thread_id.clone()]
    }

    /// The answer stays in the `merge` step's result, where the caller
    /// reads it.
    fn finish(&self, _tx: &Transaction<'_>, _op: &OperationRow, _now: i64) -> Result<(), Failure> {
        Ok(())
    }

    fn undone(&self, _tx: &Transaction<'_>, _op: &OperationRow, _now: i64) -> Result<(), Failure> {
        Ok(())
    }
}

/// Makes the merge of the revision into the trunk commit, and reads
/// whether it equals the trunk commit with no conflict. Already done if
/// the commit exists.
struct Merge;

impl Step for Merge {
    fn run(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
        locks: &[RawFd],
    ) -> Result<Value, Failure> {
        if let Some(done) = self.check(cx, op, &Value::Null)? {
            return Ok(done);
        }
        let (commit, revision) = (text(&op.plan, "commit")?, text(&op.plan, "revision")?);
        crate::update::write(
            cx,
            &op.root_path,
            &[
                "--ignore-working-copy",
                "new",
                "--no-edit",
                "-m",
                &description(op),
                &commit,
                &revision,
            ],
            locks,
        )?;
        self.check(cx, op, &Value::Null)?.ok_or_else(|| {
            Failure::failed(
                "jj_unexpected",
                "jj made no temporary merge commit for the landing test",
            )
        })
    }

    fn check(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
    ) -> Result<Option<Value>, Failure> {
        let found = test_commits(cx, op)?;
        let Some(merge) = found.first() else {
            return Ok(None);
        };
        let commit = text(&op.plan, "commit")?;
        let conflict = crate::update::read(
            cx,
            &op.root_path,
            &["log", "--no-graph", "-r", merge, "-T", "conflict"],
        )?;
        let differs = !crate::update::diff_paths(cx, &op.root_path, &commit, merge)?.is_empty();
        Ok(Some(json!({
            "merge": merge,
            "held": conflict.trim() == "false" && !differs,
        })))
    }

    fn undo(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
        locks: &[RawFd],
    ) -> Result<(), Failure> {
        abandon(cx, op, locks)
    }
}

/// Abandons the temporary commit. Already done if no visible commit has
/// its description.
struct Abandon;

impl Step for Abandon {
    fn run(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
        locks: &[RawFd],
    ) -> Result<Value, Failure> {
        abandon(cx, op, locks)?;
        Ok(json!({ "abandoned": true }))
    }

    fn check(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
    ) -> Result<Option<Value>, Failure> {
        Ok(test_commits(cx, op)?
            .is_empty()
            .then(|| json!({ "abandoned": true })))
    }

    fn undo(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        _before: &Value,
        locks: &[RawFd],
    ) -> Result<(), Failure> {
        abandon(cx, op, locks)
    }
}

fn description(op: &OperationRow) -> String {
    format!("{MARK} {}", op.operation_id)
}

/// The visible commits that this operation made: at most one, unless jj
/// was interrupted and run again. Only children of both the trunk commit
/// and the revision are read, so jj never searches all of history.
fn test_commits(cx: &Context<'_>, op: &OperationRow) -> Result<Vec<String>, Failure> {
    let (commit, revision) = (text(&op.plan, "commit")?, text(&op.plan, "revision")?);
    if !is_id(&commit) || !is_id(&revision) {
        return Err(Failure::failed(
            "bad_plan",
            "the landing test's plan names no commit ids",
        ));
    }
    crate::update::commits(
        cx,
        &op.root_path,
        &format!(
            "present({commit})+ & present({revision})+ & description(substring:{})",
            quote(&description(op))
        ),
    )
}

fn abandon(cx: &Context<'_>, op: &OperationRow, locks: &[RawFd]) -> Result<(), Failure> {
    let found = test_commits(cx, op)?;
    if found.is_empty() {
        return Ok(());
    }
    let mut args = vec!["--ignore-working-copy", "abandon"];
    args.extend(found.iter().map(String::as_str));
    crate::update::write(cx, &op.root_path, &args, locks)?;
    Ok(())
}

fn text(value: &Value, key: &str) -> Result<String, Failure> {
    value[key]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| Failure::failed("bad_plan", format!("the landing test's plan has no {key}")))
}

/// A thread whose finished work may have landed, as its row says.
#[derive(Debug, Clone)]
struct Candidate {
    thread_id: String,
    lifecycle: String,
    synced_base: String,
    tip_commit: Option<String>,
    landing_seen: Option<String>,
    bookmark: Option<String>,
    /// Whether the saved row says the chain is diverged.
    diverged: bool,
}

/// The threads of a repo that landing detection should look at, before
/// knowing whether they have finished work: open or kept, not yet checked against `trunk`, with no update or other action under
/// way, and whose parent, if any, landed already. A parent that closed
/// without landing never brought its work to trunk, so the child's work,
/// which sits on it, cannot have landed alone; if both landed in one
/// squash, the parent is tested first and found. A thread with
/// nothing tested yet starts from its base, so one that sits on trunk's
/// newest commit has nothing to test.
///
/// A diverged thread is skipped by [`look`], which reads the chain jj has
/// now. The saved `diverged` column is not used here: it is saved after
/// this look, so it can still say "diverged" for a chain that is straight
/// again.
const CANDIDATES: &str = "SELECT t.thread_id, t.lifecycle, t.synced_base, t.tip_commit,
       t.landing_seen, t.bookmark, t.diverged IS NOT NULL
     FROM threads t LEFT JOIN threads p ON p.thread_id = t.parent_id
     WHERE t.repo_id = ?1
       AND (t.lifecycle IN ('active','proposed')
            OR (t.lifecycle = 'closed' AND t.arrived_how IS NULL
                AND t.tip_commit IS NOT NULL))
       AND COALESCE(t.landing_seen, t.synced_base) IS NOT ?2
       AND (t.parent_id IS NULL OR p.arrived_how = 'landed')
       AND NOT EXISTS (SELECT 1 FROM base_updates u WHERE u.thread_id = t.thread_id
                       AND u.state IN ('updating','recovery'))
       AND NOT EXISTS (SELECT 1 FROM operations o WHERE o.thread_id = t.thread_id
                       AND o.kind <> 'check' AND o.state IN ('running','undoing','stuck'))
     ORDER BY t.created_at, t.thread_id";

fn candidates(conn: &Connection, repo_id: &str, trunk: &str) -> Result<Vec<Candidate>, Failure> {
    let mut statement = conn
        .prepare(CANDIDATES)
        .map_err(db("list the threads to test for a landing"))?;
    let rows: Vec<Candidate> = statement
        .query_map(params![repo_id, trunk], |row| {
            Ok(Candidate {
                thread_id: row.get(0)?,
                lifecycle: row.get(1)?,
                synced_base: row.get(2)?,
                tip_commit: row.get(3)?,
                landing_seen: row.get(4)?,
                bookmark: row.get(5)?,
                diverged: row.get(6)?,
            })
        })
        .map_err(db("list the threads to test for a landing"))?
        .collect::<Result<_, _>>()
        .map_err(db("list the threads to test for a landing"))?;
    Ok(rows)
}

/// Which threads a catch-up runs landing tests for.
///
/// A hook looks at jj for its own thread only, and never blocks
/// (`13-architecture/op-log-watcher.md`). So a hook tests only its own
/// thread and the parents below it, whose landing its trunk update waits
/// for, and skips the GitHub lookup, which goes over the network. A quick
/// reread tests nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Testing<'a> {
    /// Every thread, with the GitHub lookup: commands and the watcher.
    All,
    /// These threads only, with no GitHub lookup: a hook's thread and its
    /// parents.
    Own(&'a [String]),
    /// No thread.
    None,
}

impl Testing<'_> {
    fn covers(&self, thread_id: &str) -> bool {
        match self {
            Testing::All => true,
            Testing::Own(own) => own.iter().any(|id| id == thread_id),
            Testing::None => false,
        }
    }
}

/// Whether some thread of the repo still waits for its landing test
/// against `trunk`, by its row alone. Catch-up then reads jj even if its
/// heads did not move, as after a test that another `kk` was in the way of.
///
/// A thread whose landing test is stuck does not count. Its test waits
/// for `kk repair`, so reading jj again on every catch-up until then would
/// find nothing new. Its trunk update still waits for the test
/// ([`waiting_for_test`]).
pub fn pending_any(
    conn: &Connection,
    repo_id: &str,
    trunk: Option<&str>,
    testing: Testing<'_>,
) -> Result<bool, Failure> {
    let Some(trunk) = trunk else {
        return Ok(false);
    };
    for found in candidates(conn, repo_id, trunk)? {
        // A thread saved as diverged waits until jj's heads move, as
        // only a change in jj can make its chain straight again.
        if found.tip_commit.is_none()
            || found.diverged
            || !is_id(&found.synced_base)
            || !testing.covers(&found.thread_id)
        {
            continue;
        }
        let stuck: bool = conn
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM operations WHERE thread_id = ?1
                   AND kind = 'check' AND state = 'stuck')",
                [&found.thread_id],
                |row| row.get(0),
            )
            .map_err(db("look for a stuck landing test"))?;
        if !stuck {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The root threads whose trunk update must wait for their landing test:
/// those with finished work, in the saved row or in the chain just read,
/// that are not yet tested against `trunk`.
pub(crate) fn waiting_for_test(
    conn: &Connection,
    repo_id: &str,
    trunk: Option<&str>,
    chains: &Chains,
) -> Result<HashSet<String>, Failure> {
    let Some(trunk) = trunk else {
        return Ok(HashSet::new());
    };
    Ok(candidates(conn, repo_id, trunk)?
        .into_iter()
        .filter(|found| match chains.get(&found.thread_id) {
            Some(chain) => {
                chain.diverged.is_none() && (found.tip_commit.is_some() || chain.tip.is_some())
            }
            None => !found.diverged && found.tip_commit.is_some(),
        })
        .map(|found| found.thread_id)
        .collect())
}

/// Each landed revision of the repo's threads, and the trunk commit that
/// holds it. A thread that sits on one of them sits, in effect, on that
/// trunk commit, so it moves onto trunk from there
/// ([`crate::catchup::behind`]).
pub(crate) fn landed_bases(
    conn: &Connection,
    repo_id: &str,
) -> Result<HashMap<String, String>, Failure> {
    let mut statement = conn
        .prepare(
            "SELECT a.tip, a.landed_commit FROM arrivals a
             JOIN threads t ON t.thread_id = a.thread_id
             WHERE t.repo_id = ?1 AND a.state = 'arrived' AND a.landed_commit IS NOT NULL",
        )
        .map_err(db("list the landed revisions"))?;
    let rows = statement
        .query_map([repo_id], |row| Ok((row.get(0)?, row.get(1)?)))
        .map_err(db("list the landed revisions"))?
        .collect::<Result<_, _>>()
        .map_err(db("list the landed revisions"))?;
    Ok(rows)
}

/// One finished revision that may have landed.
#[derive(Debug, Clone)]
struct Revision {
    commit: String,
    change: String,
    /// The paths it changed since the base.
    files: BTreeSet<String>,
}

/// One new trunk commit, oldest first.
#[derive(Debug, Clone)]
struct TrunkCommit {
    commit: String,
    parents: Vec<String>,
    /// The paths it changed, compared with its parents.
    files: BTreeSet<String>,
}

/// How one thread's test went.
enum Tested {
    /// The landing was saved.
    Landed,
    /// Nothing landed, and the thread is tested up to trunk. `merged` says
    /// whether a merge test ran, which made new jj operations.
    Clean { merged: bool },
    /// Its chain has a new tip that is not saved yet, so it is tested
    /// after the save (see [`test_thread`]).
    TipMoved,
    /// Another `kk` held a lock, or the thread changed while it was read.
    /// The thread waits for the next look.
    Later,
}

/// What [`look`] did, and what catch-up should do next.
#[derive(Debug, Default)]
pub(crate) struct Looked {
    /// A landing was saved or jj changed, so jj is read again before the
    /// chains are saved.
    pub read_again: bool,
    /// Some thread waits for its new tip to be saved; look again after the
    /// save.
    pub after_save: bool,
}

/// Catch-up's part: tests each thread that waits for it, parents first,
/// and saves what landed. `head` is the jj operation that `chains` and
/// `trunk` were read at.
///
/// It also brings a landed thread back to `active` when new work appears
/// in it (`03-threads.md#lifecycle`). `testing` says which threads it
/// tests ([`Testing`]).
#[allow(clippy::too_many_arguments)]
pub(crate) fn look(
    cx: &Context<'_>,
    store: &mut Store,
    repo: &Repo,
    head: &str,
    trunk: Option<&str>,
    chains: &Chains,
    testing: Testing<'_>,
    warnings: &mut Vec<String>,
) -> Result<Looked, Failure> {
    let mut looked = Looked::default();
    new_work_after_landing(cx, store, &repo.repo_id, chains)?;
    let Some(trunk) = trunk else {
        return Ok(looked);
    };
    if testing == Testing::None {
        return Ok(looked);
    }
    let lookup = testing == Testing::All && lookup_allowed(&repo.root_path);
    // Each thread is tested once for each state of its row. A landing
    // changes the row: a child is due once its parent has landed, and a
    // thread with newer work is tested again from the landed commit. A few
    // passes cover any real stack.
    let mut tried: HashSet<(String, String, Option<String>)> = HashSet::new();
    for _ in 0..8 {
        let mut ordered = Vec::new();
        for candidate in candidates(store.reader(), &repo.repo_id, trunk)? {
            if !testing.covers(&candidate.thread_id) {
                continue;
            }
            let key = (
                candidate.thread_id.clone(),
                candidate.synced_base.clone(),
                candidate.landing_seen.clone(),
            );
            if tried.insert(key) {
                ordered.push((operations::depth(store, &candidate.thread_id)?, candidate));
            }
        }
        if ordered.is_empty() {
            break;
        }
        ordered.sort_by_key(|(depth, _)| *depth);
        for (_, candidate) in ordered {
            let chain = chains.get(&candidate.thread_id);
            if chain.is_some_and(|chain| chain.diverged.is_some()) {
                continue;
            }
            let tested = test_thread(
                cx, store, repo, head, trunk, &candidate, chain, lookup, warnings,
            );
            match tested {
                Ok(Tested::Landed | Tested::Clean { merged: true }) => looked.read_again = true,
                Ok(Tested::TipMoved) => looked.after_save = true,
                Ok(Tested::Clean { merged: false } | Tested::Later) => {}
                Err(failure) => warnings.push(format!(
                    "could not test thread {} for a landing: {}",
                    candidate.thread_id, failure.message
                )),
            }
        }
    }
    Ok(looked)
}

/// Tests one thread against the new trunk commits, and saves the answer.
/// `lookup` says whether the settings allow the GitHub lookup.
#[allow(clippy::too_many_arguments)]
fn test_thread(
    cx: &Context<'_>,
    store: &mut Store,
    repo: &Repo,
    head: &str,
    trunk: &str,
    candidate: &Candidate,
    chain: Option<&Chain>,
    lookup: bool,
    warnings: &mut Vec<String>,
) -> Result<Tested, Failure> {
    let root = &repo.root_path;
    let base = &candidate.synced_base;
    let chain_tip = chain.and_then(|chain| chain.tip.clone());
    let tips: Vec<&String> = candidate
        .tip_commit
        .iter()
        .chain(chain_tip.iter())
        .collect();
    // A new tip that the save has not written yet would clear what this
    // test saves (`landing_seen`), so the test waits for the save. Its
    // revisions were never tested against the commits before it, so it
    // starts again from the base then.
    if chain_tip.is_some() && chain_tip != candidate.tip_commit {
        return Ok(Tested::TipMoved);
    }
    if tips.is_empty() || !is_id(base) {
        return Ok(Tested::Later);
    }
    let mut seen = candidate.landing_seen.clone();
    let mut merged = false;
    let mark = |store: &mut Store, seen: &mut Option<String>, at: &str| -> Result<bool, Failure> {
        let saved = mark_seen(store, candidate, seen.as_deref(), at)?;
        if saved {
            *seen = Some(at.to_string());
        }
        Ok(saved)
    };
    let from = match seen.as_deref() {
        Some(seen) if in_trunk(cx, root, head, seen)? => seen.to_string(),
        _ => match below_landing(cx, store.reader(), root, head, &repo.repo_id, base)? {
            Some(below) => below,
            None => base.clone(),
        },
    };
    let new = new_trunk_commits(cx, root, head, &from)?;
    let revisions = if new.is_empty() {
        Vec::new()
    } else {
        finished_revisions(cx, root, head, base, &tips)?
    };
    if revisions.is_empty() {
        return Ok(if mark(store, &mut seen, trunk)? {
            Tested::Clean { merged }
        } else {
            Tested::Later
        });
    }

    // 1. Ancestor: a finished revision is in trunk already. The newest one
    // landed, in the oldest new trunk commit that holds it.
    let all = revisions
        .iter()
        .map(|revision| revision.commit.as_str())
        .collect::<Vec<_>>()
        .join("|");
    let held = crate::update::commits_at(cx, root, Some(head), &format!("({all}) & ::trunk()"))?;
    if let Some(revision) = revisions.iter().find(|r| held.contains(&r.commit)) {
        // The new commits form one line, so its root is the oldest.
        let found = crate::update::commits_at(
            cx,
            root,
            Some(head),
            &format!(
                "roots((first_ancestors(trunk()) ~ ::{from}) & {}::)",
                revision.commit
            ),
        )?;
        let commit = found.first().cloned().unwrap_or_else(|| trunk.to_string());
        return save_landing(
            cx,
            store,
            candidate,
            seen.as_deref(),
            chain,
            revision,
            &commit,
            "ancestor",
        );
    }

    // 2. Merge test: each new commit, oldest first, and each revision,
    // newest first.
    let skips = skips_allowed(cx, root, head, base, &from, &new)?;
    for commit in &new {
        let mut tested = false;
        for revision in &revisions {
            if skips && commit.parents.len() == 1 && commit.files.is_disjoint(&revision.files) {
                continue;
            }
            tested = true;
            merged = true;
            match merge_test(
                cx,
                store,
                repo,
                &candidate.thread_id,
                &commit.commit,
                &revision.commit,
            )? {
                Some(true) => {
                    return save_landing(
                        cx,
                        store,
                        candidate,
                        seen.as_deref(),
                        chain,
                        revision,
                        &commit.commit,
                        "merge",
                    );
                }
                Some(false) => {}
                None => return Ok(Tested::Later),
            }
        }
        // Remember the progress, so a crash does not test it again. Trunk's
        // own commit is marked only after the lookup below, so a crash
        // before the lookup does not skip it.
        if tested && commit.commit != trunk && !mark(store, &mut seen, &commit.commit)? {
            return Ok(Tested::Later);
        }
    }

    // 3. GitHub lookup, once for each time trunk moves. If `gh` fails, the
    // thread is still marked as tested, so the lookup waits for the next
    // time trunk moves (`07-publishing.md#noticing-a-landing`).
    if lookup && let Some(bookmark) = candidate.bookmark.as_deref() {
        match github_lookup(cx, root, head, bookmark, &revisions) {
            Ok(Some((revision, commit))) => {
                return save_landing(
                    cx,
                    store,
                    candidate,
                    seen.as_deref(),
                    chain,
                    revision,
                    &commit,
                    "github",
                );
            }
            Ok(None) => {}
            Err(failure) => warnings.push(format!(
                "could not ask GitHub whether {bookmark} was merged; trying again when trunk \
                 moves: {}",
                failure.message
            )),
        }
    }

    Ok(if mark(store, &mut seen, trunk)? {
        Tested::Clean { merged }
    } else {
        Tested::Later
    })
}

/// Where to start testing a thread whose base is a revision that landed,
/// such as a child whose parent landed: the trunk commit just below the
/// one that holds that revision. Trunk commits from before then cannot
/// hold the thread's work, since a merge into them would carry the
/// parent's work too. So a busy trunk costs no test of each older commit.
/// The landing commit itself is still tested, since the parent and the
/// child may have landed in one squash.
///
/// `None` when the base is no landed revision, or its landing is no
/// longer on trunk.
fn below_landing(
    cx: &Context<'_>,
    conn: &Connection,
    root: &Path,
    head: &str,
    repo_id: &str,
    base: &str,
) -> Result<Option<String>, Failure> {
    let Some(landed) = landed_bases(conn, repo_id)?.remove(base) else {
        return Ok(None);
    };
    if !in_trunk(cx, root, head, &landed)? {
        return Ok(None);
    }
    let parents = crate::update::read_op(
        cx,
        root,
        Some(head),
        &[
            "log",
            "--no-graph",
            "-r",
            &landed,
            "-T",
            r#"parents.map(|c| c.commit_id()).join(",")"#,
        ],
    )?;
    Ok(parents
        .trim()
        .split(',')
        .next()
        .filter(|parent| is_id(parent))
        .map(str::to_string))
}

/// Whether the settings allow the GitHub lookup for the repo at `root`.
/// A settings file with a mistake that stops commands turns it off, since
/// the owner may have meant to turn it off.
fn lookup_allowed(root: &Path) -> bool {
    crate::config::Config::load()
        .map(|config| config.settings(Some(root)).github.lookup)
        .unwrap_or(false)
}

/// The GitHub lookup for one thread: step 3 of landing detection.
///
/// It runs only if the thread's bookmark was pushed, which means jj knows
/// a copy of it on a remote, such as `auth@origin`. Then `gh` is asked
/// once for the merged pull requests from the branch of that name. One
/// counts only if its head commit is exactly one of the finished
/// `revisions` and its merge commit is in trunk, as jj fetched it. So a
/// pull request from an older copy of the branch, or a merge that this Mac
/// has not fetched, lands nothing.
///
/// Returns the newest revision that landed this way, and the trunk commit
/// that holds it. It only reads, from jj and from GitHub.
fn github_lookup<'r>(
    cx: &Context<'_>,
    root: &Path,
    head: &str,
    bookmark: &str,
    revisions: &'r [Revision],
) -> Result<Option<(&'r Revision, String)>, Failure> {
    let pushed = crate::update::commits_at(
        cx,
        root,
        Some(head),
        &format!("remote_bookmarks(exact:{})", quote(bookmark)),
    )?;
    if pushed.is_empty() {
        return Ok(None);
    }
    let merged = cx
        .outside
        .github
        .merged_prs(root, bookmark)
        .map_err(|error| error.into_failure("gh_lookup"))?;
    for revision in revisions {
        for pr in &merged {
            if pr.head_oid.as_deref() != Some(revision.commit.as_str()) {
                continue;
            }
            let Some(commit) = pr.merge_commit.as_deref() else {
                continue;
            };
            if in_trunk(cx, root, head, commit)? {
                return Ok(Some((revision, commit.to_string())));
            }
        }
    }
    Ok(None)
}

/// Whether a trunk commit that changed none of a revision's files may be
/// skipped (see the module comment). It needs a plain line of commits that
/// starts right above `from`, with the base at or below `from`, so the
/// merge base stays the same for each commit.
fn skips_allowed(
    cx: &Context<'_>,
    root: &Path,
    head: &str,
    base: &str,
    from: &str,
    new: &[TrunkCommit],
) -> Result<bool, Failure> {
    let starts_at_from = new
        .first()
        .is_some_and(|first| first.parents.first().map(String::as_str) == Some(from));
    if !starts_at_from {
        return Ok(false);
    }
    if base == from {
        return Ok(true);
    }
    Ok(
        !crate::update::commits_at(cx, root, Some(head), &format!("present({base}) & ::{from}"))?
            .is_empty(),
    )
}

/// The thread's finished revisions from just above `base` up to `tips`,
/// newest first, leaving out empty ones and any with no change over the
/// base. Only revisions above the base count, so a missing base gives
/// none.
fn finished_revisions(
    cx: &Context<'_>,
    root: &Path,
    head: &str,
    base: &str,
    tips: &[&String],
) -> Result<Vec<Revision>, Failure> {
    let tips: Vec<String> = tips
        .iter()
        .filter(|tip| is_id(tip))
        .map(|tip| format!("present({tip})"))
        .collect();
    if tips.is_empty() {
        return Ok(Vec::new());
    }
    let revset = format!(
        "(present({base}):: & ::({})) ~ present({base}) ~ empty()",
        tips.join("|")
    );
    let out = crate::update::read_op(
        cx,
        root,
        Some(head),
        &[
            "log",
            "--no-graph",
            "-r",
            &revset,
            "-T",
            r#"commit_id ++ "\t" ++ change_id ++ "\t" ++ if(description, "1", "0") ++ "\t" ++ conflict ++ "\n""#,
        ],
    )?;
    let mut found = Vec::new();
    for line in out.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        let [commit, change, described, conflict] = fields[..] else {
            continue;
        };
        if described != "1" || conflict == "true" {
            continue;
        }
        let files = diff_at(cx, root, head, base, commit)?;
        if files.is_empty() {
            continue;
        }
        found.push(Revision {
            commit: commit.to_string(),
            change: change.to_string(),
            files,
        });
    }
    Ok(found)
}

/// The commits on trunk's first-parent line above `from`, oldest first.
/// Commits that a merge brought in from a side branch are left out: the
/// merge commit stands for them.
fn new_trunk_commits(
    cx: &Context<'_>,
    root: &Path,
    head: &str,
    from: &str,
) -> Result<Vec<TrunkCommit>, Failure> {
    let out = crate::update::read_op(
        cx,
        root,
        Some(head),
        &[
            "log",
            "--no-graph",
            "--reversed",
            "-r",
            &format!("first_ancestors(trunk()) ~ ::{from}"),
            "-T",
            r#"commit_id ++ "\t" ++ parents.map(|c| c.commit_id()).join(",") ++ "\t" ++ diff.files().map(|f| f.source().path() ++ "\x1f" ++ f.target().path()).join("\x1f") ++ "\n""#,
        ],
    )?;
    Ok(out
        .lines()
        .filter_map(|line| {
            let mut fields = line.splitn(3, '\t');
            let commit = fields.next()?.to_string();
            let parents = fields
                .next()?
                .split(',')
                .filter(|p| !p.is_empty())
                .map(str::to_string)
                .collect();
            let files = fields
                .next()
                .unwrap_or_default()
                .split('\u{1f}')
                .filter(|p| !p.is_empty())
                .map(str::to_string)
                .collect();
            Some(TrunkCommit {
                commit,
                parents,
                files,
            })
        })
        .collect())
}

/// Every path that differs between two commits, at operation `head`.
fn diff_at(
    cx: &Context<'_>,
    root: &Path,
    head: &str,
    from: &str,
    to: &str,
) -> Result<BTreeSet<String>, Failure> {
    let out = crate::update::read_op(
        cx,
        root,
        Some(head),
        &[
            "diff",
            "--from",
            from,
            "--to",
            to,
            "-T",
            r#"source.path() ++ "\x1f" ++ target.path() ++ "\x1e""#,
        ],
    )?;
    Ok(out
        .split(['\u{1e}', '\u{1f}'])
        .filter(|path| !path.is_empty())
        .map(str::to_string)
        .collect())
}

fn in_trunk(cx: &Context<'_>, root: &Path, head: &str, commit: &str) -> Result<bool, Failure> {
    if !is_id(commit) {
        return Ok(false);
    }
    Ok(!crate::update::commits_at(
        cx,
        root,
        Some(head),
        &format!("present({commit}) & ::trunk()"),
    )?
    .is_empty())
}

/// Runs one merge test in the journal, under the tested thread's lock.
/// `None` means another `kk` held a lock, so the test waits.
fn merge_test(
    cx: &Context<'_>,
    store: &mut Store,
    repo: &Repo,
    thread_id: &str,
    commit: &str,
    revision: &str,
) -> Result<Option<bool>, Failure> {
    let depth = operations::depth(store, thread_id)?;
    let mut held = Held::new(&cx.locks);
    match held.thread(thread_id, depth, CATCH_UP_WAIT) {
        Ok(()) => {}
        Err(Taken::Busy) => return Ok(None),
        Err(Taken::Failed(failure)) => return Err(failure),
    }
    // A test that a crash cut short is undone first: the schema allows
    // one running check for each thread.
    let interrupted: Vec<String> = {
        let mut statement = store
            .reader()
            .prepare(
                "SELECT operation_id FROM operations WHERE thread_id = ?1
                   AND kind = 'check' AND state IN ('running','undoing')",
            )
            .map_err(db("look for a cut-short landing test"))?;
        statement
            .query_map([thread_id], |row| row.get(0))
            .map_err(db("look for a cut-short landing test"))?
            .collect::<Result<_, _>>()
            .map_err(db("look for a cut-short landing test"))?
    };
    for operation_id in interrupted {
        match operations::drive(cx, store, &operation_id, &mut held, Mode::Recover)? {
            Outcome::Done | Outcome::Undone => {}
            _ => return Ok(None),
        }
    }
    let now = cx.now();
    let plan = json!({ "what": "landing_test", "commit": commit, "revision": revision });
    let began = store.write(|tx| {
        // A stuck test waits for `kk repair`.
        let stuck: bool = tx
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM operations WHERE thread_id = ?1
                   AND kind = 'check' AND state IN ('running','undoing','stuck'))",
                [thread_id],
                |row| row.get(0),
            )
            .map_err(db("look for a stuck landing test"))?;
        if stuck {
            return Ok(None);
        }
        operations::begin(
            tx,
            &LANDING_TEST,
            &repo.repo_id,
            thread_id,
            "kiki",
            &plan,
            now,
        )
        .map(Some)
    })?;
    let Some(operation_id) = began else {
        return Ok(None);
    };
    match operations::drive(cx, store, &operation_id, &mut held, Mode::Live)? {
        Outcome::Done => {}
        Outcome::Failed(failure) => return Err(failure),
        Outcome::Stuck => {
            return Err(Failure::failed(
                "landing_test_stuck",
                format!("landing test {operation_id} is stuck; run `kk repair`"),
            ));
        }
        Outcome::Busy | Outcome::Undone | Outcome::Waiting => return Ok(None),
    }
    let result: Option<String> = store
        .reader()
        .query_row(
            "SELECT result FROM operation_steps WHERE operation_id = ?1 AND kind = 'merge'",
            [&operation_id],
            |row| row.get(0),
        )
        .map_err(db("read the landing test"))?;
    let result: Value = result
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null);
    Ok(Some(result["held"] == json!(true)))
}

/// Saves that the thread was tested up to the trunk commit `at`, if its
/// row is still the one that was read.
fn mark_seen(
    store: &mut Store,
    candidate: &Candidate,
    seen: Option<&str>,
    at: &str,
) -> Result<bool, Failure> {
    store.write(|tx| {
        let changed = tx
            .execute(
                "UPDATE threads SET landing_seen = ?1
                 WHERE thread_id = ?2 AND landing_seen IS ?3 AND tip_commit IS ?4",
                params![at, candidate.thread_id, seen, candidate.tip_commit],
            )
            .map_err(db("save how far landing detection got"))?;
        Ok(changed == 1)
    })
}

/// Whether the thread has work above the revision that landed: finished
/// or not, `@` included. A thread with no chain, such as a closed one,
/// has none.
fn newer_work(chain: Option<&Chain>, revision: &str) -> bool {
    let Some(chain) = chain else {
        return false;
    };
    let above = match chain.revisions.iter().position(|r| r.commit == revision) {
        Some(at) => &chain.revisions[..at],
        // A revision in trunk is below the whole chain, which stops at
        // trunk.
        None => &chain.revisions[..],
    };
    above.iter().any(|r| !r.empty)
}

#[allow(clippy::too_many_arguments)]
fn save_landing(
    cx: &Context<'_>,
    store: &mut Store,
    candidate: &Candidate,
    seen: Option<&str>,
    chain: Option<&Chain>,
    revision: &Revision,
    commit: &str,
    by: &str,
) -> Result<Tested, Failure> {
    let landing = Landing {
        thread_id: &candidate.thread_id,
        lifecycle: &candidate.lifecycle,
        synced_base: &candidate.synced_base,
        landing_seen: seen,
        tip_commit: candidate.tip_commit.as_deref(),
        revision: &revision.commit,
        revision_change: &revision.change,
        commit,
        by,
        newer: newer_work(chain, &revision.commit),
        actor: "kiki",
    };
    // Saving a landing changes the thread's base, lifecycle, and waiting
    // updates. The thread lock keeps that apart from an update or a fold
    // of the same thread, like a "do not disturb" sign on a door.
    let depth = operations::depth(store, &candidate.thread_id)?;
    let mut held = Held::new(&cx.locks);
    match held.thread(&candidate.thread_id, depth, CATCH_UP_WAIT) {
        Ok(()) => {}
        Err(Taken::Busy) => return Ok(Tested::Later),
        Err(Taken::Failed(failure)) => return Err(failure),
    }
    // An action cut short that names the thread, such as a fold into it,
    // must end first. Its row says so even after a crash.
    if in_an_action(store, &candidate.thread_id)? {
        return Ok(Tested::Later);
    }
    let now = cx.now();
    Ok(if store.write(|tx| record(tx, &landing, now))? {
        Tested::Landed
    } else {
        Tested::Later
    })
}

/// Whether an operation that has not ended works on the thread: its own,
/// or another thread's that also names it, as a fold of a child into this
/// thread does ([`OperationKind::threads`]). Landing tests do not count.
fn in_an_action(store: &Store, thread_id: &str) -> Result<bool, Failure> {
    let open: Vec<String> = {
        let mut statement = store
            .reader()
            .prepare(
                "SELECT o.operation_id FROM operations o
                 JOIN threads t ON t.repo_id = o.repo_id
                 WHERE t.thread_id = ?1 AND o.kind <> 'check'
                   AND o.state IN ('running','undoing','stuck')",
            )
            .map_err(db("look for an action on the thread"))?;
        statement
            .query_map([thread_id], |row| row.get(0))
            .map_err(db("look for an action on the thread"))?
            .collect::<Result<_, _>>()
            .map_err(db("look for an action on the thread"))?
    };
    for operation_id in open {
        let Some((op, _)) = operations::load(store, &operation_id)? else {
            continue;
        };
        let names_it = op.thread_id == thread_id
            || operations::kind_of(&op)
                .is_some_and(|kind| kind.threads(&op).iter().any(|id| id == thread_id));
        if names_it {
            return Ok(true);
        }
    }
    Ok(false)
}

/// A landing to save, and the row it was worked out from.
struct Landing<'a> {
    thread_id: &'a str,
    /// The row's lifecycle, base, `landing_seen`, and finished tip when it
    /// was read. The landing is saved only if they are unchanged, so a
    /// newer tip that another caller saved meanwhile is never called
    /// landed.
    lifecycle: &'a str,
    synced_base: &'a str,
    landing_seen: Option<&'a str>,
    tip_commit: Option<&'a str>,
    /// The newest finished revision that trunk holds.
    revision: &'a str,
    revision_change: &'a str,
    /// The trunk commit that holds it.
    commit: &'a str,
    /// `ancestor`, `merge`, `github`, or `owner`.
    by: &'a str,
    /// The thread has work above the revision.
    newer: bool,
    actor: &'a str,
}

/// A thread's row as [`record`] checks it: lifecycle, base,
/// `landing_seen`, parent, repo, and finished tip.
type RowNow = (
    String,
    String,
    Option<String>,
    Option<String>,
    String,
    Option<String>,
);

/// Saves a landing in one transaction (`07-publishing.md#landing-on-trunk`):
///
/// - The arrival that was on its way, if any, ends: `arrived` with the
///   landing if nothing newer is left, or else `returned`, since a wish
///   to arrive is dropped. Each landing gets an `arrived` row that names
///   the trunk commit and how kiki knew.
/// - The thread now sits, in effect, on that trunk commit. Its base
///   becomes the landed revision, so only newer revisions are its own, and
///   catch-up moves them onto trunk as an ordinary base update.
/// - With nothing newer, the thread is `arrived` and `landed`, and its
///   children become children of its own parent, which for a landed
///   thread is none: their base is trunk now.
///
/// Returns false, saving nothing, if the row changed since it was read or
/// an update of the thread has started.
fn record(tx: &Transaction<'_>, landing: &Landing<'_>, now: i64) -> Result<bool, Failure> {
    let row: Option<RowNow> = tx
        .query_row(
            "SELECT lifecycle, synced_base, landing_seen, parent_id, repo_id, tip_commit
             FROM threads WHERE thread_id = ?1",
            [landing.thread_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            },
        )
        .optional()
        .map_err(db("read the thread"))?;
    let Some((lifecycle, synced_base, landing_seen, parent_id, repo_id, tip_commit)) = row else {
        return Ok(false);
    };
    if lifecycle != landing.lifecycle
        || synced_base != landing.synced_base
        || landing_seen.as_deref() != landing.landing_seen
        || tip_commit.as_deref() != landing.tip_commit
    {
        return Ok(false);
    }
    let busy: bool = tx
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM base_updates WHERE thread_id = ?1
               AND state IN ('updating','recovery'))
             OR EXISTS (SELECT 1 FROM operations WHERE thread_id = ?1
               AND kind <> 'check' AND state IN ('running','undoing'))",
            [landing.thread_id],
            |row| row.get(0),
        )
        .map_err(db("look for an update"))?;
    if busy {
        return Ok(false);
    }

    let open: Option<(String, String)> = tx
        .query_row(
            &format!(
                "SELECT arrival_id, tip FROM arrivals WHERE thread_id = ?1
                 AND state IN ({})",
                super::OPEN
            ),
            [landing.thread_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(db("read the thread's arrival"))?;
    let reused = match &open {
        Some((arrival_id, tip)) if !landing.newer && tip == landing.revision => {
            tx.execute(
                "UPDATE arrivals SET state = 'arrived', landed_commit = ?1, landed_by = ?2,
                   ended_at = ?3
                 WHERE arrival_id = ?4",
                params![landing.commit, landing.by, now, arrival_id],
            )
            .map_err(db("record the landing"))?;
            Some(arrival_id.clone())
        }
        Some((arrival_id, _)) => {
            tx.execute(
                "UPDATE arrivals SET state = 'returned', ended_at = ?1,
                   reason = 'an earlier revision landed on trunk'
                 WHERE arrival_id = ?2",
                params![now, arrival_id],
            )
            .map_err(db("end the arrival"))?;
            None
        }
        None => None,
    };
    let arrival_id = match reused {
        Some(id) => id,
        None => {
            let id = new_id();
            tx.execute(
                "INSERT INTO arrivals (arrival_id, thread_id, target_id, tip, base, state,
                   approval, landed_commit, landed_by, ended_at, created_at)
                 VALUES (?1, ?2, NULL, ?3, ?4, 'arrived', 'none', ?5, ?6, ?7, ?7)",
                params![
                    id,
                    landing.thread_id,
                    landing.revision,
                    synced_base,
                    landing.commit,
                    landing.by,
                    now
                ],
            )
            .map_err(db("record the landing"))?;
            id
        }
    };

    let (lifecycle_after, arrived_how) = match (lifecycle.as_str(), landing.newer) {
        ("closed", _) => ("closed", Some("landed")),
        (_, false) => ("arrived", Some("landed")),
        (_, true) => ("active", None),
    };
    tx.execute(
        "UPDATE threads SET synced_base = ?1, base_change = ?2, landing_seen = ?3,
           lifecycle = ?4, arrived_how = ?5, touched_at = ?6
         WHERE thread_id = ?7",
        params![
            landing.revision,
            landing.revision_change,
            landing.commit,
            lifecycle_after,
            arrived_how,
            now,
            landing.thread_id
        ],
    )
    .map_err(db("record the landing"))?;
    if !landing.newer {
        // Its work is on trunk, so a waiting update has nothing to move.
        tx.execute(
            "DELETE FROM base_updates WHERE thread_id = ?1 AND state = 'waiting'",
            [landing.thread_id],
        )
        .map_err(db("drop the waiting update"))?;
        tell_children(tx, landing, &repo_id, now)?;
        tx.execute(
            "UPDATE threads SET parent_id = ?1 WHERE parent_id = ?2",
            params![parent_id, landing.thread_id],
        )
        .map_err(db("give the children their new base"))?;
    }
    record_event(
        tx,
        &Event {
            at: now,
            repo_id: Some(&repo_id),
            thread_id: Some(landing.thread_id),
            actor: landing.actor,
            kind: "landing_noticed",
            level: "silent",
            detail: json!({
                "arrival_id": arrival_id,
                "revision": landing.revision,
                "commit": landing.commit,
                "by": landing.by,
                "newer_work": landing.newer,
            }),
        },
    )?;
    Ok(true)
}

/// Records, for each child of the landed thread, that its parent landed
/// and where the child sat then. The child's row loses its parent in the
/// same transaction, so this event is what links the child's coming move
/// onto trunk to the landing. The move's note reads it to say why the base
/// moved ([`crate::update`]), and `kk events` shows it.
fn tell_children(
    tx: &Transaction<'_>,
    landing: &Landing<'_>,
    repo_id: &str,
    now: i64,
) -> Result<(), Failure> {
    let parent: String = tx
        .query_row(
            "SELECT slug FROM threads WHERE thread_id = ?1",
            [landing.thread_id],
            |row| row.get(0),
        )
        .map_err(db("read the landed thread"))?;
    let children: Vec<(String, String)> = {
        let mut statement = tx
            .prepare(
                "SELECT thread_id, synced_base FROM threads WHERE parent_id = ?1
                 ORDER BY created_at, thread_id",
            )
            .map_err(db("list the children"))?;
        statement
            .query_map([landing.thread_id], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(db("list the children"))?
            .collect::<Result<_, _>>()
            .map_err(db("list the children"))?
    };
    for (child, sat_on) in children {
        record_event(
            tx,
            &Event {
                at: now,
                repo_id: Some(repo_id),
                thread_id: Some(&child),
                actor: landing.actor,
                kind: "parent_landed",
                level: "silent",
                detail: json!({
                    "parent_id": landing.thread_id,
                    "parent": parent,
                    "revision": landing.revision,
                    "commit": landing.commit,
                    "sat_on": sat_on,
                }),
            },
        )?;
    }
    Ok(())
}

/// A landed thread with new work in its chain is `active` again
/// (`03-threads.md#lifecycle`: "arrived → active: new work appears").
/// Its base is still the landed revision, so the new work then moves onto
/// trunk like any newer work.
fn new_work_after_landing(
    cx: &Context<'_>,
    store: &mut Store,
    repo_id: &str,
    chains: &Chains,
) -> Result<bool, Failure> {
    let landed: Vec<String> = {
        let mut statement = store
            .reader()
            .prepare(
                "SELECT thread_id FROM threads WHERE repo_id = ?1
                 AND lifecycle = 'arrived' AND arrived_how = 'landed'",
            )
            .map_err(db("list the landed threads"))?;
        statement
            .query_map([repo_id], |row| row.get(0))
            .map_err(db("list the landed threads"))?
            .collect::<Result<_, _>>()
            .map_err(db("list the landed threads"))?
    };
    let woken: Vec<(String, Vec<String>)> = landed
        .into_iter()
        .filter_map(|thread_id| {
            let chain = chains.get(&thread_id)?;
            if chain.diverged.is_some() {
                return None;
            }
            let work: Vec<String> = chain
                .revisions
                .iter()
                .filter(|r| !r.empty)
                .map(|r| r.commit.clone())
                .collect();
            (!work.is_empty()).then_some((thread_id, work))
        })
        .collect();
    if woken.is_empty() {
        return Ok(false);
    }
    let now = cx.now();
    store.write(|tx| {
        for (thread_id, work) in &woken {
            let changed = tx
                .execute(
                    "UPDATE threads SET lifecycle = 'active', arrived_how = NULL, touched_at = ?1
                     WHERE thread_id = ?2 AND lifecycle = 'arrived' AND arrived_how = 'landed'",
                    params![now, thread_id],
                )
                .map_err(db("make the thread active again"))?;
            if changed == 1 {
                record_event(
                    tx,
                    &Event {
                        at: now,
                        repo_id: Some(repo_id),
                        thread_id: Some(thread_id),
                        actor: "kiki",
                        kind: "new_work_after_landing",
                        level: "silent",
                        detail: json!({ "revisions": work }),
                    },
                )?;
            }
        }
        Ok(())
    })?;
    Ok(true)
}

/// What `kk close --landed` did.
#[derive(Debug)]
pub struct Landed {
    pub thread_id: String,
    pub name: String,
    /// The newest finished revision, which landed.
    pub revision: String,
    /// The trunk commit that holds it.
    pub commit: String,
    /// The thread's lifecycle afterwards.
    pub lifecycle: String,
}

/// `kk close <thread> --landed [--as <commit>]`: the owner says that trunk holds
/// the thread's finished work, when detection missed it, as after a squash
/// in which a reviewer changed the same line.
///
/// The commit must be on trunk; the default is trunk's newest commit. It
/// refuses with code 2 if jj finds no such commit, and with code 4 if the
/// commit is not on trunk or is at or below the thread's base, if the
/// thread's parent has not landed, or if the thread has no finished work
/// to land. The caller checks that it is the owner.
pub fn landed(
    cx: &Context<'_>,
    store: &mut Store,
    cwd: &Path,
    arg: Option<&str>,
    as_commit: Option<&str>,
) -> Result<Landed, Failure> {
    let thread_id = crate::thread::which::one(store, arg, cwd, "kk close --landed")?;
    let row = landed_row(store.reader(), &thread_id)?
        .ok_or_else(|| Failure::new(2, "no_thread", format!("there is no thread {thread_id}")))?;
    let refuse = |reason: &'static str, message: String| Err(Failure::new(4, reason, message));
    if row.arrived_how.as_deref() == Some("landed") {
        return refuse("already_landed", format!("{} has landed already", row.slug));
    }
    if row.arrived_how.is_some()
        || !matches!(row.lifecycle.as_str(), "active" | "proposed" | "closed")
    {
        return refuse(
            "cannot_land",
            format!(
                "{} is {}, so it has nothing to land",
                row.slug, row.lifecycle
            ),
        );
    }
    if let Some(why) = &row.diverged {
        return Err(
            Failure::new(4, "diverged", format!("{} is diverged ({why})", row.slug))
                .with_next(format!("kk repair {}", row.slug)),
        );
    }
    if let Some((parent, parent_landed)) = &row.parent
        && !parent_landed
    {
        return refuse(
            "parent_not_landed",
            format!("{} sits on {parent}, which has not landed", row.slug),
        );
    }

    let repo = crate::catchup::repos(store)?
        .into_iter()
        .find(|repo| repo.repo_id == row.repo_id)
        .ok_or_else(|| Failure::new(4, "no_repo", "the thread's repo is not registered"))?;
    let root = repo.root_path.clone();
    let wanted = as_commit.unwrap_or("trunk()");
    // A commit jj cannot find is something that is not there: code 2
    // (`09-commands.md#exit-codes`).
    let (commit, _) = crate::update::commit_of(cx, &root, wanted)?
        .ok_or_else(|| Failure::new(2, "no_commit", format!("jj finds no commit {wanted}")))?;
    if !crate::update::is_ancestor(cx, &root, &commit, "trunk()")? {
        return refuse(
            "not_on_trunk",
            format!("{} is not on trunk", short(&commit)),
        );
    }
    // A trunk commit at or below the thread's base came before its work,
    // so it cannot hold it. Taking it would move a pinned child back.
    if is_id(&row.synced_base) && crate::update::is_ancestor(cx, &root, &commit, &row.synced_base)?
    {
        return refuse(
            "before_the_work",
            format!(
                "{} is at or below the base of {}, so it cannot hold its work",
                short(&commit),
                row.slug
            ),
        );
    }
    let Some(tip) = row.tip_commit.clone() else {
        return refuse(
            "nothing_finished",
            format!("{} has no finished work to land", row.slug),
        );
    };
    let (tip, tip_change) = crate::update::commit_of(cx, &root, &tip)?.ok_or_else(|| {
        Failure::new(
            4,
            "nothing_finished",
            format!(
                "{}'s finished tip {} is gone from jj",
                row.slug,
                short(&tip)
            ),
        )
    })?;

    // Hold the thread's lock, so no update of it starts while the base
    // changes under it.
    let depth = operations::depth(store, &thread_id)?;
    let mut held = Held::new(&cx.locks);
    match held.thread(&thread_id, depth, COMMAND_WAIT) {
        Ok(()) => {}
        Err(Taken::Busy) => {
            return Err(Failure::new(
                6,
                "thread_lock_busy",
                format!("another kk kept the lock of {} for too long", row.slug),
            ));
        }
        Err(Taken::Failed(failure)) => return Err(failure),
    }
    let chain = if row.lifecycle == "closed" {
        None
    } else {
        let head = crate::catchup::one_head(&repo, "kk close --landed")?;
        crate::chain::read_thread(cx, store.reader(), &root, &head, &thread_id)?
    };
    let landing = Landing {
        thread_id: &thread_id,
        lifecycle: &row.lifecycle,
        synced_base: &row.synced_base,
        landing_seen: row.landing_seen.as_deref(),
        tip_commit: row.tip_commit.as_deref(),
        revision: &tip,
        revision_change: &tip_change,
        commit: &commit,
        by: "owner",
        newer: newer_work(chain.as_ref(), &tip),
        actor: "owner",
    };
    let now = cx.now();
    if !store.write(|tx| record(tx, &landing, now))? {
        return Err(Failure::new(
            4,
            "thread_changed",
            format!(
                "{} changed, or an update of it is running; try again",
                row.slug
            ),
        ));
    }
    drop(held);
    // The children and any newer work now wait to move onto trunk.
    crate::catchup::look_again(cx, store, &row.repo_id)?;
    let lifecycle: String = store
        .reader()
        .query_row(
            "SELECT lifecycle FROM threads WHERE thread_id = ?1",
            [&thread_id],
            |found| found.get(0),
        )
        .map_err(db("read the thread"))?;
    Ok(Landed {
        thread_id,
        name: row.slug,
        revision: tip,
        commit,
        lifecycle,
    })
}

/// A thread's row, as `kk close --landed` reads it.
struct LandedRow {
    slug: String,
    repo_id: String,
    lifecycle: String,
    arrived_how: Option<String>,
    diverged: Option<String>,
    synced_base: String,
    tip_commit: Option<String>,
    landing_seen: Option<String>,
    /// The parent's name, and whether it landed.
    parent: Option<(String, bool)>,
}

fn landed_row(conn: &Connection, thread_id: &str) -> Result<Option<LandedRow>, Failure> {
    conn.query_row(
        "SELECT t.slug, t.repo_id, t.lifecycle, t.arrived_how, t.diverged, t.synced_base,
           t.tip_commit, t.landing_seen, p.slug, p.arrived_how = 'landed'
         FROM threads t LEFT JOIN threads p ON p.thread_id = t.parent_id
         WHERE t.thread_id = ?1",
        [thread_id],
        |row| {
            let parent: Option<String> = row.get(8)?;
            let parent_landed: Option<bool> = row.get(9)?;
            Ok(LandedRow {
                slug: row.get(0)?,
                repo_id: row.get(1)?,
                lifecycle: row.get(2)?,
                arrived_how: row.get(3)?,
                diverged: row.get(4)?,
                synced_base: row.get(5)?,
                tip_commit: row.get(6)?,
                landing_seen: row.get(7)?,
                parent: parent.map(|slug| (slug, parent_landed.unwrap_or(false))),
            })
        },
    )
    .optional()
    .map_err(db("read the thread"))
}

/// Whether `text` looks like a commit id, so it is safe inside a revset.
fn is_id(text: &str) -> bool {
    !text.is_empty() && text.len() <= 64 && text.chars().all(|c| c.is_ascii_hexdigit())
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
