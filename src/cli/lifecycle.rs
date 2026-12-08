//! `kk close`, `kk resume`, `kk inbox`, `kk approve`, and `kk trash`: the
//! commands that end, bring back, and mend threads. The rules are in
//! `docs/reference/book/09-commands.md`, and the work is done in
//! [`crate::thread`] and [`crate::cleanup`].

use serde_json::json;

use super::{Output, Started, begin, confirm, tilde};
use crate::caller;
use crate::cleanup::{restore, trash};
use crate::failure::Failure;
use crate::operations::{self, Outcome};
use crate::outside::Outside;
use crate::outside::clock::utc_text;
use crate::thread::close::{self, Request};

/// `kk close`.
///
/// `asker` answers its question: the terminal for the command, or a card
/// in the TUI.
pub(crate) fn close(
    outside: &Outside,
    asker: &mut dyn confirm::Asker,
    request: &Request,
) -> Result<Output, Failure> {
    let Started { cx, mut store, cwd } = begin(outside)?;
    let mut ask = |plan: &str, question: &str, flag: Option<&str>| asker.ask(plan, question, flag);
    let closed = close::close(&cx, &mut store, &cwd, request, &mut ask)?;
    super::warn(&closed.warnings);
    match closed.how.as_str() {
        "proposed" | "folded" | "cancelled" => return Ok(arriving(&closed)),
        "closing" => return Ok(closing(&closed)),
        _ => {}
    }
    let mut lines = vec![match closed.how.as_str() {
        "kept" => format!(
            "kept      {} finished revision(s){}",
            closed.kept.len(),
            closed
                .bookmark
                .as_ref()
                .map_or_else(String::new, |b| format!(" and bookmark {b}"))
        ),
        "unfinished_only" => format!(
            "kept      {} unfinished revision(s) in jj",
            closed.unfinished.len()
        ),
        "arrived" => "closed    its work is on trunk".to_string(),
        _ => "closed    it had no changes".to_string(),
    }];
    if closed.how == "kept" && !closed.unfinished.is_empty() {
        lines.push(format!(
            "kept      {} unfinished revision(s) in jj",
            closed.unfinished.len()
        ));
    }
    if let Some(path) = &closed.trash_path {
        let until = closed
            .delete_after
            .map(|day| format!(" (until {})", &utc_text(day)[..10]))
            .unwrap_or_default();
        lines.push(format!("trash     {}{until}", tilde(path)));
    }
    Ok(Output {
        json: json!({
            "thread_id": closed.thread_id,
            "name": closed.name,
            "lifecycle": "closed",
            "how": closed.how,
            "kept": closed.kept,
            "unfinished": closed.unfinished,
            "bookmark": closed.bookmark,
            "trash_path": closed.trash_path,
            "delete_after": closed.delete_after.map(utc_text),
        }),
        text: lines.join("\n"),
    })
}

/// What `kk close` prints when kept work waits for its children to move
/// off it (`docs/reference/book/03-threads.md#closing-a-thread`).
fn closing(closed: &close::Closed) -> Output {
    let onto = closed
        .moving_onto
        .as_deref()
        .map(|base| format!(" onto {}", close::short(base)))
        .unwrap_or_default();
    let mut lines = vec![format!(
        "closing   {} waits for {} to move off it{onto}",
        closed.name,
        closed.moving.join(", ")
    )];
    if !closed.kept.is_empty() {
        lines.push(format!(
            "keeps     {} finished revision(s){}",
            closed.kept.len(),
            closed
                .bookmark
                .as_ref()
                .map_or_else(String::new, |b| format!(" and bookmark {b}"))
        ));
    }
    lines.push("then      its folder goes to the trash".to_string());
    Output {
        json: json!({
            "thread_id": closed.thread_id,
            "name": closed.name,
            "lifecycle": "closing",
            "how": "kept",
            "kept": closed.kept,
            "unfinished": closed.unfinished,
            "bookmark": closed.bookmark,
            "moving": closed.moving,
            "moving_onto": closed.moving_onto,
        }),
        text: lines.join("\n"),
    }
}

