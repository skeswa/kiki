//! Fast end-to-end tests of `kk ls` and the state database.
//!
//! Each test runs the real `kk` program with its own home folder and checks
//! what a user could see: output, exit codes, and saved rows. See
//! `docs/reference/book/14-testing.md#end-to-end-first`.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Instant;

use serde_json::{Value, json};

/// A home folder that only this test uses, deleted when the test ends.
struct Home {
    dir: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        Home {
            dir: tempfile::tempdir().expect("create a temporary home folder"),
        }
    }

    fn state_dir(&self) -> PathBuf {
        self.dir.path().join(".local/share/kiki")
    }

    fn database(&self) -> PathBuf {
        self.state_dir().join("state.db")
    }

    /// Starts `kk` with only `HOME` and `PATH` set, so the developer's own
    /// settings cannot leak into the test.
    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kk"));
        command
            .args(args)
            .env_clear()
            .env("HOME", self.dir.path())
            .env("PATH", std::env::var_os("PATH").unwrap_or_default());
        command
    }

    fn kk(&self, args: &[&str]) -> Output {
        self.command(args).output().expect("run kk")
    }
}

fn stdout_json(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "stdout is not one JSON object ({error}): {}",
            String::from_utf8_lossy(&output.stdout)
        )
    })
}

fn saved_version(database: &Path) -> String {
    let conn = rusqlite::Connection::open(database).expect("open the state database");
    conn.query_row(
        "SELECT value FROM meta WHERE key = 'schema_version'",
        [],
        |row| row.get(0),
    )
    .expect("read schema_version")
}

#[test]
fn ls_on_a_new_home_lists_no_repos_and_creates_the_database() {
    let home = Home::new();

    let started = Instant::now();
    let first = home.kk(&["ls", "--json"]);
    // The first number to compare with the 1-second budget for a fast test.
    println!("kk ls --json on a new home took {:?}", started.elapsed());

    assert_eq!(
        first.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&first.stderr)
    );
    assert_eq!(stdout_json(&first), json!({ "repos": [] }));
    assert!(first.stderr.is_empty());

    // The state folder is private, because it will hold agents' messages.
    let mode = std::fs::metadata(home.state_dir())
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700);
    assert_eq!(saved_version(&home.database()), "1");
    let conn = rusqlite::Connection::open(home.database()).unwrap();
    let journal: String = conn
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .unwrap();
    assert_eq!(journal, "wal");

    // A second run finds the database ready and prints the same thing.
    let second = home.kk(&["ls", "--json"]);
    assert_eq!(second.status.code(), Some(0));
    assert_eq!(stdout_json(&second), json!({ "repos": [] }));

    // Without --json, a person gets a sentence instead.
    let text = home.kk(&["ls"]);
    assert_eq!(text.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&text.stdout).contains("kk init"));
}

#[test]
fn many_first_runs_at_once_all_succeed() {
    // Two commands may start the first migration together. The schema chapter
    // says the second waits for the lock and finds nothing to do.
    let home = Home::new();
    let children: Vec<_> = (0..8)
        .map(|_| {
            home.command(&["ls", "--json"])
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("start kk")
        })
        .collect();
    for child in children {
        let output = child.wait_with_output().unwrap();
        assert_eq!(stdout_json(&output), json!({ "repos": [] }));
        assert_eq!(
            output.status.code(),
            Some(0),
            "stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    assert_eq!(saved_version(&home.database()), "1");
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
    assert_eq!(output.status.code(), Some(1));
    let error = &stdout_json(&output)["error"];
    assert_eq!(error["code"], 1);
    assert_eq!(error["reason"], "schema_newer");
    let message = error["message"].as_str().unwrap();
    assert!(message.contains("99") && message.contains('1'), "{message}");
    assert_eq!(saved_version(&home.database()), "99");

    // Without --json, the error goes to standard error as text.
    let text = home.kk(&["ls"]);
    assert_eq!(text.status.code(), Some(1));
    assert!(text.stdout.is_empty());
    assert!(String::from_utf8_lossy(&text.stderr).starts_with("kk: "));
}
