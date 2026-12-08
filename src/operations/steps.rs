//! Steps that several kinds of operation share.
//!
//! Each answers the book's question "already done if ..." from
//! `docs/reference/book/13-architecture/op-log-watcher.md#finishing-interrupted-work`.
//!
//! These jj commands use `--ignore-working-copy`, so jj does not save
//! ("snapshot") anyone's files while it runs: they change only jj's
//! records, never a folder.

use std::os::fd::RawFd;

use serde_json::{Value, json};

use super::{Context, OperationRow, Step};
use crate::failure::Failure;

/// Removes a workspace from jj's list (`jj workspace forget`). The folder
/// itself is left alone. Already done if jj does not list it.
///
/// The plan names it as `workspace_name`.
pub struct ForgetWorkspace;

impl Step for ForgetWorkspace {
    fn before(&self, _cx: &Context<'_>, op: &OperationRow) -> Result<Value, Failure> {
        let name = text(&op.plan, "workspace_name")?;
        Ok(json!({ "workspace": name }))
    }

    fn run(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        before: &Value,
        locks: &[RawFd],
    ) -> Result<Value, Failure> {
        let name = text(before, "workspace")?;
        if !workspaces(cx, op, locks)?.contains(&name) {
            return Ok(json!({ "forgotten": false }));
        }
        cx.outside
            .jj
            .run(
                &op.root_path,
                &["--ignore-working-copy", "workspace", "forget", &name],
                locks,
            )
            .map_err(|error| error.into_failure("jj"))?;
        Ok(json!({ "forgotten": true }))
    }

    fn check(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        before: &Value,
    ) -> Result<Option<Value>, Failure> {
        let name = text(before, "workspace")?;
        Ok((!workspaces(cx, op, &[])?.contains(&name)).then(|| json!({ "forgotten": true })))
    }

    fn undo(
        &self,
        _cx: &Context<'_>,
        _op: &OperationRow,
        _before: &Value,
        _locks: &[RawFd],
    ) -> Result<(), Failure> {
        // Forgetting comes after the point of no return in every operation
        // that uses it, so it is never undone.
        Err(Failure::failed(
            "cannot_undo",
            "a forgotten workspace is not added back by an undo",
        ))
    }
}

/// Deletes a local bookmark, or moves a kept one onto the kept work, but
/// only if it is still at the commit where kiki put it. If someone moved
/// it, it is theirs now, and kiki leaves it. Remote branches are never
/// touched. Already done if it is gone, or already at the kept work.
///
/// The plan names the bookmark to delete as `bookmark`, or the one to keep
/// as `kept_bookmark` with the kept work's newest revision as `tip`, and
/// where kiki put it as `bookmark_commit`. A close that keeps work keeps
/// "the revisions and the bookmark"
/// (`docs/reference/book/03-threads.md#closing-a-thread`), and a bookmark left at
/// the base would point at none of that work. A plan with no bookmark
/// makes this step do nothing.
pub struct DeleteBookmark;

impl Step for DeleteBookmark {
    fn before(&self, _cx: &Context<'_>, op: &OperationRow) -> Result<Value, Failure> {
        Ok(json!({
            "bookmark": op.plan["bookmark"],
            "commit": op.plan["bookmark_commit"],
            "kept": op.plan["kept_bookmark"],
            "tip": op.plan["tip"],
        }))
    }

