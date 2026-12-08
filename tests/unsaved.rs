//! End-to-end tests of unsaved files: files that jj did not save and that
//! are not ignored (`docs/reference/book/02-invariants.md#unsaved-files`).
//!
//! Each test makes a real jj repo and a thread folder and writes files into
//! it. `kk close` is built, so its rows run the real `kk`. A fold and
//! automatic cleanup are not built yet, so for them the tests call kiki's
//! guard itself, which each will call before it moves anything, with real
//! jj through the shim and the real database. The rows are in
//! `docs/reference/book/14-testing.md#no-edit-is-lost`.

use crate::support;

use std::path::PathBuf;

use kiki::failure::Failure;
use kiki::operations::Context;
use kiki::thread::unsaved::{self, Action};
use serde_json::{Value, json};
use support::Home;

/// Twice jj's default limit for a new file, which is 1 MiB.
const TOO_BIG: usize = 2 * 1024 * 1024;

/// A thread `tests` in a fresh repo.
struct Thread {
    home: Home,
    repo: PathBuf,
    id: String,
    folder: PathBuf,
}

fn thread() -> Thread {
    let home = Home::new();
    let repo = home.repo("app");
    let repo_id = home.register(&repo);
    let made = home.add_thread(&repo, &repo_id, "tests");
    Thread {
        home,
        repo,
        id: made.id,
        folder: made.workspace,
    }
}

impl Thread {
    /// Writes `size` bytes into `path`, inside the thread's folder.
    fn write(&self, path: &str, size: usize) -> Vec<u8> {
        let path = self.folder.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let bytes: Vec<u8> = (0..size).map(|at| (at % 251) as u8).collect();
        std::fs::write(&path, &bytes).unwrap();
        bytes
    }

    fn guard(&self, action: Action) -> Result<(), Failure> {
        let outside = self.home.outside();
        let cx = Context::new(&outside, self.home.state_dir());
        let mut store = self.home.store();
        unsaved::guard(&cx, &mut store, &self.id, action, &[])
    }

    /// The refusal, which must exit with code 4.
    fn refused(&self, action: Action) -> Failure {
        let failure = self.guard(action).expect_err("an unsaved file must refuse");
        assert_eq!(failure.code, 4, "{failure:?}");
        assert_eq!(failure.reason, unsaved::REASON);
        failure
    }

    /// The thread shape's two fields, read from the saved row.
    fn shape(&self) -> Value {
        unsaved::unfinished(self.home.store().reader(), &self.id)
            .unwrap()
            .shape()
    }

    /// The files that jj saved in the thread's working revision.
    fn saved_by_jj(&self) -> Vec<String> {
        self.home
            .jj(&self.folder, &["file", "list"])
            .lines()
            .map(str::to_string)
            .collect()
    }

    fn unsaved_events(&self) -> Vec<Value> {
        self.home
            .events()
            .into_iter()
            .filter(|event| event["kind"] == "unsaved_files")
            .map(|event| serde_json::from_str(event["detail"].as_str().unwrap()).unwrap())
            .collect()
    }
}