/// What `kk close` prints when the thread was proposed, folded, or its
/// close cancelled (`docs/reference/book/09-commands.md#kk-close`).
fn arriving(closed: &close::Closed) -> Output {
    let proposal = closed.proposal.clone().unwrap_or(serde_json::Value::Null);
    let target = proposal["target"].as_str().unwrap_or("trunk").to_string();
    let tip = proposal["tip"].as_str().unwrap_or_default();
    let revisions = proposal["revisions"].as_u64().unwrap_or(0);
    let mut lines = Vec::new();
    let lifecycle = match closed.how.as_str() {
        "folded" => {
            let folded = closed.folded.clone().unwrap_or_default();
            lines.push(format!(
                "folded    {}, {revisions} revision(s), into {target}",
                close::short(tip)
            ));
            lines.push(format!(
                "before    {target} was {}, {} was {}",
                close::short(folded["parent_old_tip"].as_str().unwrap_or_default()),
                closed.name,
                close::short(tip)
            ));
            if let Some(path) = &closed.trash_path {
                let until = closed
                    .delete_after
                    .map(|day| format!(" (until {})", &utc_text(day)[..10]))
                    .unwrap_or_default();
                lines.push(format!("trash     {}{until}", tilde(path)));
            }
            "arrived"
        }
        "cancelled" => {
            lines.push(format!(
                "cancelled {} is active again and no longer wants to arrive",
                closed.name
            ));
            "active"
        }
        _ => {
            lines.push(format!(
                "proposed  {}, {revisions} revision(s), onto {target}",
                close::short(tip)
            ));
            let checks = proposal["checks"].as_array().cloned().unwrap_or_default();
            let running = checks
                .iter()
                .filter(|check| check["state"] == "waiting" || check["state"] == "running")
                .count();
            let state = proposal["state"].as_str().unwrap_or_default();
            if !checks.is_empty() {
                let names: Vec<&str> = checks
                    .iter()
                    .filter_map(|check| check["command"].as_str())
                    .collect();
                lines.push(format!(
                    "gates     {running} of {} check(s) running: {}",
                    checks.len(),
                    names.join(", ")
                ));
            }
            match state {
                "waiting_approval" => {
                    lines.push(format!(
                        "next      the owner runs kk approve {}",
                        closed.name
                    ));
                }
                _ if proposal["pr_url"].is_string() => {
                    lines.push(format!(
                        "review    the pull request {}",
                        proposal["pr_url"].as_str().unwrap_or_default()
                    ));
                    lines.push(
                        "next      review and merge it on GitHub; kiki notices when it lands"
                            .to_string(),
                    );
                }
                "ready" => {
                    let waits = proposal["waits"].as_str().unwrap_or("the parent is busy");
                    lines.push(format!("waits     {waits}"));
                    lines.push("next      end your turn, or run kk sync in the parent".to_string());
                }
                _ => lines
                    .push("next      end your turn, or wait for ready and run kk sync".to_string()),
            }
            "proposed"
        }
    };
    if !closed.unfinished.is_empty() {
        let ids: Vec<&str> = closed
            .unfinished
            .iter()
            .filter_map(|rev| rev["commit"].as_str().map(close::short))
            .collect();
        lines.push(format!(
            "kept      {} unfinished revision(s) in jj, not arriving: {}",
            ids.len(),
            ids.join(", ")
        ));
    }
    Output {
        json: json!({
            "thread_id": closed.thread_id,
            "name": closed.name,
            "lifecycle": lifecycle,
            "how": closed.how,
            "unfinished": closed.unfinished,
            "arrival": proposal,
            "folded": closed.folded,
            "trash_path": closed.trash_path,
            "delete_after": closed.delete_after.map(utc_text),
        }),
        text: lines.join("\n"),
    }
}

