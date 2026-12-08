//! Fast end-to-end tests of the hidden `kk hook <event>` command when it
//! has nothing to do.
//!
//! A hook must never stop an agent's tool call. Whatever goes wrong, it
//! ends with code 0 and prints nothing, and the next hook catches up. See
//! `docs/reference/book/13-architecture/harness-adapter.md#hooks-never-block`
//! and the "database is locked, or kiki's code fails" row in
//! `docs/reference/book/14-testing.md`.

use crate::support;

use std::ffi::OsString;

use kiki::store::SCHEMA_VERSION;
use support::{Home, KK_TEST, Run};

/// Fails the test unless the hook let the agent go on: code 0, no output.
fn expect_quiet_success(run: &Run) {
    run.expect_ok();
    assert!(run.stdout.is_empty(), "stdout: {}", run.stdout);
    assert!(run.stderr.is_empty(), "stderr: {}", run.stderr);
}

/// Writes `version` into the saved schema version, as a newer or older kk
/// would have left it.
fn set_schema_version(home: &Home, version: i64) {
    let conn = rusqlite::Connection::open(home.database()).unwrap();
    conn.execute(
        "UPDATE meta SET value = ?1 WHERE key = 'schema_version'",
        [version.to_string()],
    )
    .unwrap();
}

#[test]
fn a_hook_on_a_fresh_home_exits_0_and_creates_nothing() {
    let home = Home::new();

    for event in ["SessionStart", "PostToolBatch", "Stop"] {
        expect_quiet_success(&home.kk(&["hook", event]));
    }
    // A hook never migrates, so it does not make the database either.
    assert!(!home.state_dir().exists(), "the hook made the state folder");

    // The shipped `kk` has the same hidden command.
    expect_quiet_success(&home.shipped_kk(&["hook", "Stop"]));
    assert!(!home.state_dir().exists());
}

#[test]
fn a_hook_with_odd_arguments_still_exits_0() {
    // An exit code of 2 would stop the agent at some events, which is
    // what clap uses for arguments it refuses.
    let home = Home::new();
    expect_quiet_success(&home.kk(&["hook"]));
    expect_quiet_success(&home.kk(&["hook", "NoSuchEvent", "--what", "extra"]));
    expect_quiet_success(&home.kk(&["hook", "--no-such-flag"]));
    expect_quiet_success(&home.kk(&["--json", "hook", "--no-such-flag"]));

    // An ordinary command still refuses a typo with code 2.
    home.kk(&["ls", "--no-such-flag"]).expect_code(2);
}

#[test]
fn the_hook_command_is_hidden_from_help() {
    let home = Home::new();
    let help = home.kk(&["--help"]);
    help.expect_ok();
    assert!(help.stdout.contains("ls"));
    assert!(
        !help.stdout.contains("hook"),
        "help lists the hidden command:\n{}",
        help.stdout
    );
}

#[test]
fn a_hook_leaves_a_newer_or_older_schema_alone_and_exits_0() {
    let home = Home::new();
    home.kk(&["ls", "--json"]).expect_ok();

    // Newer: written by a newer kk that this one cannot read.
    set_schema_version(&home, SCHEMA_VERSION + 1);
    expect_quiet_success(&home.kk(&["hook", "Stop"]));
    assert_eq!(home.schema_version(), (SCHEMA_VERSION + 1).to_string());
    // A command, by contrast, refuses with code 1.
    home.kk(&["ls"]).expect_code(1);

    // Older: the hook does not migrate, and leaves that to the next
    // command.
    set_schema_version(&home, SCHEMA_VERSION - 1);
    expect_quiet_success(&home.kk(&["hook", "Stop"]));
    assert_eq!(home.schema_version(), (SCHEMA_VERSION - 1).to_string());
}

#[test]
fn a_hook_in_a_repo_runs_no_jj_and_works_without_jj_on_path() {
    let home = Home::new();
    let repo = home.repo("app");
    home.kk(&["ls", "--json"]).expect_ok();
    let calls_before = home.jj_calls().len();

    // With nothing to do, a hook only lists jj's operation heads. It runs
    // no jj (`docs/reference/book/13-architecture/op-log-watcher.md#cost`).
    expect_quiet_success(&home.kk_in(&repo, &["hook", "PostToolBatch"]));
    expect_quiet_success(&home.kk_in(&repo.join("src"), &["hook", "Stop"]));
    assert_eq!(home.jj_calls().len(), calls_before, "the hook ran jj");

    // With jj gone from PATH, the hook still exits 0.
    let mut command = home.command(KK_TEST);
    let env: Vec<(String, OsString)> = home.env();
    let path = env.iter().find(|(key, _)| key == "PATH").unwrap().1.clone();
    let without_fakes: Vec<_> = std::env::split_paths(&path)
        .filter(|dir| dir != &home.layout().bin())
        .collect();
    command
        .env("PATH", std::env::join_paths(without_fakes).unwrap())
        .args(["hook", "Stop"])
        .current_dir(&repo);
    expect_quiet_success(&Run::of(command));
}

#[test]
fn a_hook_exits_0_when_the_database_is_broken_or_busy() {
    let home = Home::new();
    let repo = home.repo("app");
    home.kk(&["ls", "--json"]).expect_ok();

    // Another program holds the write lock. In WAL mode a reader does
    // not wait for it.
    let holder = rusqlite::Connection::open(home.database()).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    expect_quiet_success(&home.kk_in(&repo, &["hook", "Stop"]));
    holder.execute_batch("ROLLBACK").unwrap();
    drop(holder);

    // The file is not a database at all.
    for name in ["state.db-wal", "state.db-shm"] {
        let _ = std::fs::remove_file(home.state_dir().join(name));
    }
    std::fs::write(home.database(), b"this is not a SQLite database").unwrap();
    expect_quiet_success(&home.kk_in(&repo, &["hook", "Stop"]));
    // A command reports the same problem instead of hiding it.
    home.kk(&["ls"]).expect_code(1);
}

#[test]
fn a_hook_exits_0_without_a_home_folder() {
    let home = Home::new();
    let mut command = home.command(KK_TEST);
    command.env_remove("HOME").args(["hook", "Stop"]);
    expect_quiet_success(&Run::of(command));
}
