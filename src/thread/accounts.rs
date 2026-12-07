//! Accounts: which login a thread's harness runs under. See
//! `docs/reference/book/13-architecture/harness-adapter.md#accounts` and
//! [D-0028](https://github.com/skeswa/kiki/blob/main/journal/decisions/0028-run-threads-under-accounts.md).
//!
//! To kiki an account is a folder, and one environment variable tells the
//! harness which folder to use. Kiki never reads a login. It only asks the
//! harness whether one is there.

use std::collections::HashMap;
use std::path::PathBuf;

use rusqlite::{Connection, params};

use crate::config::Settings;
use crate::failure::Failure;
use crate::operations::Context;
use crate::outside::harness::{HarnessKind, LoginStatus};

/// The account list for one harness, from the settings.
pub fn listed(settings: &Settings, harness: HarnessKind) -> &[String] {
    match harness {
        HarnessKind::ClaudeCode => &settings.claude_code.accounts,
        HarnessKind::Codex => &settings.codex.accounts,
    }
}

/// The settings key that lists a harness's accounts, for messages.
pub fn key(harness: HarnessKind) -> String {
    format!("[harness.{}] accounts", harness.as_str())
}

/// Asks the harness about one account's login. An account folder that
/// does not exist yet has no login, so the harness is not asked.
pub fn login_status(
    cx: &Context<'_>,
    harness: HarnessKind,
    account: &str,
) -> Result<LoginStatus, Failure> {
    let adapter = cx.outside.harness(harness);
    let folder = adapter.account_folder(&cx.state_dir, account);
    if folder.as_ref().is_some_and(|folder| !folder.is_dir()) {
        return Ok(LoginStatus::default());
    }
    adapter
        .login_status(folder.as_deref())
        .map_err(|error| error.into_failure("harness_missing"))
}

/// Picks the account for a launch, in the book's order
/// (`harness-adapter.md#choosing-an-account`):
///
/// 1. `wanted`, from a `--account` flag;
/// 2. the thread's `recorded` account, if it is usable. A new thread has
///    none yet: its row holds `default` only because the column needs a
///    value, so `kk new a` and `kk new b` can land on different accounts;
/// 3. the usable account with the fewest live agents on this Mac, the
///    first listed winning a tie.
///
/// Usable means listed, signed in here, and with no limit mark. If every
/// signed-in account has a mark, the one whose mark ends first is taken.
/// With none signed in, it fails with code 5 and names `kk account login`.
///
/// With only `default` listed, which is what you get with nothing set,
/// the harness is not asked: "the rest of this section does nothing".
pub fn choose(
    cx: &Context<'_>,
    conn: &Connection,
    settings: &Settings,
    harness: HarnessKind,
    recorded: Option<&str>,
    wanted: Option<&str>,
) -> Result<String, Failure> {
    let listed = listed(settings, harness);
    if let Some(wanted) = wanted
        && !listed.iter().any(|name| name == wanted)
    {
        return Err(Failure::new(
            2,
            "account_not_listed",
            format!(
                "the account {wanted} is not in {}; add it there first",
                key(harness)
            ),
        ));
    }
    if listed.len() == 1 && listed[0] == "default" {
        return Ok("default".to_string());
    }
    if let Some(wanted) = wanted {
        if login_status(cx, harness, wanted)?.signed_in {
            return Ok(wanted.to_string());
        }
        return Err(not_signed_in(harness, &[wanted.to_string()]));
    }

    let marks = limit_marks(conn, harness, cx.now())?;
    if let Some(recorded) = recorded
        && listed.iter().any(|name| name == recorded)
        && !marks.contains_key(recorded)
        && login_status(cx, harness, recorded)?.signed_in
    {
        return Ok(recorded.to_string());
    }

    let live = live_agents(conn, harness)?;
    let mut signed_in = Vec::new();
    for name in listed {
        if login_status(cx, harness, name)?.signed_in {
            signed_in.push(name.clone());
        }
    }
    // `min_by_key` keeps the first of equal keys, so a tie goes to the
    // account listed first.
    let usable = signed_in
        .iter()
        .filter(|name| !marks.contains_key(*name))
        .min_by_key(|name| live.get(*name).copied().unwrap_or(0));
    if let Some(name) = usable {
        return Ok(name.clone());
    }
    signed_in
        .iter()
        .min_by_key(|name| marks.get(*name).copied().unwrap_or(i64::MAX))
        .cloned()
        .ok_or_else(|| not_signed_in(harness, listed))
}

fn not_signed_in(harness: HarnessKind, accounts: &[String]) -> Failure {
    let mut failure = Failure::outside(
        "not_signed_in",
        format!(
            "no account of {} that kiki may use is signed in on this Mac ({}); sign in with kk account login",
            harness.as_str(),
            accounts.join(", ")
        ),
    );
    for name in accounts {
        failure = failure.with_next(format!(
            "kk account login {name} --harness {}",
            harness.as_str()
        ));
    }
    failure
}

/// Each account's limit mark that has not ended, as the time it ends.
pub fn limit_marks(
    conn: &Connection,
    harness: HarnessKind,
    now: i64,
) -> Result<HashMap<String, i64>, Failure> {
    Ok(limit_rows(conn, harness, now)?
        .into_iter()
        .map(|(account, _, until)| (account, until))
        .collect())
}

/// Each limit mark that has not ended, as `(account, seen_at, until)`.
pub fn limit_rows(
    conn: &Connection,
    harness: HarnessKind,
    now: i64,
) -> Result<Vec<(String, i64, i64)>, Failure> {
    let mut statement = conn
        .prepare(
            "SELECT account, seen_at, until FROM account_limits
             WHERE harness = ?1 AND until > ?2",
        )
        .map_err(db)?;
    statement
        .query_map(params![harness.as_str(), now], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .map_err(db)?
        .collect::<Result<_, _>>()
        .map_err(db)
}

/// How many live harness runs each account of `harness` has on this Mac.
/// A run that is still being launched counts, so two launches at once
/// spread over the accounts.
pub fn live_agents(
    conn: &Connection,
    harness: HarnessKind,
) -> Result<HashMap<String, i64>, Failure> {
    let mut statement = conn
        .prepare(
            "SELECT s.account, COUNT(*) FROM sessions s
             JOIN threads t ON t.thread_id = s.thread_id
             WHERE t.harness = ?1 AND s.state IN ('planned','claimed','running')
             GROUP BY s.account",
        )
        .map_err(db)?;
    statement
        .query_map([harness.as_str()], |row| Ok((row.get(0)?, row.get(1)?)))
        .map_err(db)?
        .collect::<Result<_, _>>()
        .map_err(db)
}

/// The folder an account uses, as `kk account ls` shows it: the account
/// folder, or the harness's own folder for an account that has none.
pub fn shown_folder(cx: &Context<'_>, harness: HarnessKind, account: &str) -> PathBuf {
    let adapter = cx.outside.harness(harness);
    adapter
        .account_folder(&cx.state_dir, account)
        .unwrap_or_else(|| {
            adapter.own_folder(&crate::config::home().unwrap_or_else(|_| PathBuf::from("~")))
        })
}

fn db(error: rusqlite::Error) -> Failure {
    Failure::failed(
        "database",
        format!("the state database failed to read accounts: {error}"),
    )
}