/// `kk approve`, or `kk approve --reject -m <reason>`.
///
/// The TUI passes `shown`, the tip on its card, so that a yes covers only
/// the work the person saw. `kk approve` passes `None`.
pub(crate) fn approve(
    outside: &Outside,
    thread: &str,
    reject: Option<String>,
    shown: Option<&str>,
) -> Result<Output, Failure> {
    caller::require_owner("kk approve")?;
    let Started { cx, mut store, cwd } = begin(outside)?;
    let done =
        crate::thread::approve::approve(&cx, &mut store, &cwd, thread, reject.as_deref(), shown)?;
    let mut lines = vec![format!(
        "{}  {}  {} revision(s), {} file(s), +{} −{}",
        done.name,
        close::short(&done.tip),
        done.revisions,
        done.files.len(),
        done.added,
        done.removed
    )];
    lines.push(match (done.rejected, done.arrival_state.as_str()) {
        (true, _) => format!("rejected; {} is active again", done.name),
        (false, "arrived") => "approved; folded".to_string(),
        (false, "returned") => "approved; kept for you to land".to_string(),
        (false, _) => match &done.waits {
            Some(why) => format!("approved; {why}"),
            None => "approved".to_string(),
        },
    });
    Ok(Output {
        json: json!({
            "thread_id": done.thread_id,
            "name": done.name,
            "tip": done.tip,
            "files": done.files,
            "revisions": done.revisions,
            "approved": !done.rejected,
            "lifecycle": done.lifecycle,
        }),
        text: lines.join("\n"),
    })
}

/// `kk close <thread> --landed [--as <commit>]`.
pub(crate) fn landed(
    outside: &Outside,
    thread: Option<&str>,
    as_commit: Option<&str>,
) -> Result<Output, Failure> {
    caller::require_owner("kk close --landed")?;
    let Started { cx, mut store, cwd } = begin(outside)?;
    let done = crate::arrive::landing::landed(&cx, &mut store, &cwd, thread, as_commit)?;
    let after = if done.lifecycle == "active" {
        "; its newer work moves onto trunk"
    } else {
        ""
    };
    Ok(Output {
        json: json!({
            "thread_id": done.thread_id,
            "name": done.name,
            "revision": done.revision,
            "commit": done.commit,
            "lifecycle": done.lifecycle,
        }),
        text: format!(
            "{}  {} landed as {}{after}",
            done.name,
            close::short(&done.revision),
            close::short(&done.commit)
        ),
    })
}

/// The TUI's approval card for a thread, read after a catch-up like any
/// command. Only the owner may approve, so the card is the owner's too.
pub(crate) fn approval_card(
    outside: &Outside,
    thread_id: &str,
) -> Result<crate::thread::approve::Card, Failure> {
    caller::require_owner("kk approve")?;
    let Started { cx, store, .. } = begin(outside)?;
    crate::thread::approve::card(&cx, &store, thread_id)
}

/// `kk resume`: brings an agent back in the same conversation
/// (`docs/reference/book/09-commands.md#kk-resume`).
///
/// The thread's state says how. A closed thread is reopened: it gets a new
/// workspace first. Any other thread has its agent started again where it
/// is. `all` means every thread whose agent is stopped or crashed.
pub(crate) fn resume(
    outside: &Outside,
    threads: &[String],
    all: bool,
    account: Option<&str>,
    over_limit: bool,
) -> Result<Output, Failure> {
    use crate::thread::restart;
    let Started { cx, mut store, cwd } = begin(outside)?;
    if !all {
        let ids = crate::thread::select::select(&cx, &store, &cwd, threads, "kk resume")?;
        if let [only] = ids.as_slice()
            && crate::thread::select::names_one(&store, &cwd, threads)
        {
            return resume_one(&cx, &mut store, &cwd, only, account, over_limit);
        }
        if ids.is_empty() {
            return Err(super::wait::no_match("kk resume", threads));
        }
        // Several threads: each is tried, and one that refuses does not
        // stop the rest.
        let mut lines = Vec::new();
        let mut shapes = Vec::new();
        let mut refused: Option<Failure> = None;
        for id in &ids {
            match resume_one(&cx, &mut store, &cwd, id, account, over_limit) {
                Ok(done) => {
                    lines.push(done.text);
                    shapes.push(done.json);
                }
                Err(failure) => {
                    let name = crate::thread::view::row(store.reader(), id)
                        .ok()
                        .flatten()
                        .map_or_else(|| id.clone(), |row| row.slug);
                    lines.push(format!("refused   {name}: {}", failure.message));
                    refused.get_or_insert(failure);
                }
            }
        }
        return match refused {
            Some(first) => Err(Failure::new(first.code, first.reason, lines.join("\n"))),
            None => Ok(Output {
                json: json!({ "threads": shapes }),
                text: lines.join("\n"),
            }),
        };
    }
    let done = restart::restart_all(&cx, &mut store, account, over_limit)?;
    for one in &done.restarted {
        super::warn(&one.warnings);
    }
    let names: Vec<&str> = done.restarted.iter().map(|one| one.name.as_str()).collect();
    let mut lines = vec![if names.is_empty() {
        "restarted none".to_string()
    } else {
        format!("restarted {}", names.join(", "))
    }];
    for (name, why) in &done.failed {
        lines.push(format!("failed    {name}: {why}"));
    }
    if !done.left.is_empty() {
        lines.push(format!(
            "left      {} (the agent cap is reached)",
            done.left.join(", ")
        ));
        return Err(Failure::new(4, "agent_cap", lines.join("\n"))
            .with_next("kk resume --all --over-limit"));
    }
    if !done.failed.is_empty() {
        return Err(Failure::failed("restart_failed", lines.join("\n")));
    }
    Ok(Output {
        json: json!({ "restarted": names, "left": done.left }),
        text: lines.join("\n"),
    })
}

