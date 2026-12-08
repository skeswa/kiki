//! Hook trust: Codex runs kiki's hooks only after you trust them, once for
//! each account. The owner chose this in D-0035 (issue #7); see
//! `docs/reference/book/13-architecture/harness-adapter.md#hook-trust`.
//!
//! Trust works like a guest list at a door. `kk account trust` opens Codex
//! in a Rex terminal, and you add kiki's hooks to the list with Codex's
//! `/hooks`. Then kiki's `SessionStart` hook reports in from that Codex,
//! which proves the hooks run, and kiki writes down a fingerprint of the
//! hooks it trusted. A new `kk` that changes the hooks changes the
//! fingerprint, so you trust once more.
//!
//! Kiki never uses Codex's `--dangerously-bypass-hook-trust`, which would
//! also trust hooks that you never saw.

use std::path::PathBuf;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, params};

use crate::failure::Failure;
use crate::outside::Outside;
use crate::outside::harness::{HarnessKind, LaunchSpec, Permissions};
use crate::store::{Store, new_id};

/// How long a Codex run may take to report in before its thread shows
/// `blocked`. A run that never reports in most likely lost its trust.
pub const REPORT_LIMIT_MS: i64 = 10_000;

/// The environment variable that marks a trust run. Its value is the
/// request id. `kk hook` sees it in place of `KIKI_THREAD`.
pub const TRUST_VARIABLE: &str = "KIKI_TRUST";

/// The `kk` program, whose path is part of the hook definition.
pub fn kk_program() -> Result<PathBuf, Failure> {
    std::env::current_exe().map_err(|error| {
        Failure::failed("no_kk", format!("kk cannot find its own program: {error}"))
    })
}

/// The command that trusts the hooks for `account`.
pub fn advice(kind: HarnessKind, account: &str) -> String {
    format!("kk account trust {account} --harness {}", kind.as_str())
}

/// The fingerprint of kiki's hooks for `kind`, or `None` when that harness
/// needs no trust.
pub fn current_hash(outside: &Outside, kind: HarnessKind) -> Result<Option<String>, Failure> {
    Ok(outside.harness(kind).hook_trust_hash(&kk_program()?))
}

/// Whether `account` has trusted the hooks with this fingerprint.
pub fn is_trusted(
    conn: &Connection,
    kind: HarnessKind,
    account: &str,
    hash: &str,
) -> Result<bool, Failure> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM hook_trust WHERE harness = ?1 AND account = ?2
           AND definition_hash = ?3 AND trusted_at IS NOT NULL)",
        params![kind.as_str(), account, hash],
        |row| row.get(0),
    )
    .map_err(db("read hook trust"))
}

/// Refuses with code 4 when `kind` needs trust and `account` has none for
/// today's hooks. `kk new`, `kk launch`, and every other start call it.
pub fn require(
    outside: &Outside,
    conn: &Connection,
    kind: HarnessKind,
    account: &str,
) -> Result<(), Failure> {
    let Some(hash) = current_hash(outside, kind)? else {
        return Ok(());
    };
    if is_trusted(conn, kind, account, &hash)? {
        return Ok(());
    }
    Err(Failure::new(
        4,
        "hooks_not_trusted",
        format!(
            "{} has not trusted kiki's hooks under the account {account}, so kiki could not see its agent",
            kind.as_str()
        ),
    )
    .with_next(advice(kind, account)))
}

/// Starts a trust request: saves the row with a new request id, and keeps
/// any trust already there. Returns the id and the time it was asked.
pub fn ask(
    store: &mut Store,
    kind: HarnessKind,
    account: &str,
    hash: &str,
    now: i64,
) -> Result<String, Failure> {
    let request = new_id();
    store.write(|tx| {
        tx.execute(
            "INSERT INTO hook_trust (harness, account, definition_hash, request_id, asked_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (harness, account, definition_hash)
             DO UPDATE SET request_id = excluded.request_id, asked_at = excluded.asked_at",
            params![kind.as_str(), account, hash, request, now],
        )
        .map_err(db("save the trust request"))
    })?;
    Ok(request)
}

/// Whether the request's hook has reported in since it was asked.
pub fn answered(conn: &Connection, request: &str, asked_at: i64) -> Result<bool, Failure> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM hook_trust WHERE request_id = ?1
           AND trusted_at IS NOT NULL AND trusted_at >= ?2)",
        params![request, asked_at],
        |row| row.get(0),
    )
    .map_err(db("read the trust request"))
}

/// What `kk hook SessionStart` does in a trust run: the hook ran, so Codex
/// trusts it. The request id stays, so `kk account trust` can find it.
pub fn reported(store: &mut Store, request: &str, now: i64) -> Result<(), Failure> {
    store.write(|tx| {
        tx.execute(
            "UPDATE hook_trust SET trusted_at = ?1 WHERE request_id = ?2",
            params![now, request],
        )
        .map_err(db("record hook trust"))
    })?;
    Ok(())
}

/// `kk launch-trust <request>`: runs in the Rex terminal that
/// `kk account trust` asked for, and becomes Codex with kiki's hooks. It
/// returns only when it fails, with the reason to print.
pub fn launcher(outside: &Outside, request: &str) -> Failure {
    match trust_call(outside, request) {
        Ok(call) => outside
            .processes
            .exec(&call)
            .into_failure("harness_missing"),
        Err(failure) => failure,
    }
}

fn trust_call(outside: &Outside, request: &str) -> Result<crate::outside::ProgramCall, Failure> {
    let state_dir = crate::config::state_dir()?;
    let store = Store::open(&state_dir, outside.stops.as_ref())?;
    let row: Option<(String, String, String)> = store
        .reader()
        .query_row(
            "SELECT harness, account, definition_hash FROM hook_trust WHERE request_id = ?1",
            [request],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(db("read the trust request"))?;
    let Some((harness, account, hash)) = row else {
        return Err(Failure::new(
            2,
            "no_request",
            format!("there is no trust request {request}"),
        ));
    };
    let kind = HarnessKind::parse(&harness)
        .ok_or_else(|| Failure::failed("bad_harness", format!("unknown harness {harness}")))?;
    // A request made by another `kk` would trust other hooks.
    if current_hash(outside, kind)?.as_deref() != Some(hash.as_str()) {
        return Err(Failure::new(
            4,
            "hooks_changed",
            "kiki's hooks changed since this trust request; run kk account trust again",
        ));
    }
    let home = crate::config::home()?;
    let settings = crate::config::Config::load()?.settings(None);
    let spec = LaunchSpec {
        kk: kk_program()?,
        thread_id: String::new(),
        workspace: home,
        state_dir,
        permissions: Permissions::Ask,
        account,
        accounts_listed: super::accounts::listed(&settings, kind).len(),
        extra_args: match kind {
            HarnessKind::ClaudeCode => settings.claude_code.args.clone(),
            HarnessKind::Codex => settings.codex.args.clone(),
        },
    };
    let mut call = outside.harness(kind).launch(&spec, None);
    // This Codex belongs to no thread.
    call.set_env.retain(|(key, _)| key != "KIKI_THREAD");
    let call = call
        .remove("KIKI_THREAD")
        .env(TRUST_VARIABLE, request.to_string());
    Ok(call)
}

/// How often `kk account trust` reads the request again.
pub const POLL: Duration = Duration::from_millis(20);

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
