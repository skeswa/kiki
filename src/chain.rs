//! Finds each thread's owned chain, its finished tip, whether it is
//! diverged, and where its bookmark stands. See
//! `docs/reference/book/03-threads.md#revisions`.
//!
//! The owned chain runs from just above the thread's base up to its
//! working revision, `@`. Like a stack of plates, each revision sits on
//! the one below. A finished revision is below `@`, has a description,
//! has content, and has no conflict. The finished tip is the newest
//! finished revision with no unfinished one beneath it; with none, it is
//! the base.
//!
//! [`read_repo`] reads every open thread of a repo with one `jj log`, at
//! one exact jj operation, and never saves files. So looking changes
//! nothing (`docs/reference/book/02-invariants.md#looking-changes-nothing`).
//! It then works out each chain from that graph of revisions.
//!
//! When kiki cannot read a chain safely, the thread is `diverged`, and
//! kiki stops changing it (`02-invariants.md#kiki-never-guesses`):
//!
//! - a merge revision, which has two parents;
//! - a second root: the chain no longer comes down to its base;
//! - a revision that belongs to another thread;
//! - a child sitting on a parent's revision that was never finished there;
//! - a change id with two visible copies, after jj rewrote it twice.
//!
//! An update that leaves a second copy behind on purpose is the one case
//! the cascade handles (`05-cascade.md#moving`). It keeps that copy until
//! its proof passes, and `recovery` already stops the thread. So while an
//! update is `updating` or in `recovery`, a second copy of the thread's `@`
//! does not make it diverged.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::os::fd::RawFd;
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Transaction};
use serde_json::json;

use crate::catchup::Repo;
use crate::failure::Failure;
use crate::operations::Context;
use crate::operations::locks::{CATCH_UP_WAIT, Held, Taken};
use crate::outside::jj;
use crate::store::{Event, Store, record_event};

/// jj's root commit: the empty commit below every other one.
pub const ROOT: &str = "0000000000000000000000000000000000000000";

/// One revision of a chain, newest first in [`Chain::revisions`].
#[derive(Debug, Clone)]
pub struct Revision {
    pub commit: String,
    pub change: String,
    /// The first line of the description, or empty.
    pub title: String,
    pub described: bool,
    pub empty: bool,
    pub conflict: bool,
    /// The paths this revision changes.
    pub files: Vec<String>,
    /// Whether this is the working revision, `@`.
    pub working: bool,
    pub finished: bool,
}

/// Where a thread's bookmark stands, as jj shows it.
///
/// A bookmark is like a sticky note on a page: anyone can move it. So kiki
/// moves only its own, and leaves one that someone else moved
/// (`docs/reference/book/03-threads.md#the-bookmark`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Bookmark {
    /// The thread has no bookmark.
    None,
    /// Kiki's: where kiki last put it, where jj carried it when it rewrote
    /// that revision, or already on the finished tip.
    Ours { at: String },
    /// Someone else moved it. With two places, jj holds it as a conflict.
    Moved { at: Vec<String> },
    /// Deleted or renamed.
    Gone,
}

/// A thread's owned chain, read at one jj operation.
#[derive(Debug, Clone)]
pub struct Chain {
    /// From `@` down to just above the base.
    pub revisions: Vec<Revision>,
    /// `@`'s commit and change id.
    pub head: Option<(String, String)>,
    /// The finished tip's commit, or `None` when it is the base.
    pub tip: Option<String>,
    /// The finished tip's change id, or `None` when it is the base.
    pub tip_change: Option<String>,
    /// The remembered tip is still in jj but not below `@`, as after
    /// `jj edit` of an older revision. `tip` is then that remembered one.
    pub tip_above: bool,
    /// How many finished revisions are at or below the tip.
    pub finished: usize,
    /// Files with content above the finished tip, `@` included.
    pub unfinished_files: BTreeSet<String>,
    /// Some revision of the chain has a conflict.
    pub conflicted: bool,
    /// Why the chain cannot be read safely, if it cannot.
    pub diverged: Option<String>,
    /// The commit that the lowest revision sits on.
    pub sits_on: Option<String>,
    /// Whether `sits_on` is trunk or below it. A root thread then follows
    /// trunk (`docs/reference/book/05-cascade.md#trunk`).
    pub sits_on_trunk: bool,
    /// The trunk commit that holds the work `sits_on` belongs to, when that
    /// work landed by a squash or a rebase, so trunk does not reach it. Say
    /// a parent finished A1 and A2, its child still sits on A1, and the two
    /// land as one squash S. The child sits, in effect, on S, and moves onto
    /// trunk from there (`docs/reference/book/07-publishing.md#landing-on-trunk`).
    pub landed_in: Option<String>,
    pub bookmark: Bookmark,
    /// The thread sits on a rewrite of its own base that is above its
    /// parent's finished tip, as when a conflict appeared beneath it. It
    /// waits for the parent (`05-cascade.md#a-conflict-in-the-middle`).
    pub held_by_parent: bool,
    /// jj would call the thread's folder stale: jj rewrote its working
    /// revision somewhere else, so the files on disk are older
    /// ([`mark_stale`]).
    pub stale: bool,
    /// The row's remembered tip and bookmark when this was read, so a
    /// save can tell if the row changed since.
    seen: (Option<String>, Option<String>, Option<String>),
}

/// Every chain of one repo, by thread id. A thread whose workspace jj does
/// not list has none.
pub type Chains = HashMap<String, Chain>;

/// What kiki knows of a thread, from its row.
#[derive(Debug, Clone)]
struct Known {
    thread_id: String,
    slug: String,
    parent_id: Option<String>,
    workspace_name: String,
    synced_base: String,
    base_change: String,
    tip_commit: Option<String>,
    tip_change: Option<String>,
    bookmark: Option<String>,
    bookmark_commit: Option<String>,
    detached_at_commit: Option<String>,
    /// A base update is `updating` or in `recovery`, so a second copy of
    /// `@` is the update's own ([`crate::update`]).
    open_update: bool,
}