/// Resumes one thread: reopens it if it is closed, and otherwise starts
/// its agent again.
fn resume_one(
    cx: &crate::operations::Context<'_>,
    store: &mut crate::store::Store,
    cwd: &std::path::Path,
    thread_id: &str,
    account: Option<&str>,
    over_limit: bool,
) -> Result<Output, Failure> {
    use crate::thread::restart;
    let closed = crate::thread::view::row(store.reader(), thread_id)?
        .is_some_and(|row| row.lifecycle == "closed");
    if !closed {
        let done = restart::restart(cx, store, cwd, Some(thread_id), account, over_limit)?;
        super::warn(&done.warnings);
        return Ok(Output {
            json: json!({
                "thread_id": done.thread_id,
                "name": done.name,
                "resumed": "restarted",
                "account": done.account,
            }),
            text: format!("restarted {} under account {}", done.name, done.account),
        });
    }
    // A reopened thread keeps its account. Moving it is a second step,
    // so that a failed move cannot leave a half-made workspace.
    if account.is_some() {
        return Err(Failure::new(
            2,
            "account_with_closed",
            "--account moves a thread that is not closed; resume it first, then move it",
        ));
    }
    reopened(cx, store, cwd, thread_id, over_limit)
}

/// `kk resume` of a closed thread: reopens it and prints what came back.
fn reopened(
    cx: &crate::operations::Context<'_>,
    store: &mut crate::store::Store,
    cwd: &std::path::Path,
    thread: &str,
    over_limit: bool,
) -> Result<Output, Failure> {
    let done = crate::thread::reopen::reopen(cx, store, cwd, thread, over_limit)?;
    super::warn(&done.warnings);
    let mut lines = vec![format!(
        "reopened  {} at {}\n  {}",
        done.name,
        close::short(&done.start),
        tilde(&done.workspace)
    )];
    if !done.copied.is_empty() {
        lines.push(format!(
            "copied    {} ignored file(s) back from the trash",
            done.copied.len()
        ));
    }
    if !done.kept.is_empty() {
        let ids: Vec<&str> = done.kept.iter().map(|id| close::short(id)).collect();
        lines.push(format!("old       revisions {}", ids.join(", ")));
    }
    lines.push(format!("Show it: kk switch {}", done.name));
    Ok(Output {
        json: json!({
            "thread_id": done.thread_id,
            "name": done.name,
            "lifecycle": "active",
            "resumed": "reopened",
            "workspace": done.workspace,
            "start": done.start,
            "closed_how": done.how,
            "old_kept": done.kept,
            "old_unfinished": done.unfinished,
            "copied": done.copied,
        }),
        text: lines.join("\n"),
    })
}