#[test]
fn a_new_file_above_jjs_size_limit_is_named_although_jj_exits_0() {
    let thread = thread();
    thread.write("small.txt", 10);
    thread.write("big.bin", TOO_BIG);
    thread.write("sub dir/big file.bin", TOO_BIG + 1);
    // Names that hold the separators of jj's warning, and a line break.
    thread.write("odd: name (1).bin", TOO_BIG);
    thread.write("line\nbreak.bin", TOO_BIG);
    // An ignored file is not unsaved, however big.
    std::fs::write(thread.folder.join(".gitignore"), "secret.bin\n").unwrap();
    thread.write("secret.bin", TOO_BIG);
    let expected = [
        "big.bin",
        "line\nbreak.bin",
        "odd: name (1).bin",
        "sub dir/big file.bin",
    ];

    let failure = thread.refused(Action::Close);
    for name in expected {
        assert!(
            failure.message.contains(&format!("{name:?}")),
            "{name:?} is not named: {}",
            failure.message
        );
    }
    assert!(
        !failure.message.contains("secret.bin"),
        "{}",
        failure.message
    );
    assert!(
        failure.message.contains(".gitignore"),
        "{}",
        failure.message
    );
    assert_eq!(
        failure.next,
        vec![format!(
            "jj config set --repo snapshot.max-new-file-size {}",
            TOO_BIG + 1
        )]
    );

    // jj exited with 0, yet did not save the big files.
    let status = thread
        .home
        .jj_calls()
        .into_iter()
        .rfind(|call| {
            call["args"]
                == json!([
                    "--no-pager",
                    "--color=never",
                    "--config=fsmonitor.backend=none",
                    "status"
                ])
        })
        .expect("kiki ran jj status");
    assert_eq!(status["code"], 0);
    assert_eq!(
        status["cwd"],
        json!(std::fs::canonicalize(&thread.folder).unwrap())
    );
    assert_eq!(
        thread.saved_by_jj(),
        vec![".gitignore", "README.md", "small.txt", "src/app.txt"]
    );

    // The row names them, and they count as unfinished work.
    assert_eq!(
        thread.shape(),
        json!({ "unfinished_files": 4, "unsaved_files": expected })
    );
    assert_eq!(
        thread.unsaved_events(),
        vec![json!({ "files": expected, "before": [] })]
    );

    // Asking again refuses the same way and records nothing new.
    let again = thread.refused(Action::Close);
    assert_eq!(again.message, failure.message);
    assert_eq!(thread.unsaved_events().len(), 1);
}

#[test]
fn close_fold_and_cleanup_refuse_until_the_file_is_ignored_saved_or_moved() {
    let thread = thread();
    // A clean folder has nothing to refuse, and nothing to record.
    thread.guard(Action::Close).unwrap();
    assert_eq!(
        thread.shape(),
        json!({ "unfinished_files": 0, "unsaved_files": [] })
    );
    assert!(thread.unsaved_events().is_empty());

    let bytes = thread.write("big.bin", TOO_BIG);
    for (action, says) in [
        (Action::Close, "kk close refuses"),
        (Action::Fold, "the fold refuses"),
        (Action::Cleanup, "cleanup refuses"),
    ] {
        let failure = thread.refused(action);
        assert!(failure.message.starts_with(says), "{}", failure.message);
        assert!(failure.message.contains("\"big.bin\""));
        assert!(thread.folder.join("big.bin").is_file());
    }

    // Ignore it: allowed. The file stays on disk, byte for byte.
    std::fs::write(thread.folder.join(".gitignore"), "big.bin\n").unwrap();
    thread.guard(Action::Close).unwrap();
    assert_eq!(std::fs::read(thread.folder.join("big.bin")).unwrap(), bytes);
    assert_eq!(thread.shape()["unsaved_files"], json!([]));

    // Raise jj's limit with the command the refusal suggests: jj saves it.
    thread.write("huge.bin", TOO_BIG);
    let failure = thread.refused(Action::Cleanup);
    let next: Vec<&str> = failure.next[0].split(' ').collect();
    assert_eq!(next[0], "jj");
    thread.home.jj(&thread.folder, &next[1..]);
    thread.guard(Action::Cleanup).unwrap();
    assert!(thread.saved_by_jj().contains(&"huge.bin".to_string()));

    // Move it out of the folder.
    thread.write("other.bin", TOO_BIG * 2);
    thread.refused(Action::Fold);
    std::fs::rename(
        thread.folder.join("other.bin"),
        thread.home.path().join("other.bin"),
    )
    .unwrap();
    thread.guard(Action::Fold).unwrap();

    let lists: Vec<Value> = thread
        .unsaved_events()
        .into_iter()
        .map(|detail| detail["files"].clone())
        .collect();
    assert_eq!(
        lists,
        vec![
            json!(["big.bin"]),
            json!([]),
            json!(["huge.bin"]),
            json!([]),
            json!(["other.bin"]),
            json!([]),
        ]
    );
}

