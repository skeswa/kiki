//! `kk account`: lists the accounts your harnesses may run under, starts a
//! harness's own sign-in, and has Codex trust kiki's hooks.
//!
//! The rules are in `docs/reference/book/09-commands.md#kk-account` and
//! `docs/reference/book/13-architecture/harness-adapter.md#accounts`. Kiki
//! never reads, copies, or stores a login. It asks the harness whether one
//! is there, and lets the harness's own command make one.

use std::io::IsTerminal;

use serde_json::{Value, json};

use super::settings::repo_here;
use super::{Output, Started, begin, tilde};
use crate::caller;
use crate::config::Config;
use crate::failure::Failure;
use crate::outside::clock::{local_clock_text, utc_text};
use crate::outside::harness::HarnessKind;
use crate::outside::{OutsideError, run_attached};
use crate::thread::accounts;

const HARNESSES: [HarnessKind; 2] = [HarnessKind::ClaudeCode, HarnessKind::Codex];

/// One account's line in the text table: name, who, until, live agents,
/// folder, and hook trust (Codex only). A second line, if any, tells of a limit mark or
/// a problem.
type Row = ([String; 6], Option<String>);

/// `kk account ls`: each listed account, whether it is signed in on this
/// Mac and until when, its live agents, its folder, and any limit mark.
pub(super) fn ls(outside: &crate::outside::Outside) -> Result<Output, Failure> {
    caller::require_owner("kk account ls")?;
    let Started { cx, store, cwd } = begin(outside)?;
    let settings = Config::load()?.settings(repo_here(&cwd).as_deref());
    let now = cx.now();

    let mut harnesses = Vec::new();
    let mut blocks: Vec<(HarnessKind, Vec<Row>)> = Vec::new();
    for harness in HARNESSES {
        let live = accounts::live_agents(store.reader(), harness)?;
        let limits = accounts::limit_rows(store.reader(), harness, now)?;
        // Only Codex needs its hooks trusted (D-0035).
        let hash = crate::thread::trust::current_hash(outside, harness)?;
        let mut listed = Vec::new();
        let mut rows = Vec::new();
        for name in accounts::listed(&settings, harness) {
            let folder = accounts::shown_folder(&cx, harness, name);
            // A harness that is not installed does not stop the list: you
            // may use only one of them.
            let (status, problem) = match accounts::login_status(&cx, harness, name) {
                Ok(status) => (status, None),
                Err(failure) => (Default::default(), Some(failure.message)),
            };
            let live_count = live.get(name).copied().unwrap_or(0);
            let limit = limits.iter().find(|(account, _, _)| account == name);
            let mut entry = json!({
                "name": name,
                "folder": folder,
                "signed_in": status.signed_in,
                "signed_in_as": status.signed_in_as,
                "login_ends": status.login_ends,
                "live_agents": live_count,
                "limit_seen": limit.map(|(_, seen, _)| utc_text(*seen)),
                "limit_until": limit.map(|(_, _, until)| utc_text(*until)),
            });
            if let Some(problem) = &problem {
                entry["problem"] = Value::from(problem.clone());
            }
            let trusted = match &hash {
                Some(hash) => Some(crate::thread::trust::is_trusted(
                    store.reader(),
                    harness,
                    name,
                    hash,
                )?),
                None => None,
            };
            if let Some(trusted) = trusted {
                entry["hooks_trusted"] = Value::from(trusted);
            }
            listed.push(entry);

            let who = match (&problem, &status) {
                (Some(_), _) => "unknown".to_string(),
                (None, status) if !status.signed_in => "not signed in".to_string(),
                (None, status) => match &status.signed_in_as {
                    Some(who) => format!("signed in as {who}"),
                    None => "signed in".to_string(),
                },
            };
            let until = status
                .login_ends
                .as_deref()
                .map(|ends| format!("until {}", &ends[..ends.len().min(10)]))
                .unwrap_or_default();
            let second = match (limit, &problem) {
                (Some((_, seen, until)), _) => Some(format!(
                    "usage limit seen at {}; no new work here until {}",
                    local_clock_text(*seen),
                    local_clock_text(*until)
                )),
                (None, Some(problem)) => Some(problem.clone()),
                (None, None) => None,
            };
            rows.push((
                [
                    name.clone(),
                    who,
                    until,
                    format!("{live_count} live"),
                    tilde(&folder),
                    match trusted {
                        Some(true) => "hooks trusted".to_string(),
                        Some(false) => "hooks not trusted".to_string(),
                        None => String::new(),
                    },
                ],
                second,
            ));
        }
        harnesses.push(json!({"harness": harness.as_str(), "accounts": listed}));
        blocks.push((harness, rows));
    }

    Ok(Output {
        json: json!({ "harnesses": harnesses }),
        text: table(&blocks),
    })
}