/// `kk inbox`: everything that waits for a person, and the choices for
/// each (`docs/reference/book/09-commands.md#kk-inbox`).
///
/// It lists the repair problems with their choices, then the rest of the
/// attention list: work that waits for approval, blocked and crashed
/// agents, and conflicts. With a thread it takes one choice. `approve` and
/// `reject` answer waiting work as `kk approve` does; every other choice
/// is a repair.
pub(crate) fn inbox(
    outside: &Outside,
    asker: &mut dyn confirm::Asker,
    json_out: bool,
    thread: Option<&str>,
    choose: Option<&str>,
    reason: Option<String>,
) -> Result<Output, Failure> {
    use crate::thread::{repair, which};
    let Started { cx, mut store, cwd } = begin(outside)?;
    let repos = match crate::catchup::repos_for(&store, &cwd)? {
        here if !here.is_empty() => here,
        _ => crate::catchup::repos(&store)?,
    };
    // A guarded agent may not repair at all, and an autonomous one only
    // threads in its reach (`docs/reference/book/04-authority.md`).
    crate::caller::require_not_guarded(&store, "kk inbox")?;
    let thread_id = match thread {
        Some(word) => Some(which::one(&store, Some(word), &cwd, "kk inbox")?),
        None => None,
    };
    if let Some(thread_id) = &thread_id {
        crate::caller::require_descendant(&store, thread_id, "kk inbox")?;
    }
    let found = repair::all_problems(&cx, &store, &repos, thread_id.as_deref())?;
    let waiting = waiting(&cx, &store, &repos, thread_id.as_deref(), &found)?;
    let listing = |found: &[repair::Problem]| -> String {
        if found.is_empty() && waiting.is_empty() {
            "nothing waits for you".to_string()
        } else {
            found
                .iter()
                .map(repair::Problem::text)
                .chain(waiting.iter().map(waiting_text))
                .collect::<Vec<_>>()
                .join("\n")
        }
    };
    let shapes = |found: &[repair::Problem]| {
        json!({
            "problems": found.iter().map(repair::Problem::shape).collect::<Vec<_>>(),
            "waiting": waiting.iter().map(waiting_shape).collect::<Vec<_>>(),
        })
    };
    let Some(thread_id) = thread_id else {
        if choose.is_some() {
            return Err(Failure::new(2, "needs_thread", "--choose needs a thread"));
        }
        return Ok(Output {
            json: shapes(&found),
            text: listing(&found),
        });
    };
    // Under --choose nothing was shown, so the repair looks only at what
    // is true when it acts. Asked at a terminal, it also checks that the
    // problem is still the one shown.
    let mut shown = None;
    let choice = match choose {
        Some(choice) => choice.to_string(),
        None => {
            let names: Vec<&str> = found
                .iter()
                .flat_map(|problem| problem.choices.iter().map(|choice| choice.name.as_str()))
                .chain(
                    waiting
                        .iter()
                        .flat_map(|item| answers(item).iter().copied()),
                )
                .collect();
            if names.is_empty() {
                return Ok(Output {
                    json: shapes(&found),
                    text: listing(&found),
                });
            }
            // With --json and no choice it is a read: it prints the
            // problems and their choices, and a script then passes one
            // with --choose.
            if json_out {
                return Ok(Output {
                    json: shapes(&found),
                    text: listing(&found),
                });
            }
            match asker.choose(&listing(&found), &names)? {
                Some(choice) => {
                    shown = found
                        .iter()
                        .find(|problem| problem.choices.iter().any(|c| c.name == choice))
                        .map(|problem| problem.key.clone());
                    choice
                }
                None => return Err(confirm::declined()),
            }
        }
    };
    // An answer to waiting work is `kk approve` under another name. It
    // opens the database itself, so this command lets go of it first.
    if choice == "approve" || choice == "reject" {
        let reject = match (choice.as_str(), reason) {
            ("reject", None) => {
                return Err(Failure::new(
                    2,
                    "needs_reason",
                    "reject needs your reason: pass -m <reason>",
                ));
            }
            ("reject", reason) => reason,
            _ => None,
        };
        drop(store);
        return approve(outside, &thread_id, reject, None);
    }
    let applied = repair::apply(
        &cx,
        &mut store,
        &repos,
        &thread_id,
        &choice,
        shown.as_deref(),
    )?;
    Ok(Output {
        json: json!({
            "problem": applied.problem.shape(),
            "choice": applied.choice,
            "message": applied.message,
        }),
        text: format!("{}: {}", applied.choice, applied.message),
    })
}