    fn run(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        before: &Value,
        locks: &[RawFd],
    ) -> Result<Value, Failure> {
        if let (Some(name), Some(tip)) = (before["kept"].as_str(), before["tip"].as_str()) {
            let pattern = format!("exact:{name}");
            return match bookmark_target(cx, op, &pattern, locks)? {
                None => Ok(json!({ "deleted": false, "reason": "gone" })),
                Some(target) if target == tip => Ok(json!({ "deleted": false, "moved_to": tip })),
                Some(target) if Some(target.as_str()) != before["commit"].as_str() => {
                    Ok(json!({ "deleted": false, "reason": "moved", "at": target }))
                }
                Some(_) => {
                    cx.outside
                        .jj
                        .run(
                            &op.root_path,
                            &["--ignore-working-copy", "bookmark", "set", name, "-r", tip],
                            locks,
                        )
                        .map_err(|error| error.into_failure("jj"))?;
                    Ok(json!({ "deleted": false, "moved_to": tip }))
                }
            };
        }
        let Some(name) = before["bookmark"].as_str() else {
            return Ok(json!({ "deleted": false, "reason": "no bookmark" }));
        };
        let pattern = format!("exact:{name}");
        match bookmark_target(cx, op, &pattern, locks)? {
            None => Ok(json!({ "deleted": false, "reason": "gone" })),
            Some(target) if Some(target.as_str()) != before["commit"].as_str() => {
                Ok(json!({ "deleted": false, "reason": "moved", "at": target }))
            }
            Some(_) => {
                cx.outside
                    .jj
                    .run(
                        &op.root_path,
                        &["--ignore-working-copy", "bookmark", "delete", &pattern],
                        locks,
                    )
                    .map_err(|error| error.into_failure("jj"))?;
                Ok(json!({ "deleted": true }))
            }
        }
    }

    fn check(
        &self,
        cx: &Context<'_>,
        op: &OperationRow,
        before: &Value,
    ) -> Result<Option<Value>, Failure> {
        if let (Some(name), Some(tip)) = (before["kept"].as_str(), before["tip"].as_str()) {
            let at = bookmark_target(cx, op, &format!("exact:{name}"), &[])?;
            return Ok(
                (at.as_deref() == Some(tip)).then(|| json!({ "deleted": false, "moved_to": tip }))
            );
        }
        let Some(name) = before["bookmark"].as_str() else {
            return Ok(Some(json!({ "deleted": false, "reason": "no bookmark" })));
        };
        let gone = bookmark_target(cx, op, &format!("exact:{name}"), &[])?.is_none();
        Ok(gone.then(|| json!({ "deleted": true })))
    }

    fn undo(
        &self,
        _cx: &Context<'_>,
        _op: &OperationRow,
        _before: &Value,
        _locks: &[RawFd],
    ) -> Result<(), Failure> {
        Err(Failure::failed(
            "cannot_undo",
            "a deleted bookmark is not made again by an undo",
        ))
    }
}

/// The names of the workspaces jj lists now.
fn workspaces(
    cx: &Context<'_>,
    op: &OperationRow,
    locks: &[RawFd],
) -> Result<Vec<String>, Failure> {
    let output = cx
        .outside
        .jj
        .run(
            &op.root_path,
            &[
                "--ignore-working-copy",
                "workspace",
                "list",
                "-T",
                r#"name ++ "\n""#,
            ],
            locks,
        )
        .map_err(|error| error.into_failure("jj"))?;
    Ok(output.stdout_text().lines().map(str::to_string).collect())
}

/// Where a local bookmark points now, or `None` if there is none. A
/// conflicted bookmark points to several commits, so it reads as
/// `conflicted`, which matches no commit.
fn bookmark_target(
    cx: &Context<'_>,
    op: &OperationRow,
    pattern: &str,
    locks: &[RawFd],
) -> Result<Option<String>, Failure> {
    let output = cx
        .outside
        .jj
        .run(
            &op.root_path,
            &[
                "--ignore-working-copy",
                "bookmark",
                "list",
                pattern,
                "-T",
                r#"if(!remote, if(normal_target, normal_target.commit_id(), "conflicted") ++ "\n")"#,
            ],
            locks,
        )
        .map_err(|error| error.into_failure("jj"))?;
    Ok(output.stdout_text().lines().next().map(str::to_string))
}

fn text(value: &Value, key: &str) -> Result<String, Failure> {
    value[key]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| Failure::failed("bad_plan", format!("the operation's plan has no {key}")))
}