/// Lines up the account rows in columns, under a line for each harness.
fn table(blocks: &[(HarnessKind, Vec<Row>)]) -> String {
    let mut widths = [0usize; 6];
    for (_, rows) in blocks {
        for (cells, _) in rows {
            for (width, cell) in widths.iter_mut().zip(cells) {
                *width = (*width).max(cell.chars().count());
            }
        }
    }
    let mut lines = Vec::new();
    for (harness, rows) in blocks {
        lines.push(harness.as_str().to_string());
        for (cells, second) in rows {
            let line: Vec<String> = cells
                .iter()
                .zip(widths)
                .map(|(cell, width)| format!("{cell:width$}"))
                .collect();
            lines.push(format!("  {}", line.join("  ").trim_end()));
            if let Some(second) = second {
                lines.push(format!("  {:width$}  {second}", "", width = widths[0]));
            }
        }
    }
    lines.join("\n")
}

/// `kk account login <name>`: makes the account's folder if it is
/// missing, runs the harness's own sign-in in this terminal, then asks the
/// harness who is signed in.
pub(super) fn login(
    outside: &crate::outside::Outside,
    name: &str,
    harness: Option<&str>,
    extra: &[String],
) -> Result<Output, Failure> {
    caller::require_owner("kk account login")?;
    // The harness asks you to type, or to open a browser. Without a
    // terminal nobody could answer it.
    if !std::io::stdin().is_terminal() {
        return Err(Failure::new(
            3,
            "needs_terminal",
            "kk account login runs the harness's own sign-in, which needs you at a terminal, and there is none",
        ));
    }
    let Started { cx, cwd, .. } = begin(outside)?;
    let settings = Config::load()?.settings(repo_here(&cwd).as_deref());
    let kind = match harness {
        None => settings.defaults.harness,
        Some(name) => HarnessKind::parse(name).ok_or_else(|| {
            Failure::new(
                2,
                "unknown_harness",
                format!("{name} is not a harness kiki knows; use claude-code or codex"),
            )
        })?,
    };
    if !accounts::listed(&settings, kind)
        .iter()
        .any(|listed| listed == name)
    {
        return Err(Failure::new(
            2,
            "account_not_listed",
            format!(
                "the account {name} is not in {}; add it there first",
                accounts::key(kind)
            ),
        )
        .with_next("kk config path"));
    }

    let adapter = outside.harness(kind);
    let home = crate::config::home()?;
    let folder = adapter
        .prepare_account(&cx.state_dir, &home, name)
        .map_err(|error| error.into_failure("account_folder"))?;
    let call = adapter.login(folder.as_deref()).args(extra.iter().cloned());
    match run_attached(&call) {
        Ok(Some(0)) => {}
        Ok(code) => {
            let how = code.map_or("a signal".to_string(), |code| format!("code {code}"));
            return Err(Failure::failed(
                "login_failed",
                format!(
                    "{} ended with {how}, so the sign-in may not have finished",
                    call.name()
                ),
            ));
        }
        Err(error @ OutsideError::Missing { .. }) => {
            return Err(error.into_failure("harness_missing"));
        }
        Err(error) => return Err(error.into_failure("login_failed")),
    }

    // Step 4: ask who is signed in, so a sign-in that finished as the wrong
    // account shows up here.
    let status = accounts::login_status(&cx, kind, name)?;
    if !status.signed_in {
        return Err(Failure::failed(
            "not_signed_in",
            format!(
                "{} says that {name} is still not signed in on this Mac",
                kind.as_str()
            ),
        ));
    }
    let who = status
        .signed_in_as
        .as_deref()
        .map_or("signed in".to_string(), |who| format!("signed in as {who}"));
    Ok(Output {
        json: json!({
            "harness": kind.as_str(),
            "name": name,
            "folder": accounts::shown_folder(&cx, kind, name),
            "signed_in": status.signed_in,
            "signed_in_as": status.signed_in_as,
            "login_ends": status.login_ends,
        }),
        text: format!("{name} ({}): {who}", kind.as_str()),
    })
}