/// One commit of the graph that [`read_repo`] reads.
#[derive(Debug, Clone)]
struct Node {
    change: String,
    empty: bool,
    conflict: bool,
    described: bool,
    /// Its change id has more than one visible commit.
    divergent: bool,
    hidden: bool,
    /// It is trunk or below trunk.
    in_trunk: bool,
    /// It is the commit that `trunk()` names.
    is_trunk: bool,
    parents: Vec<String>,
    workspaces: Vec<String>,
    /// Local bookmarks on it. A name that ends in `?` is in conflict.
    bookmarks: Vec<String>,
    files: Vec<String>,
    title: String,
}

/// The fields of one commit line, joined with a tab. Lists are joined
/// with the "unit separator" character, which no path or name holds.
/// Trunk's files are skipped, because a trunk merge can touch thousands.
const TEMPLATE: &str = r#"commit_id ++ "\t" ++ change_id ++ "\t" ++ empty ++ "\t" ++ conflict ++ "\t" ++ if(description, "1", "0") ++ "\t" ++ divergent ++ "\t" ++ hidden ++ "\t" ++ if(self.contained_in("trunk()"), "2", if(self.contained_in("::trunk()"), "1", "0")) ++ "\t" ++ parents.map(|c| c.commit_id()).join(",") ++ "\t" ++ working_copies.map(|w| w.name()).join("\x1f") ++ "\t" ++ local_bookmarks.map(|b| b.name() ++ if(b.conflict(), "?", "")).join("\x1f") ++ "\t" ++ if(self.contained_in("::trunk()"), "", diff.files().map(|f| f.path()).join("\x1f")) ++ "\t" ++ description.first_line() ++ "\n""#;

/// The thread rows a chain is read for: those with a workspace.
const OPEN: &str = "'active','proposed','arrived','closing'";

/// Reads the chain of every open thread of the repo `repo_id`, whose main
/// folder is `root`, as jj saw it at operation `op`.
pub fn read_repo(
    cx: &Context<'_>,
    conn: &Connection,
    root: &Path,
    op: &str,
    repo_id: &str,
) -> Result<Chains, Failure> {
    Ok(read_repo_and_trunk(cx, conn, root, op, repo_id)?.0)
}

/// [`read_repo`], and also the commit that `trunk()` names at `op`, read
/// with the same jj command. The trunk commit is `None` when the repo has
/// no open thread, because then no graph is read.
pub fn read_repo_and_trunk(
    cx: &Context<'_>,
    conn: &Connection,
    root: &Path,
    op: &str,
    repo_id: &str,
) -> Result<(Chains, Option<String>), Failure> {
    let threads = known(conn, repo_id)?;
    if threads.is_empty() {
        return Ok((Chains::new(), None));
    }
    let landings = landings(conn, repo_id)?;
    let graph = read_graph(cx, root, op, &threads, &landings)?;
    let trunk_head = graph
        .nodes
        .iter()
        .find(|(_, node)| node.is_trunk)
        .map(|(commit, _)| commit.clone());
    let mut chains = work_out(&threads, &graph);
    if !landings.is_empty() {
        let trunk = graph.trunk();
        // What each landing holds above trunk: the landed revision and
        // the work below it.
        // A landing whose trunk commit trunk no longer holds, as after a
        // force-push, proves nothing any more, so no thread moves off its
        // work because of it (`02-invariants.md#kiki-never-guesses`).
        let held: Vec<(HashSet<String>, &Landing)> = landings
            .iter()
            .filter(|landing| graph.nodes.contains_key(&landing.revision))
            .filter(|landing| {
                graph
                    .nodes
                    .get(&landing.commit)
                    .is_some_and(|node| node.in_trunk && !node.hidden)
            })
            .map(|landing| (graph.ancestors(&landing.revision, &trunk), landing))
            .collect();
        for chain in chains.values_mut() {
            chain.landed_in = landed_in(&held, chain);
        }
    }
    Ok((chains, trunk_head))
}

/// One revision that landed, and the trunk commit that holds it.
#[derive(Debug, Clone)]
struct Landing {
    revision: String,
    commit: String,
}

/// The landed revisions of the repo's threads that still have a workspace.
/// A landed thread keeps its folder until each child has moved off
/// (`docs/reference/book/03-threads.md#cleanup-and-trash`), so no other
/// thread can still sit on the work of one that is gone.
fn landings(conn: &Connection, repo_id: &str) -> Result<Vec<Landing>, Failure> {
    let mut statement = conn
        .prepare(&format!(
            "SELECT a.tip, a.landed_commit FROM arrivals a JOIN threads t USING (thread_id)
             WHERE t.repo_id = ?1 AND t.lifecycle IN ({OPEN})
               AND a.state = 'arrived' AND a.landed_commit IS NOT NULL
             ORDER BY a.created_at, a.arrival_id"
        ))
        .map_err(db("list the landed revisions"))?;
    statement
        .query_map([repo_id], |row| {
            Ok(Landing {
                revision: row.get(0)?,
                commit: row.get(1)?,
            })
        })
        .map_err(db("list the landed revisions"))?
        .collect::<Result<_, _>>()
        .map_err(db("list the landed revisions"))
}

/// The trunk commit that holds what the chain sits on, if that is landed
/// work that trunk does not reach. Several landings may hold it, as when a
/// later one built on it; the one nearest to it is the first trunk commit
/// that held it.
fn landed_in(held: &[(HashSet<String>, &Landing)], chain: &Chain) -> Option<String> {
    let on = chain.sits_on.as_ref()?;
    if chain.sits_on_trunk {
        return None;
    }
    held.iter()
        .filter(|(below, _)| below.contains(on))
        .min_by_key(|(below, _)| below.len())
        .map(|(_, landing)| landing.commit.clone())
}