/// What waits for a person in `repos` and is not a repair problem: the
/// attention list, without the lines that `found` already covers.
fn waiting(
    cx: &crate::operations::Context<'_>,
    store: &crate::store::Store,
    repos: &[crate::catchup::Repo],
    thread_id: Option<&str>,
    found: &[crate::thread::repair::Problem],
) -> Result<Vec<super::attention::Item>, Failure> {
    let mut items = Vec::new();
    for repo in repos {
        let settings = crate::config::Config::load()?.settings(Some(&repo.root_path));
        let views = super::threads::views(cx, store.reader(), &settings, repo, false)?;
        for item in super::attention::attention(cx, store, repo, &views)? {
            if thread_id.is_some_and(|id| item.thread_id.as_deref() != Some(id)) {
                continue;
            }
            // The attention list calls a failed creation `failed`.
            let kind = match item.kind {
                "failed" => "creation_failed",
                kind => kind,
            };
            let covered = found
                .iter()
                .any(|problem| problem.kind == kind && problem.thread_id == item.thread_id);
            if !covered {
                items.push(item);
            }
        }
    }
    Ok(items)
}

/// The choices that `kk inbox` takes for an item that is not a repair
/// problem. Only work that waits for approval has any.
fn answers(item: &super::attention::Item) -> &'static [&'static str] {
    match item.kind {
        "approval_wanted" => &["approve", "reject"],
        _ => &[],
    }
}

/// One waiting item and what to do about it, as people read it.
fn waiting_text(item: &super::attention::Item) -> String {
    let who = item
        .thread
        .as_ref()
        .map_or_else(String::new, |name| format!("{name}: "));
    let name = item.thread.as_deref().unwrap_or_default();
    if item.kind == "approval_wanted" {
        return format!(
            "{who}its proposed work waits for your approval\n  \
             {:<15} let the work go on    owner only\n  \
             {:<15} send it back, with -m <reason>    owner only",
            "approve", "reject"
        );
    }
    let what = match item.kind {
        "failed" => "creating it failed".to_string(),
        kind => kind.replace('_', " "),
    };
    let mut line = match item.detail.as_ref().or(item.about.as_ref()) {
        Some(more) => format!("{who}{what}: {more}"),
        None => format!("{who}{what}"),
    };
    match item.kind {
        "agent_crashed" => line.push_str(&format!("\n  kk resume {name}")),
        _ if !name.is_empty() => line.push_str(&format!("\n  kk status {name}")),
        _ => {}
    }
    line
}

/// One waiting item for scripts: the attention list's shape, with the
/// choices that `--choose` takes.
fn waiting_shape(item: &super::attention::Item) -> serde_json::Value {
    let mut shape = item.json();
    shape["choices"] = json!(answers(item));
    shape
}

/// `kk trash ls`: every entry, oldest first.
pub(crate) fn trash_ls(outside: &Outside) -> Result<Output, Failure> {
    caller::require_owner("kk trash")?;
    let Started { store, .. } = begin(outside)?;
    let entries = trash::entries(store.reader(), None)?;
    let mut lines = vec!["ENTRY     THREAD          SIZE      DELETED ON".to_string()];
    let mut shapes = Vec::new();
    for entry in &entries {
        let bytes = trash::size(&entry.trash_path);
        let day = if entry.late_edit.is_some() {
            "late edit".to_string()
        } else {
            entry
                .delete_after
                .map_or_else(String::new, |day| utc_text(day)[..10].to_string())
        };
        lines.push(format!(
            "{:<9} {:<15} {:<9} {day}",
            entry.short(),
            entry.thread_name,
            human_size(bytes)
        ));
        shapes.push(json!({
            "entry": entry.short(),
            "entry_id": entry.entry_id,
            "thread_id": entry.thread_id,
            "thread": entry.thread_name,
            "original_path": entry.original_path,
            "trash_path": entry.trash_path,
            "bytes": bytes,
            "state": entry.state,
            "late_edit": entry.late_edit,
            "moved_at": entry.moved_at.map(utc_text),
            "delete_after": entry.delete_after.map(utc_text),
        }));
    }
    if entries.is_empty() {
        lines = vec!["the trash is empty".to_string()];
    }
    Ok(Output {
        json: json!({ "entries": shapes }),
        text: lines.join("\n"),
    })
}