/// How long `kk account trust` waits for you to trust the hooks.
const TRUST_WAIT_MS: i64 = 15 * 60 * 1000;

/// `kk account trust <name>`: opens Codex in a Rex terminal with kiki's
/// hooks, and waits until its `SessionStart` hook reports in. That happens
/// once you trust the hooks with `/hooks` and start a new conversation
/// with `/clear`. Then kiki records the trust. You can do it over SSH: it
/// needs only a terminal, in Rex.app or with `rex`.
pub(super) fn trust(
    outside: &crate::outside::Outside,
    name: &str,
    harness: Option<&str>,
) -> Result<Output, Failure> {
    caller::require_owner("kk account trust")?;
    let Started { cx, mut store, cwd } = begin(outside)?;
    let settings = Config::load()?.settings(repo_here(&cwd).as_deref());
    let kind = match harness {
        None => HarnessKind::Codex,
        Some(name) => HarnessKind::parse(name).ok_or_else(|| {
            Failure::new(
                2,
                "unknown_harness",
                format!("{name} is not a harness kiki knows; use claude-code or codex"),
            )
        })?,
    };
    let Some(hash) = crate::thread::trust::current_hash(outside, kind)? else {
        return Err(Failure::new(
            2,
            "no_trust_needed",
            format!("{} runs kiki's hooks without a trust step", kind.as_str()),
        ));
    };
    if !accounts::listed(&settings, kind)
        .iter()
        .any(|listed| listed == name)
    {
        return Err(Failure::new(
            2,
            "account_not_listed",
            format!(
                "the account {name} is not in {}; add it there first",
                accounts::key(kind)
            ),
        )
        .with_next("kk config path"));
    }
    let adapter = outside.harness(kind);
    if !adapter.installed() {
        return Err(Failure::outside(
            "harness_missing",
            format!("{} is not installed", kind.as_str()),
        ));
    }
    let home = crate::config::home()?;
    adapter
        .prepare_account(&cx.state_dir, &home, name)
        .map_err(|error| error.into_failure("account_folder"))?;

    let asked_at = cx.now();
    let request = crate::thread::trust::ask(&mut store, kind, name, &hash, asked_at)?;
    let kk = crate::thread::trust::kk_program()?;
    let label = format!("kiki/trust-{}-{name}", kind.as_str());
    let mut server = crate::thread::rex_server::ensure(&cx, &mut store)?;
    let reply = server
        .connection
        .call(
            "session.create",
            json!({"label": label, "initial_windows": [{
                "window_label": "trust",
                "layout": {"block": {
                    "flavor": crate::outside::rex::SHELL_FLAVOR,
                    "label": "trust",
                    "options": {
                        "command": [kk, "launch-trust", request],
                        "cwd": home,
                        "shell": "none",
                        "login": false,
                    },
                }},
            }]}),
        )
        .map_err(|error| {
            Failure::outside(
                "rex_refused",
                format!("Rex could not open a terminal: {error}"),
            )
        })?;
    let rex_session = reply["session_id"].as_str().map(str::to_string);
    super::warn(&std::mem::take(&mut server.warnings));
    drop(server);
    eprintln!(
        "{} is open in the Rex session {label}. There, type /hooks and trust kiki's hooks, then type /clear. kiki waits until they report in.",
        kind.as_str()
    );

    let deadline = asked_at + TRUST_WAIT_MS;
    loop {
        if crate::thread::trust::answered(store.reader(), &request, asked_at)? {
            break;
        }
        if cx.now() >= deadline {
            return Err(Failure::failed(
                "trust_timeout",
                format!(
                    "kiki's hooks did not report in within {} minutes, so the trust is not recorded",
                    TRUST_WAIT_MS / 60_000
                ),
            )
            .with_next(crate::thread::trust::advice(kind, name)));
        }
        std::thread::sleep(crate::thread::trust::POLL);
    }

    // The terminal has done its job. Closing it ends that Codex.
    if let Some(rex_session) = &rex_session
        && let Ok(mut server) = crate::thread::rex_server::ensure(&cx, &mut store)
    {
        let _ = server
            .connection
            .call("session.destroy", json!({"session_id": rex_session}));
    }
    Ok(Output {
        json: json!({
            "harness": kind.as_str(),
            "name": name,
            "hooks_trusted": true,
            "definition_hash": hash,
        }),
        text: format!("{name} ({}): hooks trusted", kind.as_str()),
    })
}