/// Reads one thread's chain, as [`read_repo`] does. `None` if jj does not
/// list its workspace.
pub fn read_thread(
    cx: &Context<'_>,
    conn: &Connection,
    root: &Path,
    op: &str,
    thread_id: &str,
) -> Result<Option<Chain>, Failure> {
    let repo_id: String = conn
        .query_row(
            "SELECT repo_id FROM threads WHERE thread_id = ?1",
            [thread_id],
            |row| row.get(0),
        )
        .map_err(db("find a thread's repo"))?;
    Ok(read_repo(cx, conn, root, op, &repo_id)?.remove(thread_id))
}

/// Marks each chain whose folder jj would call [stale], so catch-up can
/// give it a Rewritten update even when its base did not move.
///
/// A rewrite inside the thread's own chain leaves its base where it was.
/// Say the owner squashes a fix into the thread's finished revision from
/// the main folder: jj rebuilds the thread's `@` there, and the thread's
/// folder still holds the old files. Comparing bases cannot see that
/// (`03-threads.md#workspaces` says a stale folder "shows behind").
///
/// So kiki compares two commits, the way jj does. One is the commit the
/// folder's files came from: the workspace's `@` at the operation in its
/// checkout record ([`jj::checkout_operation`]). The other is `@` now. If
/// they differ and so do their files, the folder is stale. Each answer is
/// kept in `meta` under `files.<thread_id>`, so jj runs only when either
/// commit changes. A folder kiki cannot read counts as not stale: nothing
/// is queued, and nothing moves.
///
/// [stale]: https://docs.jj-vcs.dev/latest/working-copy/#stale-working-copy
pub fn mark_stale(
    cx: &Context<'_>,
    store: &mut Store,
    root: &Path,
    op: &str,
    repo_id: &str,
    chains: &mut Chains,
) -> Result<(), Failure> {
    let folders: Vec<(String, String, String)> = {
        let mut statement = store
            .reader()
            .prepare(&format!(
                "SELECT thread_id, workspace_name, workspace_path FROM threads
                 WHERE repo_id = ?1 AND lifecycle IN ({OPEN})"
            ))
            .map_err(db("list the thread folders"))?;
        statement
            .query_map([repo_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .map_err(db("list the thread folders"))?
            .collect::<Result<_, _>>()
            .map_err(db("list the thread folders"))?
    };
    let mut remember = Vec::new();
    for (thread_id, name, path) in folders {
        let Some(chain) = chains.get_mut(&thread_id) else {
            continue;
        };
        let Some((head, _)) = chain.head.clone() else {
            continue;
        };
        let Some(files_op) = jj::checkout_operation(Path::new(&path)) else {
            continue;
        };
        if files_op == op {
            continue;
        }
        let key = format!("files.{thread_id}");
        let saved: Option<serde_json::Value> = crate::store::meta(store.reader(), &key)?
            .and_then(|text| serde_json::from_str(&text).ok());
        if let Some(saved) = &saved
            && saved["op"] == json!(files_op)
            && saved["head"] == json!(head)
        {
            chain.stale = saved["stale"] == json!(true);
            continue;
        }
        let read = |at: &str, args: &[&str]| {
            cx.outside
                .jj
                .read_at(root, at, args)
                .map(|out| out.stdout_text().trim().to_string())
        };
        let Ok(files_commit) = read(
            &files_op,
            &[
                "log",
                "--no-graph",
                "-r",
                &format!("present({}@)", quote(&name)),
                "-T",
                "commit_id",
            ],
        ) else {
            continue;
        };
        if files_commit.is_empty() {
            continue;
        }
        let stale = files_commit != head
            && read(
                op,
                &[
                    "diff",
                    "--from",
                    &files_commit,
                    "--to",
                    &head,
                    "--name-only",
                ],
            )
            .is_ok_and(|paths| !paths.is_empty());
        chain.stale = stale;
        remember.push((
            key,
            json!({ "op": files_op, "head": head, "stale": stale }).to_string(),
        ));
    }
    if !remember.is_empty() {
        store.write(|tx| {
            for (key, value) in &remember {
                crate::store::set_meta(tx, key, value)?;
            }
            Ok(())
        })?;
    }
    Ok(())
}

fn known(conn: &Connection, repo_id: &str) -> Result<Vec<Known>, Failure> {
    let mut statement = conn
        .prepare(&format!(
            "SELECT thread_id, slug, parent_id, workspace_name, synced_base, base_change,
               tip_commit, tip_change, bookmark, bookmark_commit, detached_at_commit,
               EXISTS (SELECT 1 FROM base_updates u WHERE u.thread_id = threads.thread_id
                       AND u.state IN ('updating','recovery'))
             FROM threads WHERE repo_id = ?1 AND lifecycle IN ({OPEN})
             ORDER BY created_at, thread_id"
        ))
        .map_err(db("list the threads"))?;
    statement
        .query_map([repo_id], |row| {
            Ok(Known {
                thread_id: row.get(0)?,
                slug: row.get(1)?,
                parent_id: row.get(2)?,
                workspace_name: row.get(3)?,
                synced_base: row.get(4)?,
                base_change: row.get(5)?,
                tip_commit: row.get(6)?,
                tip_change: row.get(7)?,
                bookmark: row.get(8)?,
                bookmark_commit: row.get(9)?,
                detached_at_commit: row.get(10)?,
                open_update: row.get(11)?,
            })
        })
        .map_err(db("list the threads"))?
        .collect::<Result<_, _>>()
        .map_err(db("list the threads"))
}

/// The graph of commits, in jj's order (each commit before its parents),
/// and each commit's fields.
struct Graph {
    order: Vec<String>,
    nodes: HashMap<String, Node>,
}

impl Graph {
    /// The one visible commit with this change id, if there is one.
    fn visible_by_change(&self, change: &str) -> Option<&str> {
        let mut found = self
            .order
            .iter()
            .filter(|commit| {
                let node = &self.nodes[*commit];
                !node.hidden && node.change == change
            })
            .map(String::as_str);
        let first = found.next()?;
        found.next().is_none().then_some(first)
    }

    /// A commit kiki remembers by both ids, followed through rewrites: the
    /// commit if it is still visible, or else the one visible commit with
    /// its change id.
    fn follow(&self, commit: Option<&str>, change: Option<&str>) -> Option<String> {
        if let Some(commit) = commit
            && self.nodes.get(commit).is_some_and(|node| !node.hidden)
        {
            return Some(commit.to_string());
        }
        let change =
            change.or_else(|| commit.and_then(|c| self.nodes.get(c)).map(|n| &*n.change))?;
        self.visible_by_change(change).map(str::to_string)
    }

    /// `start` and every commit below it in the graph, stopping at
    /// commits in `stop`.
    fn ancestors(&self, start: &str, stop: &HashSet<String>) -> HashSet<String> {
        let mut seen = HashSet::new();
        let mut todo = vec![start.to_string()];
        while let Some(commit) = todo.pop() {
            if stop.contains(&commit) || !seen.insert(commit.clone()) {
                continue;
            }
            if let Some(node) = self.nodes.get(&commit) {
                todo.extend(node.parents.iter().cloned());
            }
        }
        seen
    }

    /// Trunk and every commit below it that the graph holds.
    fn trunk(&self) -> HashSet<String> {
        self.nodes
            .iter()
            .filter(|(_, node)| node.in_trunk)
            .map(|(commit, _)| commit.clone())
            .collect()
    }

    /// The commit that is the working revision of `workspace`.
    fn working(&self, workspace: &str) -> Option<&str> {
        self.order
            .iter()
            .find(|commit| {
                self.nodes[*commit]
                    .workspaces
                    .iter()
                    .any(|w| w == workspace)
            })
            .map(String::as_str)
    }
}

/// Reads the graph with one `jj log`. It holds trunk, and every revision
/// above trunk that sits under or over a workspace's `@`. It also holds the
/// commits kiki remembers, even hidden ones, to follow them through rewrites.
fn read_graph(
    cx: &Context<'_>,
    root: &Path,
    op: &str,
    threads: &[Known],
    landings: &[Landing],
) -> Result<Graph, Failure> {
    let mut revset =
        "trunk() | ((::working_copies() | working_copies()::) ~ ::trunk())".to_string();
    // Each landed revision, and what is below it down to trunk, so a chain
    // that sits on that work can be traced to the landing.
    for landing in landings {
        if is_id(&landing.revision, |c| c.is_ascii_hexdigit()) {
            revset.push_str(&format!(" | (::present({}) ~ ::trunk())", landing.revision));
        }
        // The trunk commit that holds it, to see that trunk still does.
        if is_id(&landing.commit, |c| c.is_ascii_hexdigit()) {
            revset.push_str(&format!(" | present({})", landing.commit));
        }
    }
    for thread in threads {
        let commits = [
            Some(&thread.synced_base),
            thread.tip_commit.as_ref(),
            thread.bookmark_commit.as_ref(),
            thread.detached_at_commit.as_ref(),
        ];
        for commit in commits.into_iter().flatten() {
            if is_id(commit, |c| c.is_ascii_hexdigit()) {
                revset.push_str(&format!(" | present({commit})"));
            }
        }
        for change in [Some(&thread.base_change), thread.tip_change.as_ref()]
            .into_iter()
            .flatten()
        {
            if is_id(change, |c| c.is_ascii_lowercase()) {
                revset.push_str(&format!(" | present(change_id({change}))"));
            }
        }
        if let Some(bookmark) = &thread.bookmark {
            revset.push_str(&format!(" | bookmarks(exact:{})", quote(bookmark)));
        }
    }
    let output = cx
        .outside
        .jj
        .read_at(
            root,
            op,
            &["log", "--no-graph", "-r", &revset, "-T", TEMPLATE],
        )
        .map_err(|error| error.into_failure("jj_failed"))?;
    let mut graph = Graph {
        order: Vec::new(),
        nodes: HashMap::new(),
    };
    let list = |text: &str, by: char| -> Vec<String> {
        text.split(by)
            .filter(|item| !item.is_empty())
            .map(str::to_string)
            .collect()
    };
    for line in output.stdout_text().lines() {
        let fields: Vec<&str> = line.splitn(13, '\t').collect();
        let [
            commit,
            change,
            empty,
            conflict,
            described,
            divergent,
            hidden,
            in_trunk,
            parents,
            workspaces,
            bookmarks,
            files,
            title,
        ] = fields[..]
        else {
            return Err(Failure::outside(
                "jj_unreadable",
                format!("could not read jj's list of revisions: {line:?}"),
            ));
        };
        graph.order.push(commit.to_string());
        graph.nodes.insert(
            commit.to_string(),
            Node {
                change: change.to_string(),
                empty: empty == "true",
                conflict: conflict == "true",
                described: described == "1",
                divergent: divergent == "true",
                hidden: hidden == "true",
                in_trunk: in_trunk != "0",
                is_trunk: in_trunk == "2",
                parents: list(parents, ','),
                workspaces: list(workspaces, '\u{1f}'),
                bookmarks: list(bookmarks, '\u{1f}'),
                files: list(files, '\u{1f}'),
                title: title.to_string(),
            },
        );
    }
    Ok(graph)
}

/// Whether `text` looks like a jj id, so it is safe inside a revset.
fn is_id(text: &str, allowed: impl Fn(char) -> bool) -> bool {
    !text.is_empty() && text.len() <= 64 && text.chars().all(allowed)
}

/// Works out every thread's chain from the graph.
fn work_out(threads: &[Known], graph: &Graph) -> Chains {
    let by_id: HashMap<&str, &Known> = threads
        .iter()
        .map(|thread| (thread.thread_id.as_str(), thread))
        .collect();
    let trunk = graph.trunk();

    // First, each chain on its own: the revisions below `@` down to the
    // base, which is trunk, the parent thread's work, or `synced_base`.
    let mut sets: HashMap<String, HashSet<String>> = HashMap::new();
    let mut chains = Chains::new();
    for thread in threads {
        let Some(at) = graph.working(&thread.workspace_name) else {
            continue;
        };
        let mut stop = trunk.clone();
        let base = graph.follow(Some(&thread.synced_base), Some(&thread.base_change));
        for below in base.iter() {
            stop.extend(graph.ancestors(below, &HashSet::new()));
        }
        if let Some(parent) = thread.parent_id.as_deref().and_then(|id| by_id.get(id)) {
            let mut tops: Vec<String> = graph
                .working(&parent.workspace_name)
                .map(str::to_string)
                .into_iter()
                .collect();
            tops.extend(graph.follow(parent.tip_commit.as_deref(), parent.tip_change.as_deref()));
            for top in &tops {
                stop.extend(graph.ancestors(top, &trunk));
            }
        }
        let set = graph.ancestors(at, &stop);
        let chain = one_chain(thread, graph, at, &set, false);
        sets.insert(thread.thread_id.clone(), set);
        chains.insert(thread.thread_id.clone(), chain);
    }

    // Then what one chain says about another.
    let (reasons, held) = cross_check(threads, graph, &sets, &chains);
    for (thread_id, reason) in reasons {
        if let Some(chain) = chains.get_mut(&thread_id)
            && chain.diverged.is_none()
        {
            chain.diverged = Some(reason);
        }
    }
    // A child held back by a conflict beneath it carries that conflict in
    // its own commits, because jj rebuilt them on top of it. Its agent is
    // not asked to fix it (`05-cascade.md#a-conflict-in-the-middle`), so
    // it does not count as the child's own.
    for thread_id in held {
        let (Some(thread), Some(set)) = (by_id.get(thread_id.as_str()), sets.get(&thread_id))
        else {
            continue;
        };
        let Some(at) = graph.working(&thread.workspace_name) else {
            continue;
        };
        let mut chain = one_chain(thread, graph, at, set, true);
        chain.held_by_parent = true;
        // A reason found when comparing threads still stands.
        if let Some(old) = chains.get(&thread_id)
            && chain.diverged.is_none()
        {
            chain.diverged = old.diverged.clone();
        }
        chains.insert(thread_id, chain);
    }
    chains
}

/// One thread's chain from its set of revisions, before any check that
/// needs another thread.
/// With `inherited`, the conflicts in the chain came from beneath it, so
/// they do not make its revisions unfinished.
fn one_chain(
    thread: &Known,
    graph: &Graph,
    at: &str,
    set: &HashSet<String>,
    inherited: bool,
) -> Chain {
    // jj lists each commit before its parents, so `@` comes first.
    let revisions: Vec<Revision> = graph
        .order
        .iter()
        .filter(|commit| set.contains(*commit))
        .map(|commit| {
            let node = &graph.nodes[commit];
            let working = commit == at;
            Revision {
                commit: commit.clone(),
                change: node.change.clone(),
                title: node.title.clone(),
                described: node.described,
                empty: node.empty,
                conflict: node.conflict && !inherited,
                files: node.files.clone(),
                working,
                finished: !working
                    && node.described
                    && !node.empty
                    && (!node.conflict || inherited),
            }
        })
        .collect();

    let diverged = shape_problem(thread, graph, set);
    let sits_on = lowest(graph, set).and_then(|low| graph.nodes[&low].parents.first().cloned());
    // The graph leaves out what is below trunk, apart from a few commits
    // kiki names. A parent of the chain that the graph lacks is below
    // trunk, since every other ancestor of a working revision is in it.
    let sits_on_trunk = sits_on
        .as_ref()
        .is_some_and(|commit| graph.nodes.get(commit).is_none_or(|node| node.in_trunk));

    // Walk up from the base. An empty revision blocks nothing; the first
    // one that is neither finished nor empty ends the finished part.
    let mut tip_at = revisions.len();
    let mut finished = 0;
    for (index, revision) in revisions.iter().enumerate().rev() {
        if revision.working {
            break;
        }
        if revision.finished {
            finished += 1;
            tip_at = index;
        } else if !revision.empty {
            break;
        }
    }
    let mut tip = revisions
        .get(tip_at)
        .map(|rev| (rev.commit.clone(), rev.change.clone()));
    let mut unfinished_files: BTreeSet<String> = revisions[..tip_at]
        .iter()
        .flat_map(|revision| revision.files.iter().cloned())
        .collect();

    // "A tip that seems to go backward" (`03-threads.md#finished-revisions`):
    // an agent ran `jj edit r1`, so `r2` is above `@`. While `r2` is still
    // visible and not below `@`, it stays the tip. Only an abandoned `r2`
    // lowers it.
    let mut tip_above = false;
    if let Some(remembered) =
        graph.follow(thread.tip_commit.as_deref(), thread.tip_change.as_deref())
        && !set.contains(&remembered)
        && !graph.nodes[&remembered].in_trunk
        && !graph.ancestors(at, &HashSet::new()).contains(&remembered)
    {
        tip_above = true;
        finished = finished.max(1);
        tip = Some((remembered.clone(), graph.nodes[&remembered].change.clone()));
        // Everything below `@` is under that tip too.
        unfinished_files.clear();
    }

    let conflicted = revisions.iter().any(|revision| revision.conflict);
    let tip_commit = tip.as_ref().map(|(commit, _)| commit.as_str());
    let bookmark = bookmark_of(thread, graph, tip_commit);
    Chain {
        head: Some((at.to_string(), graph.nodes[at].change.clone())),
        tip_change: tip.as_ref().map(|(_, change)| change.clone()),
        tip: tip.map(|(commit, _)| commit),
        tip_above,
        finished,
        unfinished_files,
        conflicted,
        diverged,
        sits_on,
        sits_on_trunk,
        landed_in: None,
        bookmark,
        held_by_parent: false,
        stale: false,
        revisions,
        seen: (
            thread.tip_commit.clone(),
            thread.tip_change.clone(),
            thread.bookmark_commit.clone(),
        ),
    }
}

/// A merge, a second root, or a change id with two visible copies.
fn shape_problem(thread: &Known, graph: &Graph, set: &HashSet<String>) -> Option<String> {
    // Walk in jj's order, so the newest problem is named first.
    let in_order = graph.order.iter().filter(|commit| set.contains(*commit));
    for commit in in_order.clone() {
        if graph.nodes[commit].parents.len() > 1 {
            return Some(format!("merge revision {}", short(commit)));
        }
    }
    let roots: Vec<&String> = in_order
        .clone()
        .filter(|commit| {
            !graph.nodes[*commit]
                .parents
                .iter()
                .any(|parent| set.contains(parent))
        })
        .collect();
    if roots.len() > 1 {
        return Some(format!(
            "second root: {} and {} both start the chain",
            short(roots[0]),
            short(roots[1])
        ));
    }
    if let Some(low) = roots.first() {
        let on_root = graph.nodes[*low].parents.iter().any(|p| p == ROOT);
        if on_root && thread.synced_base != ROOT {
            return Some(format!(
                "second root: {} sits on jj's root commit, not on the base",
                short(low)
            ));
        }
    }
    for commit in in_order {
        let own_copy = thread.open_update
            && graph.nodes[commit]
                .workspaces
                .contains(&thread.workspace_name);
        if graph.nodes[commit].divergent && !own_copy {
            return Some(format!(
                "change {} has two visible copies; one is {}",
                short(&graph.nodes[commit].change),
                short(commit)
            ));
        }
    }
    None
}

/// The lowest revision of a straight chain.
fn lowest(graph: &Graph, set: &HashSet<String>) -> Option<String> {
    graph
        .order
        .iter()
        .rev()
        .find(|commit| set.contains(*commit))
        .cloned()
}

/// The checks that compare two threads: a revision that belongs to another
/// thread, and a child sitting on its parent's unfinished work. Returns
/// the reasons that make threads diverged, and the children that wait for
/// their parent instead.
fn cross_check(
    threads: &[Known],
    graph: &Graph,
    sets: &HashMap<String, HashSet<String>>,
    chains: &Chains,
) -> (Vec<(String, String)>, Vec<String>) {
    let mut reasons = Vec::new();
    let mut held = Vec::new();
    // Revisions below `detached_at_commit` came from the old parent of a
    // detached thread, so they are known and not foreign
    // (`03-threads.md#detaching`).
    let known_below = |thread: &Known| -> HashSet<String> {
        let Some(at) = graph.follow(thread.detached_at_commit.as_deref(), None) else {
            return HashSet::new();
        };
        let mut below = graph.ancestors(&at, &HashSet::new());
        below.remove(&at);
        below
    };
    // A thread's anchors are what kiki saw of it: its `@` and its
    // remembered tip. A revision that holds another thread's anchor is that
    // thread's work.
    let anchors = |thread: &Known| -> HashSet<String> {
        let mut found = HashSet::new();
        found.extend(graph.working(&thread.workspace_name).map(str::to_string));
        found.extend(graph.follow(thread.tip_commit.as_deref(), thread.tip_change.as_deref()));
        found
    };
    for (index, one) in threads.iter().enumerate() {
        let Some(one_set) = sets.get(&one.thread_id) else {
            continue;
        };
        for other in &threads[index + 1..] {
            let Some(other_set) = sets.get(&other.thread_id) else {
                continue;
            };
            let (one_known, other_known) = (known_below(one), known_below(other));
            let shared: Vec<&String> = graph
                .order
                .iter()
                .filter(|commit| {
                    one_set.contains(*commit)
                        && other_set.contains(*commit)
                        && !one_known.contains(*commit)
                        && !other_known.contains(*commit)
                })
                .collect();
            let Some(first) = shared.first() else {
                continue;
            };
            // Who owns the shared revisions? The thread whose anchor they
            // hold. If both or neither, kiki cannot tell, so both stop.
            let one_holds_other = shared.iter().any(|c| anchors(other).contains(*c));
            let other_holds_one = shared.iter().any(|c| anchors(one).contains(*c));
            let belongs = |owner: &Known| {
                format!("revision {} belongs to thread {}", short(first), owner.slug)
            };
            match (one_holds_other, other_holds_one) {
                (true, false) => reasons.push((one.thread_id.clone(), belongs(other))),
                (false, true) => reasons.push((other.thread_id.clone(), belongs(one))),
                _ => {
                    for (thread, with) in [(one, other), (other, one)] {
                        reasons.push((
                            thread.thread_id.clone(),
                            format!("revision {} is also in thread {}", short(first), with.slug),
                        ));
                    }
                }
            }
        }
    }

    // A child must sit on its parent's finished work, or below it.
    for thread in threads {
        let (Some(chain), Some(parent)) = (
            chains.get(&thread.thread_id),
            thread
                .parent_id
                .as_deref()
                .and_then(|id| threads.iter().find(|t| t.thread_id == id)),
        ) else {
            continue;
        };
        let (Some(on), Some(parent_chain)) = (&chain.sits_on, chains.get(&parent.thread_id)) else {
            continue;
        };
        let Some(at) = parent_chain.revisions.iter().position(|r| &r.commit == on) else {
            continue;
        };
        let tip_at = parent_chain
            .tip
            .as_ref()
            .and_then(|tip| parent_chain.revisions.iter().position(|r| &r.commit == tip))
            .unwrap_or(parent_chain.revisions.len());
        // `tip_above` keeps the remembered tip, which is not in the list;
        // the whole list is then below it.
        if at < tip_at && !parent_chain.tip_above {
            // The child sits on a rewrite of the base it last synced to,
            // and that base was finished. jj rebuilt it, and something
            // beneath it, such as a conflict from the parent's own update,
            // is no longer finished. The child waits for the parent to fix
            // it (`05-cascade.md#a-conflict-in-the-middle`). A base that was
            // never finished still makes it diverged.
            let was_finished = graph
                .nodes
                .get(&thread.synced_base)
                .is_some_and(|old| old.described && !old.empty && !old.conflict);
            if *on != thread.synced_base
                && graph.nodes[on].change == thread.base_change
                && was_finished
            {
                held.push(thread.thread_id.clone());
                continue;
            }
            reasons.push((
                thread.thread_id.clone(),
                format!(
                    "it sits on {} of {}, which was never finished there",
                    short(on),
                    parent.slug
                ),
            ));
        }
    }
    (reasons, held)
}

/// Where the thread's bookmark stands. `tip` is the finished tip, or
/// `None` for the base.
fn bookmark_of(thread: &Known, graph: &Graph, tip: Option<&str>) -> Bookmark {
    let Some(name) = &thread.bookmark else {
        return Bookmark::None;
    };
    let conflicted = format!("{name}?");
    let mut at = Vec::new();
    let mut conflict = false;
    for commit in &graph.order {
        let node = &graph.nodes[commit];
        if node.hidden {
            continue;
        }
        if node.bookmarks.iter().any(|b| b == name) {
            at.push(commit.clone());
        } else if node.bookmarks.iter().any(|b| b == &conflicted) {
            at.push(commit.clone());
            conflict = true;
        }
    }
    at.dedup();
    let [only] = at.as_slice() else {
        return if at.is_empty() {
            Bookmark::Gone
        } else {
            Bookmark::Moved { at }
        };
    };
    if conflict {
        return Bookmark::Moved { at };
    }
    let ours = match thread.bookmark_commit.as_deref() {
        Some(put) if put == only => true,
        // jj carried it along when it rewrote that revision.
        Some(put) => graph
            .nodes
            .get(put)
            .is_some_and(|node| node.hidden && node.change == graph.nodes[only].change),
        None => false,
    };
    // Already on the tip: kiki moved it and died before it wrote that
    // down, or someone put it just where kiki would have.
    let base = graph.follow(Some(&thread.synced_base), Some(&thread.base_change));
    let on_tip = tip.or(base.as_deref()) == Some(only.as_str());
    if ours || on_tip {
        Bookmark::Ours { at: only.clone() }
    } else {
        Bookmark::Moved { at }
    }
}

/// Saves what catch-up saw of each chain in the thread rows, with one
/// event for each change, inside catch-up's own transaction
/// (`docs/reference/book/13-architecture/op-log-watcher.md#what-catch-up-does`).
///
/// A diverged chain cannot be read safely, so its tip and bookmark stay as
/// they were. Returns false, and writes nothing, if a row changed since
/// the chains were read; the caller then reads again.
pub(crate) fn record(
    tx: &Transaction<'_>,
    repo_id: &str,
    now: i64,
    chains: &Chains,
) -> Result<bool, Failure> {
    // Check every row first, so a changed one leaves nothing half saved.
    let mut rows = Vec::new();
    for (thread_id, chain) in chains {
        let row = tx
            .query_row(
                "SELECT lifecycle, tip_commit, tip_change, bookmark_commit, diverged
                 FROM threads WHERE thread_id = ?1",
                [thread_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        (row.get(1)?, row.get(2)?, row.get(3)?),
                        row.get::<_, Option<String>>(4)?,
                    ))
                },
            )
            .optional()
            .map_err(db("read a thread"))?;
        let Some((lifecycle, seen, diverged)) = row else {
            continue;
        };
        if seen != chain.seen {
            return Ok(false);
        }
        if matches!(lifecycle.as_str(), "active" | "proposed" | "arrived") {
            rows.push((thread_id, chain, diverged));
        }
    }

    for (thread_id, chain, was_diverged) in rows {
        let event = |kind: &str, level: &str, detail| {
            record_event(
                tx,
                &Event {
                    at: now,
                    repo_id: Some(repo_id),
                    thread_id: Some(thread_id),
                    actor: "kiki",
                    kind,
                    level,
                    detail,
                },
            )
        };
        let (head, head_change) = chain.head.clone().unzip();
        tx.execute(
            "UPDATE threads SET head_commit = ?1, head_change = ?2, conflicted = ?3,
               diverged = ?4
             WHERE thread_id = ?5",
            rusqlite::params![
                head,
                head_change,
                chain.conflicted,
                chain.diverged,
                thread_id
            ],
        )
        .map_err(db("save a thread's chain"))?;
        match (&was_diverged, &chain.diverged) {
            (None, Some(reason)) => event("diverged", "loud", json!({ "reason": reason }))?,
            (Some(reason), None) => event("diverged_cleared", "silent", json!({ "was": reason }))?,
            _ => 0,
        };
        if chain.diverged.is_some() {
            continue;
        }

        let (old_tip, old_change, old_bookmark) = &chain.seen;
        // A new tip has not been tested for a landing, so its test starts
        // again from the base (`13-architecture/schema.md#threads`).
        tx.execute(
            "UPDATE threads SET tip_commit = ?1, tip_change = ?2, unfinished = ?3,
               landing_seen = CASE WHEN tip_commit IS ?1 THEN landing_seen ELSE NULL END
             WHERE thread_id = ?4",
            rusqlite::params![
                chain.tip,
                chain.tip_change,
                chain.unfinished_files.len() as i64,
                thread_id
            ],
        )
        .map_err(db("save a thread's finished tip"))?;
        if chain.tip_change != *old_change {
            // Raised: the old tip is now below the new one, or there was
            // none. Anything else, such as an abandoned tip, only moved it.
            let raised = chain.tip.as_ref().is_some_and(|tip| {
                let at = chain.revisions.iter().position(|r| &r.commit == tip);
                old_change.is_none()
                    || at.is_some_and(|at| {
                        chain.revisions[at + 1..]
                            .iter()
                            .any(|r| Some(&r.change) == old_change.as_ref())
                    })
            });
            let kind = if raised {
                "revision_finished"
            } else {
                "finished_tip_moved"
            };
            let title = chain
                .tip
                .as_ref()
                .and_then(|tip| chain.revisions.iter().find(|r| &r.commit == tip))
                .map(|r| r.title.clone());
            event(
                kind,
                "silent",
                json!({
                    "tip": chain.tip,
                    "change": chain.tip_change,
                    "title": title,
                    "from": old_tip,
                }),
            )?;
        }
        // jj carried kiki's bookmark along a rewrite, or kiki moved it and
        // died before it saved where: either way, it is kiki's, here.
        if let Bookmark::Ours { at } = &chain.bookmark
            && Some(at) != old_bookmark.as_ref()
        {
            tx.execute(
                "UPDATE threads SET bookmark_commit = ?1 WHERE thread_id = ?2",
                rusqlite::params![at, thread_id],
            )
            .map_err(db("save where the bookmark is"))?;
        }
    }
    Ok(true)
}