/// `kk trash restore <entry>`: moves a folder back to its old path, as a
/// plain folder.
pub(crate) fn trash_restore(outside: &Outside, word: &str) -> Result<Output, Failure> {
    caller::require_owner("kk trash restore")?;
    let Started { cx, mut store, .. } = begin(outside)?;
    let entry = trash::find(store.reader(), word)?;
    if entry.state != "held" {
        return Err(Failure::new(
            4,
            "entry_busy",
            format!("trash entry {word} is {}", entry.state),
        ));
    }
    if entry.original_path.symlink_metadata().is_ok() {
        return Err(Failure::new(
            4,
            "path_taken",
            format!(
                "{} is taken, so the folder stays in the trash",
                tilde(&entry.original_path)
            ),
        ));
    }
    let to = entry.original_path.clone();
    let actor = crate::thread::create::caller_name();
    let now = cx.now();
    let operation_id = store.write(|tx| restore::begin(tx, &entry, &to, &actor, now))?;
    let mut held = operations::locks::Held::new(&cx.locks);
    let depth = operations::depth(&store, &entry.thread_id)?;
    close::lock_thread(&mut held, &entry.thread_id, depth)?;
    match operations::drive(
        &cx,
        &mut store,
        &operation_id,
        &mut held,
        operations::Mode::Live,
    )? {
        Outcome::Done => {}
        Outcome::Failed(failure) => return Err(failure),
        _ => {
            let error: Option<String> = store
                .reader()
                .query_row(
                    "SELECT error FROM operations WHERE operation_id = ?1",
                    [&operation_id],
                    |row| row.get(0),
                )
                .map_err(|error| Failure::failed("database", error.to_string()))?;
            return Err(Failure::new(
                4,
                "restore_failed",
                format!("the folder was not restored: {}", error.unwrap_or_default()),
            ));
        }
    }
    Ok(Output {
        json: json!({ "entry_id": entry.entry_id, "path": to }),
        text: format!(
            "restored  {} to {}, as a plain folder. kk resume {} makes it a thread again",
            entry.short(),
            tilde(&to),
            entry.thread_name
        ),
    })
}

/// `kk trash empty`: deletes every entry now, after it asks.
pub(crate) fn trash_empty(outside: &Outside) -> Result<Output, Failure> {
    caller::require_owner("kk trash empty")?;
    let Started { cx, mut store, .. } = begin(outside)?;
    let shown = empty_plan(&trash::entries(store.reader(), None)?);
    let Some(plan) = shown else {
        return Ok(Output {
            json: json!({ "deleted": [] }),
            text: "the trash is empty".to_string(),
        });
    };
    if !confirm::ask(&plan, "Delete them all now?", None)? {
        return Err(confirm::declined());
    }
    let entries = trash::entries(store.reader(), None)?;
    let again = empty_plan(&entries);
    if again.as_deref() != Some(plan.as_str()) {
        return Err(confirm::plan_changed(&again.unwrap_or_default()));
    }
    let mut deleted = Vec::new();
    for entry in &entries {
        if entry.state == "held" && trash::claim_delete(&mut store, entry)? {
            trash::delete(&cx, &mut store, entry, "owner")?;
            deleted.push(entry.short().to_string());
        }
    }
    Ok(Output {
        json: json!({ "deleted": deleted }),
        text: format!("deleted   {} trash entr(ies)", deleted.len()),
    })
}

/// The plan `kk trash empty` shows, or `None` when nothing is held.
fn empty_plan(entries: &[trash::Entry]) -> Option<String> {
    let held: Vec<&trash::Entry> = entries.iter().filter(|e| e.state == "held").collect();
    if held.is_empty() {
        return None;
    }
    let mut lines = vec![format!("delete {} trash entr(ies) now:", held.len())];
    for entry in held {
        let late = entry
            .late_edit
            .as_ref()
            .map_or_else(String::new, |what| format!("  late edit: {what}"));
        lines.push(format!(
            "  {}  {}  {}{late}",
            entry.short(),
            entry.thread_name,
            tilde(&entry.trash_path)
        ));
    }
    Some(lines.join("\n"))
}

/// A size for people: `212 MB`.
fn human_size(bytes: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit + 1 < units.len() {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.0} {}", units[unit])
    }
}
