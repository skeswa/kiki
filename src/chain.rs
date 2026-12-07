//! Finds a thread's owned chain and its finished tip, from jj's graph of
//! revisions. See `docs/reference/book/03-threads.md#revisions`.
//!
//! The owned chain runs from just above the thread's base up to its
//! working revision, `@`. Like a stack of plates, each revision sits on
//! the one below. A finished revision has a description, has content, has
//! no conflict, and sits below `@`. The finished tip is the newest finished
//! revision with no unfinished one beneath it; with none, it is the base.
//!
//! This build reads the chain only to show it (`kk ls`, `kk status`, and
//! `kk log`). It reads one exact jj operation and never saves files, so
//! looking changes nothing (`docs/reference/book/02-invariants.md#looking-changes-nothing`).
//! Following rewrites by change id, and a parent thread's chain, come with
//! child threads in Stage 2.

use std::collections::BTreeSet;
use std::path::Path;

use crate::failure::Failure;
use crate::operations::Context;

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

/// A thread's owned chain, read at one jj operation.
#[derive(Debug, Clone)]
pub struct Chain {
    /// From `@` down to just above the base.
    pub revisions: Vec<Revision>,
    /// The finished tip's commit, or `None` when it is the base.
    pub tip: Option<String>,
    /// How many finished revisions are at or below the tip.
    pub finished: usize,
    /// Files with content above the finished tip, `@` included.
    pub unfinished_files: BTreeSet<String>,
    /// Some revision of the chain has a conflict.
    pub conflicted: bool,
    /// Why the chain cannot be read as one straight line, if it cannot:
    /// a merge or a second root.
    pub diverged: Option<String>,
}

/// The fields of one revision line, joined with a tab. The files are
/// joined with the "unit separator" character, which no path holds.
const TEMPLATE: &str = r#"commit_id ++ "\t" ++ change_id ++ "\t" ++ empty ++ "\t" ++ conflict ++ "\t" ++ if(description, "1", "0") ++ "\t" ++ parents.len() ++ "\t" ++ diff.files().map(|f| f.path()).join("\x1f") ++ "\t" ++ description.first_line() ++ "\n""#;

/// Reads the chain of the workspace named `workspace`, whose base is
/// `base`, in the repo at `root`, as jj saw it at operation `op`.
pub fn read(
    cx: &Context<'_>,
    root: &Path,
    op: &str,
    base: &str,
    workspace: &str,
) -> Result<Chain, Failure> {
    let revset = format!("::{}@ ~ ::{base}", quote(workspace));
    let output = cx
        .outside
        .jj
        .read_at(
            root,
            op,
            &["log", "--no-graph", "-r", &revset, "-T", TEMPLATE],
        )
        .map_err(|error| error.into_failure("jj_failed"))?;
    let mut revisions = Vec::new();
    let mut merges = false;
    for line in output.stdout_text().lines() {
        let fields: Vec<&str> = line.splitn(8, '\t').collect();
        let [
            commit,
            change,
            empty,
            conflict,
            described,
            parents,
            files,
            title,
        ] = fields[..]
        else {
            return Err(Failure::outside(
                "jj_unreadable",
                format!("could not read jj's list of revisions: {line:?}"),
            ));
        };
        merges |= parents != "1";
        revisions.push(Revision {
            commit: commit.to_string(),
            change: change.to_string(),
            title: title.to_string(),
            described: described == "1",
            empty: empty == "true",
            conflict: conflict == "true",
            files: files
                .split('\u{1f}')
                .filter(|path| !path.is_empty())
                .map(str::to_string)
                .collect(),
            working: false,
            finished: false,
        });
    }
    // jj lists the newest first, so `@` comes first.
    if let Some(first) = revisions.first_mut() {
        first.working = true;
    }
    for revision in &mut revisions {
        revision.finished =
            !revision.working && revision.described && !revision.empty && !revision.conflict;
    }

    // Walk up from the base. An empty revision blocks nothing; the first
    // one that is neither finished nor empty ends the finished part.
    let mut tip = None;
    let mut finished = 0;
    let mut tip_at = revisions.len();
    for (at, revision) in revisions.iter().enumerate().rev() {
        if revision.working {
            break;
        }
        if revision.finished {
            tip = Some(revision.commit.clone());
            finished += 1;
            tip_at = at;
        } else if !revision.empty {
            break;
        }
    }
    let unfinished_files = revisions[..tip_at]
        .iter()
        .flat_map(|revision| revision.files.iter().cloned())
        .collect();
    let conflicted = revisions.iter().any(|revision| revision.conflict);
    let diverged = merges.then(|| "the chain holds a merge revision".to_string());
    Ok(Chain {
        revisions,
        tip,
        finished,
        unfinished_files,
        conflicted,
        diverged,
    })
}

/// A workspace name as a jj revset string, so any character in it is safe.
pub(crate) fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
}