/// The first 8 characters of an id, as kiki shows them.
pub fn short(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

/// A workspace or bookmark name as a jj revset string, so any character in
/// it is safe.
pub(crate) fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
}

/// A bookmark move that catch-up found due: kiki's own bookmark, behind
/// the finished tip.
#[derive(Debug, Clone)]
pub struct Due {
    pub thread_id: String,
    pub bookmark: String,
    pub from: String,
    pub to: String,
}

/// Whether kiki should move this thread's bookmark forward to its tip:
/// the bookmark is kiki's, the chain is straight, and the tip is above
/// where the bookmark is.
pub fn due_move(thread_id: &str, bookmark: Option<&str>, chain: &Chain) -> Option<Due> {
    let (Some(name), Bookmark::Ours { at }, Some(tip), None) = (
        bookmark,
        &chain.bookmark,
        chain.tip.as_ref(),
        &chain.diverged,
    ) else {
        return None;
    };
    if at == tip || chain.tip_above {
        return None;
    }
    // Forward only: the bookmark must be below the tip, in the chain or
    // at its base.
    let tip_at = chain.revisions.iter().position(|r| &r.commit == tip)?;
    let below = chain.revisions[tip_at..].iter().any(|r| &r.commit == at)
        || chain.sits_on.as_deref() == Some(at.as_str())
        || !chain.revisions.iter().any(|r| &r.commit == at);
    below.then(|| Due {
        thread_id: thread_id.to_string(),
        bookmark: name.to_string(),
        from: at.clone(),
        to: tip.clone(),
    })
}

