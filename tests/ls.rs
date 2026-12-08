//! Fast end-to-end tests of `kk ls` and the state database.
//!
//! Each test runs `kk` with its own home folder and checks what a user
//! could see: output, exit codes, and saved rows. See
//! `docs/reference/book/14-testing.md#end-to-end-first`.

use crate::support;

use std::os::unix::fs::PermissionsExt;
use std::process::Stdio;

use kiki::store::SCHEMA_VERSION;
use serde_json::json;
use support::{Home, KK_TEST, Run};

#[test]
fn ls_on_a_new_home_lists_no_repos_and_creates_the_database() {
    let home = Home::new();

    let first = home.kk(&["ls", "--json"]);
    // The first number to compare with the 1-second budget for a fast test.
    println!("kk ls --json on a new home took {:?}", first.took);
    first.expect_ok();
    assert_eq!(first.json(), json!({ "repos": [] }));
    assert!(first.stderr.is_empty());

    // The state folder is private, because it will hold agents' messages.
    let mode = std::fs::metadata(home.state_dir())
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700);
    assert_eq!(home.schema_version(), SCHEMA_VERSION.to_string());
    let journal: String = home
        .db()
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .unwrap();
    assert_eq!(journal, "wal");

    // A second run finds the database ready and prints the same thing.
    let second = home.kk(&["ls", "--json"]);
    second.expect_ok();
    assert_eq!(second.json(), json!({ "repos": [] }));

    // Without --json, a person gets a sentence instead.
    let text = home.kk(&["ls"]);
    text.expect_ok();
    assert!(text.stdout.contains("kk init"));

    // The shipped `kk`, with no fakes, behaves the same.
    let shipped = home.shipped_kk(&["ls", "--json"]);
    shipped.expect_ok();
    assert_eq!(shipped.json(), json!({ "repos": [] }));
}

#[test]
fn many_first_runs_at_once_all_succeed() {
    // Two commands may start the first migration together. The schema chapter
    // says the second waits for the lock and finds nothing to do.
    let home = Home::new();
    let children: Vec<_> = (0..8)
        .map(|_| {
            let mut command = home.command(KK_TEST);
            command
                .args(["ls", "--json"])
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("start kk")
        })
        .collect();
    for child in children {
        let output = child.wait_with_output().unwrap();
        let run = Run {
            code: output.status.code(),
            signal: None,
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            took: Default::default(),
        };
        run.expect_ok();
        assert_eq!(run.json(), json!({ "repos": [] }));
    }
    assert_eq!(home.schema_version(), SCHEMA_VERSION.to_string());
}

#[test]
fn a_database_from_a_newer_kk_is_refused_and_left_alone() {
    let home = Home::new();
    std::fs::create_dir_all(home.state_dir()).unwrap();
    {
        let conn = rusqlite::Connection::open(home.database()).unwrap();
        conn.execute_batch(
            "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT;
             INSERT INTO meta VALUES ('schema_version', '99');",
        )
        .unwrap();
    }

    let output = home.kk(&["ls", "--json"]);
    output.expect_code(1);
    let error = &output.json()["error"];
    assert_eq!(error["code"], 1);
    assert_eq!(error["reason"], "schema_newer");
    let message = error["message"].as_str().unwrap();
    assert!(
        message.contains("99") && message.contains(&SCHEMA_VERSION.to_string()),
        "{message}"
    );
    assert_eq!(home.schema_version(), "99");

    // Without --json, the error goes to standard error as text.
    let text = home.kk(&["ls"]);
    text.expect_code(1);
    assert!(text.stdout.is_empty());
    assert!(text.stderr.starts_with("kk: "));
}