#[test]
fn a_file_that_jj_was_told_not_to_track_is_unsaved() {
    let thread = thread();
    thread.home.jj(
        &thread.folder,
        &["config", "set", "--repo", "snapshot.auto-track", "none()"],
    );
    thread.write("notes.md", 10);
    thread.write("drafts/a.md", 10);
    thread.write("drafts/b.md", 10);
    // A file jj already tracks is still saved.
    std::fs::write(thread.folder.join("README.md"), "# app, edited\n").unwrap();

    let failure = thread.refused(Action::Close);
    assert!(
        failure.message.contains("\"drafts/\""),
        "{}",
        failure.message
    );
    // Small files need no bigger limit, so there is no command to suggest.
    assert!(failure.next.is_empty(), "{:?}", failure.next);
    assert_eq!(
        thread.shape()["unsaved_files"],
        json!(["drafts/", "notes.md"])
    );
    assert_eq!(
        thread.home.jj(&thread.folder, &["diff", "--name-only"]),
        "README.md\n"
    );
}

#[test]
fn a_stale_folder_is_an_error_and_never_reads_as_no_unsaved_files() {
    let thread = thread();
    thread.write("big.bin", TOO_BIG);
    // Moving the folder's revision from the main folder makes the thread's
    // folder stale, so jj refuses to snapshot it at all.
    thread.home.jj(
        &thread.repo,
        &["rebase", "-r", "app-kiki-tests@", "-d", "root()"],
    );

    let failure = thread.guard(Action::Close).expect_err("a stale folder");
    assert_eq!(failure.reason, "jj_failed", "{failure:?}");
    assert_eq!(failure.code, 1);
    assert!(failure.message.contains("stale"), "{}", failure.message);
    assert!(thread.unsaved_events().is_empty());
}

#[test]
fn a_warning_kiki_cannot_read_is_an_error_not_silence() {
    for stderr in [
        // A line that does not look like jj 0.46.0's.
        "Warning: Refused to snapshot some files:\n  big.bin is too big\nHint: fix it",
        // The heading with no files under it.
        "Warning: Refused to snapshot some files:\nHint: fix it",
    ] {
        let thread = thread();
        thread.write("big.bin", TOO_BIG);
        thread.home.jj_fault(
            "garbled",
            json!({"match": ["status"], "action": "fail", "exit_code": 0, "stderr": stderr}),
        );
        let failure = thread.guard(Action::Cleanup).expect_err("unreadable");
        assert_eq!(failure.reason, "jj_unreadable", "{failure:?}");
        assert_eq!(failure.code, 5);
        assert!(thread.unsaved_events().is_empty());
    }
}

#[test]
fn kk_close_names_an_unsaved_file_and_closes_once_it_is_ignored() {
    let thread = thread();
    let kk = |args: &[&str]| thread.home.kk_in(&thread.repo, args);
    let bytes = thread.write("big.bin", TOO_BIG);

    for _ in 0..2 {
        let run = kk(&["close", "tests", "--unfinished", "--json"]);
        run.expect_code(4);
        let error = &run.json()["error"];
        assert_eq!(error["reason"], unsaved::REASON);
        let message = error["message"].as_str().unwrap();
        assert!(message.contains("\"big.bin\""), "{message}");
        assert!(thread.folder.join("big.bin").is_file());
    }
    assert_eq!(
        thread.home.rows("SELECT lifecycle FROM threads")[0]["lifecycle"],
        "active"
    );

    // Ignoring it lets the close go on, and the ignored file goes to the
    // trash with the folder, byte for byte.
    std::fs::write(thread.folder.join(".gitignore"), "big.bin\n").unwrap();
    let run = kk(&["close", "tests", "--unfinished", "--json"]);
    run.expect_ok();
    let moved = thread.home.rows("SELECT trash_path FROM trash");
    let moved = PathBuf::from(moved[0]["trash_path"].as_str().unwrap());
    assert_eq!(std::fs::read(moved.join("big.bin")).unwrap(), bytes);
}