/// Moves kiki's bookmark of a thread forward to its finished tip, as
/// `kk done` would after `jj commit` (`docs/reference/book/03-threads.md#finishing-work`).
///
/// It takes the thread lock and the repo lock. Then it reads jj again at
/// the newest operation, so it acts on what is true now, not on an earlier
/// look. If the bookmark is no longer kiki's, or the tip
/// changed, it does nothing. Returns whether it moved the bookmark.
///
/// A crash between the jj command and the saved row is safe: the next
/// catch-up sees the bookmark on the tip and takes it as kiki's.
pub fn move_bookmark(
    cx: &Context<'_>,
    store: &mut Store,
    repo: &Repo,
    due: &Due,
) -> Result<bool, Failure> {
    let depth = crate::operations::depth(store, &due.thread_id)?;
    let mut held = Held::new(&cx.locks);
    match held.thread(&due.thread_id, depth, CATCH_UP_WAIT) {
        Ok(()) => {}
        Err(Taken::Busy) => return Ok(false),
        Err(Taken::Failed(failure)) => return Err(failure),
    }
    match held.repo(&repo.repo_id, CATCH_UP_WAIT) {
        Ok(()) => {}
        Err(Taken::Busy) => return Ok(false),
        Err(Taken::Failed(failure)) => return Err(failure),
    }
    let heads = jj::list_op_heads(&repo.op_heads_path)
        .map_err(|problem| Failure::outside("jj_unreadable", problem))?;
    let [op] = heads.as_slice() else {
        return Ok(false);
    };
    let lifecycle: Option<String> = store
        .reader()
        .query_row(
            "SELECT lifecycle FROM threads WHERE thread_id = ?1",
            [&due.thread_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("read a thread"))?;
    if lifecycle.as_deref() != Some("active") {
        return Ok(false);
    }
    let Some(chain) = read_thread(cx, store.reader(), &repo.root_path, op, &due.thread_id)? else {
        return Ok(false);
    };
    let still = due_move(&due.thread_id, Some(&due.bookmark), &chain);
    if still
        .as_ref()
        .is_none_or(|now| now.from != due.from || now.to != due.to)
    {
        return Ok(false);
    }
    cx.stop("chain.move_bookmark:before");
    set_bookmark(
        cx,
        &repo.root_path,
        &due.bookmark,
        &due.to,
        false,
        &held.fds(),
    )?;
    cx.stop("chain.move_bookmark:after");
    held.release_repo();
    let now = cx.now();
    store.write(|tx| {
        let changed = tx
            .execute(
                "UPDATE threads SET bookmark_commit = ?1 WHERE thread_id = ?2
                   AND bookmark IS ?3",
                rusqlite::params![due.to, due.thread_id, due.bookmark],
            )
            .map_err(db("save where the bookmark is"))?;
        if changed > 0 {
            record_event(
                tx,
                &Event {
                    at: now,
                    repo_id: Some(&repo.repo_id),
                    thread_id: Some(&due.thread_id),
                    actor: "kiki",
                    kind: "bookmark_moved",
                    level: "silent",
                    detail: json!({
                        "bookmark": due.bookmark,
                        "from": due.from,
                        "to": due.to,
                    }),
                },
            )?;
        }
        Ok(())
    })?;
    Ok(true)
}

/// Points a bookmark at `commit` with jj, without saving any folder.
/// `backwards` lets it move down or sideways, as putting back a bookmark
/// that someone moved may need.
pub fn set_bookmark(
    cx: &Context<'_>,
    root: &Path,
    name: &str,
    commit: &str,
    backwards: bool,
    locks: &[RawFd],
) -> Result<(), Failure> {
    let mut args = vec![
        "--ignore-working-copy",
        "bookmark",
        "set",
        name,
        "-r",
        commit,
    ];
    if backwards {
        args.push("--allow-backwards");
    }
    cx.outside
        .jj
        .run(root, &args, locks)
        .map_err(|error| error.into_failure("jj_failed"))?;
    Ok(())
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
