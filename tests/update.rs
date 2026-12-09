//! Saving and proving before anything moves a file: base updates of the
//! "Move" and "Rewritten" shapes, byte for byte. The rows are in the "No
//! edit is lost" table of `docs/reference/book/14-testing.md`, and the
//! crash tests follow its "Crash tests" section.
//!
//! Hooks, `kk sync`, and `kk watch` start updates at safe moments; those
//! paths are tested in `tests/moments.rs`, `tests/bases.rs`, and
//! `tests/notes.rs`. These tests are about the steps of one update, so
//! most start it with `kk-test drive update <thread> <revset>`, which
//! skips the safe-moment check and takes any target. Every other part is
//! real: `kk`, SQLite, files, and jj.

use crate::support;

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use kiki::operations::{forward_stop_points, undo_stop_points};
use kiki::update::{Entry, SWAP_HALF, UPDATE};
use serde_json::{Value, json};
use support::{Home, Run, Thread, wait_for};

/// The files of a folder, as the proof compares them. jj's and Git's own
/// records are left out.
type Folder = BTreeMap<String, Entry>;

/// A repo `app` with `auth` on trunk and its child `tests`. `auth` has
/// finished A1, which ignores `.env`, and `tests` sits on A1 with B1.
struct World {
    home: Home,
    repo: PathBuf,
    tests: Thread,
    /// The commit `tests` is moved onto.
    target: String,
    /// What `tests` held before the update.
    before: Folder,
}

/// 2 MiB, above jj's 1 MiB limit for new files, so jj does not save it.
const BIG: usize = 2 * 1024 * 1024;

fn base_world() -> (Home, PathBuf, Thread, Thread) {
    let (home, (repo, auth, tests)) = Home::prepared("update-base", build_base_world);
    (home, repo, auth, tests)
}

fn build_base_world(home: &Home) -> (PathBuf, Thread, Thread) {
    let repo = home.repo("app");
    let repo_id = home.register(&repo);
    let repo = std::fs::canonicalize(repo).unwrap();
    let auth = home.add_thread(&repo, &repo_id, "auth");
    write(&auth.workspace, ".gitignore", b".env\n");
    write(
        &auth.workspace,
        "shared.txt",
        b"l1\nl2\nl3\nl4\nl5\nl6\nl7\nl8\n",
    );
    write(&auth.workspace, "gone.txt", b"gone\n");
    home.jj(&auth.workspace, &["commit", "-m", "A1"]);
    let (a1, a1_change) = ids(home, &repo, "description(substring:A1)");

    let tests = home.add_thread(&repo, &repo_id, "tests");
    home.jj(&tests.workspace, &["new", &a1]);
    home.write_db(|tx| {
        tx.execute(
            "UPDATE threads SET parent_id = ?1, synced_base = ?2, base_change = ?3
             WHERE thread_id = ?4",
            rusqlite::params![auth.id, a1, a1_change, tests.id],
        )
        .unwrap();
    });
    write(
        &tests.workspace,
        "shared.txt",
        b"l1\nl2\nl3\nl4\nl5\nl6\nl7\nB8\n",
    );
    home.jj(&tests.workspace, &["commit", "-m", "B1"]);
    (repo, auth, tests)
}

/// Edits of every kind in `tests`, left unsaved on disk: edited, new,
/// renamed, deleted, binary, executable, linked, ignored, and too large.
fn edit_everything(tests: &Thread) {
    let dir = &tests.workspace;
    let mut app = std::fs::read(dir.join("src/app.txt")).unwrap();
    app.extend_from_slice(b"edited by tests\n");
    write(dir, "src/app.txt", &app);
    write(dir, "new.txt", b"new\n");
    std::fs::create_dir_all(dir.join("docs")).unwrap();
    std::fs::rename(dir.join("README.md"), dir.join("docs/README.md")).unwrap();
    std::fs::remove_file(dir.join("gone.txt")).unwrap();
    write(
        dir,
        "bin.dat",
        &(0..=255u8).cycle().take(4096).collect::<Vec<_>>(),
    );
    write(dir, "run.sh", b"#!/bin/sh\necho hi\n");
    std::fs::set_permissions(dir.join("run.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::os::unix::fs::symlink("src/app.txt", dir.join("link")).unwrap();
    write(dir, ".env", b"SECRET=tests\n");
    let big: Vec<u8> = (0..BIG).map(|i| (i % 251) as u8).collect();
    write(dir, "big.bin", &big);
}

/// The base also adds a file named like the ignored `.env` and the large
/// `big.bin`, as observation 10 asks
/// (`docs/reference/book/15-build-sequencing.md#observations`).
fn base_adds_same_names(home: &Home, auth: &Thread) {
    write(&auth.workspace, ".env", b"SECRET=base\n");
    write(&auth.workspace, "big.bin", b"base big\n");
    home.jj(
        &auth.workspace,
        &["file", "track", "--include-ignored", ".env"],
    );
}

/// The "Move" shape: `auth` finishes A2, which changes line 1 of
/// `shared.txt` and adds files, while `tests` has unsaved edits.
fn moving_world() -> World {
    let (home, repo, auth, tests) = base_world();
    write(
        &auth.workspace,
        "shared.txt",
        b"A1x\nl2\nl3\nl4\nl5\nl6\nl7\nl8\n",
    );
    write(&auth.workspace, "a2.txt", b"from A2\n");
    base_adds_same_names(&home, &auth);
    home.jj(&auth.workspace, &["commit", "-m", "A2"]);
    let (target, _) = ids(&home, &repo, "description(substring:A2)");
    edit_everything(&tests);
    let before = folder(&tests.workspace);
    World {
        home,
        repo,
        tests,
        target,
        before,
    }
}

/// The "Rewritten" shape: `auth` changes A1 itself, so jj rebuilds B1 and
/// `tests` goes stale while its edits are only on disk.
fn stale_world() -> World {
    let (home, repo, auth, tests) = base_world();
    edit_everything(&tests);
    write(&auth.workspace, "a1b.txt", b"added to A1\n");
    base_adds_same_names(&home, &auth);
    home.jj(&auth.workspace, &["squash"]);
    let (target, _) = ids(&home, &repo, "description(substring:A1)");
    let before = folder(&tests.workspace);
    World {
        home,
        repo,
        tests,
        target,
        before,
    }
}

impl World {
    fn update(&self) -> Run {
        self.home.drive(&["update", "tests", &self.target])
    }

    fn update_row(&self) -> Value {
        self.home
            .rows("SELECT * FROM base_updates ORDER BY created_at")
            .pop()
            .expect("an update row")
    }

    /// Whether `tests` now sits on the target.
    fn on_target(&self) -> bool {
        let found = self.read(&[
            "log",
            "--no-graph",
            "-r",
            &format!("{} & ::\"{}\"@", self.target, ws_name(&self.tests)),
            "-T",
            "commit_id",
        ]);
        !found.trim().is_empty()
    }

    /// jj, reading only, from the main folder.
    fn read(&self, args: &[&str]) -> String {
        let mut all = vec!["--ignore-working-copy"];
        all.extend_from_slice(args);
        self.home.jj(&self.repo, &all)
    }

    /// What `tests` should hold after a good update: its own bytes, the
    /// base's new files, and both edits of `shared.txt`.
    fn expected(&self, new_files: &[(&str, &[u8])]) -> Folder {
        let mut want = self.before.clone();
        for (path, bytes) in new_files {
            want.insert(path.to_string(), file(bytes, false));
        }
        want
    }

    fn recovery(&self) -> PathBuf {
        PathBuf::from(self.update_row()["recovery_path"].as_str().unwrap())
    }
}

#[test]
fn a_move_keeps_every_kind_of_edit_byte_for_byte() {
    let w = moving_world();
    let run = w.update();
    run.expect_ok();
    let answer = run.json();
    assert_eq!(answer["state"], "done", "{answer}");

    assert!(w.on_target());
    let mut want = w.expected(&[("a2.txt", b"from A2\n")]);
    want.insert(
        "shared.txt".into(),
        file(b"A1x\nl2\nl3\nl4\nl5\nl6\nl7\nB8\n", false),
    );
    assert_folder(&folder(&w.tests.workspace), &want);

    // jj left the folder's own `.env` and `big.bin` alone, and kiki says so
    // in the note the agent gets.
    assert_eq!(answer["skipped"], json!([".env", "big.bin"]));
    let notes = w.home.rows("SELECT text FROM notes WHERE kind = 'update'");
    assert_eq!(notes.len(), 1);
    let note = notes[0]["text"].as_str().unwrap();
    assert!(
        note.contains("jj left these files as this folder had them")
            && note.contains(": .env, big.bin."),
        "{note}"
    );
    assert_eq!(answer["conflicts"], json!([]));
    let changed = answer["changed"].as_array().unwrap();
    assert!(changed.contains(&json!("a2.txt")) && changed.contains(&json!("shared.txt")));

    // The recovery copy holds the whole folder as it was, and the save
    // named the large file that jj refused.
    let recovery = w.recovery();
    assert_folder(&folder(&recovery.join("files")), &w.before);
    let saved: Value = read_json(&recovery.join("saved.json"));
    // The update's event says it swapped, and how long the clone took. The
    // time is real, so only its type is checked.
    let done: Value = serde_json::from_str(
        w.home.events_of("update_done")[0]["detail"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(done["mode"], "swap");
    assert!(done["clone_ms"].is_u64(), "{done}");
    assert!(w.home.events_of("updates_in_place").is_empty());
    let listed = w.home.kk_in(&w.repo, &["repo", "ls", "--json"]);
    listed.expect_ok();
    assert_eq!(listed.json()["repos"][0]["updates_in_place"], json!(false));
    assert_eq!(saved["mode"], "swap");
    assert_eq!(saved["unsaved"], json!(["big.bin"]));
    assert_eq!(
        std::fs::metadata(&recovery).unwrap().permissions().mode() & 0o777,
        0o700
    );
    let trash = w.home.rows("SELECT kind, state, trash_path FROM trash");
    assert_eq!(
        trash,
        vec![
            json!({"kind": "recovery", "state": "held", "trash_path": recovery.to_string_lossy()})
        ]
    );

    let row = w.update_row();
    assert_eq!(row["state"], "done");
    assert_eq!(row["shape"], "move");
    let thread = w.home.rows(&format!(
        "SELECT synced_base FROM threads WHERE thread_id = '{}'",
        w.tests.id
    ));
    assert_eq!(thread[0]["synced_base"], json!(w.target));
    assert_eq!(w.home.events_of("update_done").len(), 1);

    // jj sees the folder as kiki left it: no file it holds was lost, and
    // jj is not confused about which files it wrote.
    let status = w.home.jj(&w.tests.workspace, &["status"]);
    assert!(status.contains("A new.txt"), "{status}");
    assert!(!status.contains("stale"), "{status}");
    assert_folder(&folder(&w.tests.workspace), &want);
}

#[test]
fn a_stale_folder_gets_every_edit_back_and_loses_its_second_copy() {
    let w = stale_world();
    // The folder is stale: jj refuses to read it.
    let mut stale = w.home.command(w.home.layout().program("jj"));
    stale.arg("status").current_dir(&w.tests.workspace);
    assert!(Run::of(stale).stderr.contains("stale"));

    let run = w.update();
    run.expect_ok();
    let answer = run.json();
    assert_eq!(answer["state"], "done", "{answer}");
    assert_eq!(w.update_row()["shape"], "rewritten");
    assert_folder(
        &folder(&w.tests.workspace),
        &w.expected(&[("a1b.txt", b"added to A1\n")]),
    );

    // The copy existed before jj moved anything, and jj's warning named
    // the large file.
    let recovery = w.recovery();
    assert_folder(&folder(&recovery.join("files")), &w.before);
    let prepared: Value = read_json(&recovery.join("prepared.json"));
    assert!(
        prepared["unsaved"]
            .as_array()
            .unwrap()
            .contains(&json!("big.bin"))
    );
    assert_eq!(prepared["copies"].as_array().unwrap().len(), 1);

    // Only after the proof did the second copy of `@` go, so the thread is
    // one straight chain again and not diverged.
    let copy = prepared["copies"][0].as_str().unwrap();
    assert_eq!(
        w.read(&["log", "--no-graph", "-r", copy, "-T", "hidden"]),
        "true"
    );
    let status = w.home.kk_in(&w.repo, &["status", "tests", "--json"]);
    status.expect_ok();
    assert_eq!(status.json()["conditions"], json!(["unfinished"]));
}

#[test]
fn without_cloning_kiki_copies_what_jj_does_not_save_and_moves_in_place() {
    let w = moving_world();
    std::fs::write(w.home.layout().no_clone(), "").unwrap();
    let run = w.update();
    run.expect_ok();
    assert_eq!(run.json()["state"], "done", "{}", run.stdout);
    let mut want = w.expected(&[("a2.txt", b"from A2\n")]);
    want.insert(
        "shared.txt".into(),
        file(b"A1x\nl2\nl3\nl4\nl5\nl6\nl7\nB8\n", false),
    );
    assert_folder(&folder(&w.tests.workspace), &want);
    // Only the files jj does not save were copied: the large one, and the
    // ignored one whose name the new base adds.
    let recovery = w.recovery();
    let copied = folder(&recovery.join("files"));
    assert_eq!(copied.keys().collect::<Vec<_>>(), [".env", "big.bin"]);
    assert_eq!(copied[".env"], w.before[".env"]);
    assert_eq!(copied["big.bin"], w.before["big.bin"]);
    assert!(!recovery.join("move").exists());

    // Moving in place is less safe, so the first time is loud (D-0031),
    // and `kk repo ls` keeps saying so. Nothing was cloned.
    let loud = w.home.events_of("updates_in_place");
    assert_eq!(loud.len(), 1, "{loud:?}");
    assert_eq!(loud[0]["level"], "loud");
    let done: Value = serde_json::from_str(
        w.home.events_of("update_done")[0]["detail"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(done["mode"], "in_place");
    assert_eq!(done["clone_ms"], Value::Null);
    let listed = w.home.kk_in(&w.repo, &["repo", "ls", "--json"]);
    listed.expect_ok();
    assert_eq!(listed.json()["repos"][0]["updates_in_place"], json!(true));
    let text = w.home.kk_in(&w.repo, &["repo", "ls"]);
    assert!(
        text.stdout.contains("move files in place"),
        "{}",
        text.stdout
    );

    // A second update that moves in place adds no second loud event.
    w.home.jj(
        &w.repo,
        &[
            "--ignore-working-copy",
            "new",
            "--no-edit",
            &w.target,
            "-m",
            "A3",
        ],
    );
    let (a3, _) = ids(&w.home, &w.repo, "description(substring:A3)");
    let again = w.home.drive(&["update", "tests", &a3]);
    again.expect_ok();
    assert_eq!(again.json()["state"], "done", "{}", again.stdout);
    assert_eq!(w.home.events_of("update_done").len(), 2);
    assert_eq!(w.home.events_of("updates_in_place").len(), 1);
}

#[test]
fn without_cloning_a_stale_folder_is_copied_whole_and_brought_back_in_place() {
    let w = stale_world();
    std::fs::write(w.home.layout().no_clone(), "").unwrap();
    let run = w.update();
    run.expect_ok();
    assert_eq!(run.json()["state"], "done", "{}", run.stdout);
    assert_folder(
        &folder(&w.tests.workspace),
        &w.expected(&[("a1b.txt", b"added to A1\n")]),
    );
    assert_folder(&folder(&w.recovery().join("files")), &w.before);
}

#[test]
fn a_recovery_folder_that_cannot_be_written_moves_nothing() {
    let w = stale_world();
    std::fs::create_dir_all(w.home.state_dir()).unwrap();
    std::fs::write(w.home.state_dir().join("recovery"), "in the way").unwrap();
    let run = w.update();
    run.expect_code(4);
    assert!(run.stderr.contains("could not save"), "{}", run.stderr);

    assert_eq!(w.update_row()["state"], "waiting");
    assert_folder(&folder(&w.tests.workspace), &w.before);
    // Catch-up wrote one `update_waiting` event when it saw the child
    // behind. The cut-short update writes one more, with its reason.
    let cut_short: Vec<Value> = w
        .home
        .events_of("update_waiting")
        .iter()
        .map(|event| serde_json::from_str(event["detail"].as_str().unwrap()).unwrap())
        .filter(|detail: &Value| detail["reason"].is_string())
        .collect();
    assert_eq!(cut_short.len(), 1, "{cut_short:?}");
    let status = w.home.kk_in(&w.repo, &["status", "tests", "--json"]);
    let conditions = status.json()["conditions"].clone();
    assert!(
        conditions.as_array().unwrap().contains(&json!("behind")),
        "{conditions}"
    );
}

#[test]
fn a_byte_changed_after_the_move_means_recovery_with_the_copy_kept() {
    let w = moving_world();
    let app = w.tests.workspace.join("src/app.txt");
    w.home.jj_fault(
        "flip",
        json!({"match": ["rebase"], "action": "flip_byte", "path": app, "offset": 0}),
    );
    let run = w.update();
    run.expect_ok();
    let answer = run.json();
    assert_eq!(answer["state"], "recovery", "{answer}");

    let row = w.update_row();
    assert_eq!(row["state"], "recovery");
    let recovery = w.recovery();
    assert_eq!(
        folder(&recovery.join("files"))["src/app.txt"],
        w.before["src/app.txt"]
    );
    // No trash entry, so the copy cannot expire while recovery lasts.
    assert!(w.home.rows("SELECT 1 FROM trash").is_empty());

    let loud = w.home.events_of("recovery");
    assert_eq!(loud.len(), 1);
    assert_eq!(loud[0]["level"], "loud");
    let detail: Value = serde_json::from_str(loud[0]["detail"].as_str().unwrap()).unwrap();
    assert_eq!(detail["failures"][0]["path"], "src/app.txt");
    let notes = w
        .home
        .rows("SELECT kind, text FROM notes WHERE kind = 'recovery'");
    assert_eq!(notes.len(), 1);
    assert!(notes[0]["text"].as_str().unwrap().contains("src/app.txt"));

    let status = w.home.kk_in(&w.repo, &["status", "tests", "--json"]);
    let conditions = status.json()["conditions"].clone();
    assert!(
        conditions.as_array().unwrap().contains(&json!("recovery")),
        "{conditions}"
    );
    // A new update waits for `kk inbox`.
    w.update().expect_code(4);

    // The watcher sends the loud notification.
    let _watching = w.home.start_watcher();
    let sent = wait_for("the recovery notification", Duration::from_secs(10), || {
        w.home
            .notifications()
            .into_iter()
            .find(|sent| sent["event"]["kind"] == "recovery")
    });
    assert_eq!(sent["sound"], true);
}

/// The new base turns folder `cfg/` into a file `cfg`, while the thread's
/// `cfg/` also holds an ignored `.env`. Trading the whole folder away
/// would carry the `.env` out of the folder, and an update must never
/// move it (`docs/reference/book/02-invariants.md#the-one-limit`). Returns
/// the home, the thread, and what `kk-test drive update` printed.
///
/// With `copy_has_a_file`, a program replaces the copy's `cfg/` with a
/// file right after jj moves it, as a jj that does not leave the folder
/// alone would.
fn folder_becomes_a_file(copy_has_a_file: bool) -> (Home, Thread, Value) {
    let (home, repo, auth, tests) = base_world();
    write(&auth.workspace, "cfg/a.txt", b"a\n");
    home.jj(&auth.workspace, &["commit", "-m", "A2"]);
    let (a2, a2_change) = ids(&home, &repo, "description(substring:A2)");
    home.jj(&tests.workspace, &["rebase", "-b", "@", "-d", &a2]);
    home.write_db(|tx| {
        tx.execute(
            "UPDATE threads SET synced_base = ?1, base_change = ?2 WHERE thread_id = ?3",
            [&a2, &a2_change, &tests.id],
        )
        .unwrap();
    });
    write(&tests.workspace, "cfg/.env", b"SECRET=tests\n");
    std::fs::remove_dir_all(auth.workspace.join("cfg")).unwrap();
    write(&auth.workspace, "cfg", b"now a file\n");
    home.jj(&auth.workspace, &["commit", "-m", "A3"]);
    let (a3, _) = ids(&home, &repo, "description(substring:A3)");
    if copy_has_a_file {
        let copies = home.path().join(".local/share/kiki/recovery");
        let script = format!(
            "for c in '{}'/*/move/cfg; do rm -rf \"$c\"; printf 'now a file\\n' > \"$c\"; done",
            copies.display()
        );
        home.jj_fault(
            "file",
            json!({"match": ["rebase"], "action": "run", "when": "after",
                   "argv": ["/bin/sh", "-c", script]}),
        );
    }

    let run = home.drive(&["update", "tests", &a3]);
    run.expect_ok();
    assert_eq!(
        std::fs::read(tests.workspace.join("cfg/.env")).unwrap(),
        b"SECRET=tests\n"
    );
    (home, tests, run.json())
}

/// jj 0.46.0 leaves such a folder as it is, in the copy too, so the swap
/// leaves it in place, and the note says so.
#[test]
fn a_folder_with_ignored_files_that_becomes_a_file_stays_in_place() {
    let (_home, _tests, answer) = folder_becomes_a_file(false);
    assert_eq!(answer["state"], "done", "{answer}");
    assert_eq!(answer["skipped"], json!(["cfg"]), "{answer}");
    let note = answer["note"]["text"].as_str().unwrap();
    assert!(
        note.contains("jj left these files as this folder had them"),
        "{note}"
    );
}

/// If the copy has a file there anyway, the swap still leaves the folder,
/// and the update needs a repair.
#[test]
fn a_folder_the_copy_turned_into_a_file_stays_and_means_recovery() {
    let (_home, _tests, answer) = folder_becomes_a_file(true);
    assert_eq!(answer["state"], "recovery", "{answer}");
    let proof =
        read_json(&PathBuf::from(answer["recovery_path"].as_str().unwrap()).join("proof.json"));
    assert!(
        proof["failures"]
            .as_array()
            .unwrap()
            .iter()
            .any(|failure| failure["path"] == "cfg"),
        "{proof}"
    );
}

#[test]
fn a_write_during_the_jj_call_keeps_both_versions_and_means_recovery() {
    let w = moving_world();
    let shared = w.tests.workspace.join("shared.txt");
    w.home.jj_fault(
        "write",
        json!({"match": ["rebase"], "action": "write", "when": "after",
               "path": shared, "text": "written during the move\n"}),
    );
    let run = w.update();
    run.expect_ok();
    assert_eq!(run.json()["state"], "recovery", "{}", run.stdout);
    // jj's merge is in the folder, and the late write is in the copy that
    // was swapped out. Neither is lost.
    assert_eq!(
        std::fs::read(&shared).unwrap(),
        b"A1x\nl2\nl3\nl4\nl5\nl6\nl7\nB8\n"
    );
    assert_eq!(
        std::fs::read(w.recovery().join("move/shared.txt")).unwrap(),
        b"written during the move\n"
    );
}

#[test]
fn a_conflict_holds_both_versions_and_the_update_is_done() {
    let (home, repo, auth, tests) = base_world();
    write(
        &auth.workspace,
        "shared.txt",
        b"l1\nl2\nl3\nl4\nl5\nl6\nl7\nA8\n",
    );
    home.jj(&auth.workspace, &["commit", "-m", "A2"]);
    let (target, _) = ids(&home, &repo, "description(substring:A2)");
    // An unsaved edit to the same line, on top of B1's.
    write(
        &tests.workspace,
        "shared.txt",
        b"l1\nl2\nl3\nl4\nl5\nl6\nl7\nT8\n",
    );
    let run = home.drive(&["update", "tests", &target]);
    run.expect_ok();
    let answer = run.json();
    assert_eq!(answer["state"], "done", "{answer}");
    assert_eq!(answer["conflicts"], json!(["shared.txt"]));
    let text = std::fs::read_to_string(tests.workspace.join("shared.txt")).unwrap();
    assert!(text.contains("A8") && text.contains("T8"), "{text}");
}

// Crash tests: `kk` dies at each stop point of an update. The next `kk ls`
// finishes or undoes it, every byte still exists, and `tests` is on the
// old base or the new one, never between.

/// Kills an update at `point`, catches up, and checks the result. An
/// undone update must then work when it is started again.
fn crash_at(w: &World, point: &str, after: &Folder) {
    w.home.stop_at(point);
    let run = w.update();
    assert_eq!(run.signal, Some(libc::SIGKILL), "{point}: {run:?}");
    std::fs::remove_file(w.home.layout().stop_at()).ok();
    // Once the save is done, the recovery copy is there, and it stays at
    // least until the proof is recorded.
    let plan: Value = serde_json::from_str(
        w.home
            .rows("SELECT plan FROM operations WHERE kind = 'update'")[0]["plan"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let copy = PathBuf::from(plan["recovery"].as_str().unwrap()).join("files");
    if point != "update.save:before" {
        assert!(copy.is_dir(), "{point}: the recovery copy is missing");
    }

    // Files move only at a safe moment, even after a crash. `tests` has no
    // harness, so that is once its folder has stayed the same for the
    // quiet period. The first look starts that period.
    w.home.kk_in(&w.repo, &["ls"]).expect_ok();
    w.home.advance_clock(Duration::from_secs(2));
    wait_for(
        &format!("{point}: the update to settle"),
        Duration::from_secs(10),
        || {
            w.home.kk_in(&w.repo, &["ls"]).expect_ok();
            w.home
                .rows("SELECT 1 FROM operations WHERE state IN ('running','undoing')")
                .is_empty()
                .then_some(())
        },
    );
    let ops = w
        .home
        .rows("SELECT state FROM operations WHERE kind = 'update'");
    let state = ops[0]["state"].as_str().unwrap().to_string();
    match state.as_str() {
        "done" => {
            assert!(w.on_target(), "{point}");
            assert_eq!(w.update_row()["state"], "done", "{point}");
            assert_folder(&folder(&w.tests.workspace), after);
            // Files moved, so exactly one note tells the agent, and the
            // copy is kept as trash.
            let update_id = w.update_row()["update_id"].clone();
            let notes = w.home.rows(&format!(
                "SELECT text FROM notes WHERE kind = 'update' AND cause = '{}'",
                update_id.as_str().unwrap()
            ));
            assert_eq!(notes.len(), 1, "{point}: {notes:?}");
            assert!(copy.is_dir(), "{point}: the recovery copy is gone");
        }
        "undone" => {
            assert!(
                !w.on_target() || w.update_row()["shape"] == "rewritten",
                "{point}"
            );
            assert_eq!(w.update_row()["state"], "waiting", "{point}");
            assert_folder(&folder(&w.tests.workspace), &w.before);
        }
        other => panic!("{point}: the update is {other}"),
    }

    let before = settled(w);
    w.home.kk_in(&w.repo, &["ls"]).expect_ok();
    assert_eq!(
        settled(w),
        before,
        "{point}: a second catch-up changed something"
    );

    if state == "undone" {
        let run = w.update();
        run.expect_ok();
        assert_eq!(run.json()["state"], "done", "{point}");
        assert_folder(&folder(&w.tests.workspace), after);
    }
}

/// What a second catch-up could change.
fn settled(w: &World) -> Value {
    json!({
        "operations": w.home.rows("SELECT operation_id, state FROM operations ORDER BY operation_id"),
        "steps": w.home.rows("SELECT * FROM operation_steps ORDER BY operation_id, position"),
        "updates": w.home.rows("SELECT * FROM base_updates ORDER BY update_id"),
        "threads": w.home.rows("SELECT thread_id, synced_base, diverged FROM threads ORDER BY thread_id"),
        "events": w.home.events().len(),
        "notes": w.home.rows("SELECT note_id, kind, cause FROM notes ORDER BY note_id"),
        "op_heads": w.home.op_heads(&w.repo),
        "files": format!("{:?}", folder(&w.tests.workspace)),
    })
}

fn crash_moving(point: &str) {
    let w = moving_world();
    let mut after = w.expected(&[("a2.txt", b"from A2\n")]);
    after.insert(
        "shared.txt".into(),
        file(b"A1x\nl2\nl3\nl4\nl5\nl6\nl7\nB8\n", false),
    );
    crash_at(&w, point, &after);
}

fn crash_stale(point: &str) {
    let w = stale_world();
    let after = w.expected(&[("a1b.txt", b"added to A1\n")]);
    crash_at(&w, point, &after);
}

/// The in-place fallback, when the disk cannot clone a folder: jj runs
/// in the thread's own folder, so a crash leaves it half moved.
fn crash_moving_in_place(point: &str) {
    let w = moving_world();
    std::fs::write(w.home.layout().no_clone(), "").unwrap();
    let mut after = w.expected(&[("a2.txt", b"from A2\n")]);
    after.insert(
        "shared.txt".into(),
        file(b"A1x\nl2\nl3\nl4\nl5\nl6\nl7\nB8\n", false),
    );
    crash_at(&w, point, &after);
}

fn crash_stale_in_place(point: &str) {
    let w = stale_world();
    std::fs::write(w.home.layout().no_clone(), "").unwrap();
    let after = w.expected(&[("a1b.txt", b"added to A1\n")]);
    crash_at(&w, point, &after);
}

/// A crash while catch-up undoes a cut-short save: the next catch-up
/// finishes the undo.
fn crash_while_undoing(point: &str) {
    let w = moving_world();
    w.home.stop_at("update.save:after");
    let run = w.update();
    assert_eq!(run.signal, Some(libc::SIGKILL));
    w.home.stop_at(point);
    let run = w.home.kk_in(&w.repo, &["ls"]);
    assert_eq!(run.signal, Some(libc::SIGKILL), "{point}: {run:?}");
    std::fs::remove_file(w.home.layout().stop_at()).ok();
    w.home.kk_in(&w.repo, &["ls"]).expect_ok();
    let ops = w
        .home
        .rows("SELECT state FROM operations WHERE kind = 'update'");
    assert_eq!(ops[0]["state"], "undone", "{point}");
    assert_eq!(w.update_row()["state"], "waiting", "{point}");
    assert_folder(&folder(&w.tests.workspace), &w.before);
}

macro_rules! crash_tests {
    ($($name:ident: $run:ident($point:expr),)*) => {
        $(#[test] fn $name() { $run($point) })*
        /// Every stop point named above, to compare with kiki's own list.
        const NAMED: &[&str] = &[$($point),*];
    };
}

crash_tests! {
    move_save_before: crash_moving("update.save:before"),
    move_save_after: crash_moving("update.save:after"),
    move_prepare_before: crash_moving("update.prepare:before"),
    move_prepare_after: crash_moving("update.prepare:after"),
    move_restore_before: crash_moving("update.restore:before"),
    move_restore_after: crash_moving("update.restore:after"),
    move_rebase_before: crash_moving("update.rebase:before"),
    move_rebase_after: crash_moving("update.rebase:after"),
    move_swap_before: crash_moving("update.swap:before"),
    move_swap_half: crash_moving("update.swap:half"),
    move_swap_after: crash_moving("update.swap:after"),
    move_prove_before: crash_moving("update.prove:before"),
    move_prove_after: crash_moving("update.prove:after"),
    move_drop_copy_before: crash_moving("update.drop_copy:before"),
    move_drop_copy_after: crash_moving("update.drop_copy:after"),
    move_finish_before: crash_moving("update.finish:before"),
    stale_save_before: crash_stale("update.save:before"),
    stale_save_after: crash_stale("update.save:after"),
    stale_prepare_before: crash_stale("update.prepare:before"),
    stale_prepare_after: crash_stale("update.prepare:after"),
    stale_restore_before: crash_stale("update.restore:before"),
    stale_restore_after: crash_stale("update.restore:after"),
    stale_rebase_before: crash_stale("update.rebase:before"),
    stale_rebase_after: crash_stale("update.rebase:after"),
    stale_swap_before: crash_stale("update.swap:before"),
    stale_swap_half: crash_stale("update.swap:half"),
    stale_swap_after: crash_stale("update.swap:after"),
    stale_prove_before: crash_stale("update.prove:before"),
    stale_prove_after: crash_stale("update.prove:after"),
    stale_drop_copy_before: crash_stale("update.drop_copy:before"),
    stale_drop_copy_after: crash_stale("update.drop_copy:after"),
    stale_finish_before: crash_stale("update.finish:before"),
    in_place_move_prepare_after: crash_moving_in_place("update.prepare:after"),
    in_place_move_rebase_after: crash_moving_in_place("update.rebase:after"),
    in_place_stale_prepare_after: crash_stale_in_place("update.prepare:after"),
    in_place_stale_restore_after: crash_stale_in_place("update.restore:after"),
    in_place_stale_prove_before: crash_stale_in_place("update.prove:before"),
    undo_save_before: crash_while_undoing("update.save.undo:before"),
    undo_save_after: crash_while_undoing("update.save.undo:after"),
    undone_before: crash_while_undoing("update.undone:before"),
}

#[test]
fn in_place_an_edit_made_after_a_crash_is_kept_and_means_recovery() {
    let w = stale_world();
    std::fs::write(w.home.layout().no_clone(), "").unwrap();
    // The update dies right after `jj workspace update-stale` ran in the
    // folder. jj put the edits in a second copy of `@`, and kept either the
    // clean copy or the edited one. Which one changes from run to run
    // (jj 0.46.0, see the note in `src/update/save.rs`). With the clean
    // one, the disk has the clean files, and the edits wait to be restored.
    w.home.stop_at("update.prepare:after");
    let run = w.update();
    assert_eq!(run.signal, Some(libc::SIGKILL), "{run:?}");
    std::fs::remove_file(w.home.layout().stop_at()).ok();
    let app = w.tests.workspace.join("src/app.txt");

    // The agent goes on and writes the file whose edit vanished.
    std::fs::write(&app, "written again after the crash\n").unwrap();
    w.home.kk_in(&w.repo, &["ls"]).expect_ok();
    w.home.advance_clock(Duration::from_secs(2));
    wait_for("the update to settle", Duration::from_secs(10), || {
        w.home.kk_in(&w.repo, &["ls"]).expect_ok();
        w.home
            .rows("SELECT 1 FROM operations WHERE state IN ('running','undoing')")
            .is_empty()
            .then_some(())
    });

    // Kiki did not write the older edit over the newer one. It cannot tell
    // which one is wanted, so it stops and keeps both.
    assert_eq!(
        std::fs::read_to_string(&app).unwrap(),
        "written again after the crash\n"
    );
    let row = w.update_row();
    assert_eq!(row["state"], "recovery", "{row}");
    let failures = &read_json(&w.recovery().join("proof.json"))["failures"];
    assert!(
        failures
            .as_array()
            .unwrap()
            .iter()
            .any(|failure| failure["path"] == "src/app.txt"),
        "{failures}"
    );
    // The older edit is kept in the save, and in jj's copy that held it.
    let saved = std::fs::read_to_string(w.recovery().join("files/src/app.txt")).unwrap();
    assert!(saved.contains("edited by tests"), "{saved}");
    if let Some(copy) = read_json(&w.recovery().join("prepared.json"))["restore_from"].as_str() {
        let older = w.read(&["file", "show", "-r", copy, "src/app.txt"]);
        assert!(older.contains("edited by tests"), "{older}");
    }
}

#[test]
fn the_crash_tests_name_every_stop_point_of_an_update() {
    let mut points = forward_stop_points(&UPDATE);
    points.push(SWAP_HALF.to_string());
    // Only the save comes before the point of no return, so only its undo
    // can be cut short.
    points.extend(
        undo_stop_points(&UPDATE)
            .into_iter()
            .filter(|point| point.starts_with("update.save.") || point == "update.undone:before"),
    );
    for point in &points {
        let moving = NAMED.contains(&point.as_str());
        assert!(moving, "no crash test stops at {point}");
    }
}

// The kit for this file.

fn write(dir: &Path, path: &str, bytes: &[u8]) {
    let path = dir.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// A commit and change id, read from the main folder.
fn ids(home: &Home, repo: &Path, revset: &str) -> (String, String) {
    let out = home.jj(
        repo,
        &[
            "--ignore-working-copy",
            "log",
            "--no-graph",
            "-r",
            revset,
            "-T",
            r#"commit_id ++ " " ++ change_id"#,
        ],
    );
    let (commit, change) = out.trim().split_once(' ').unwrap();
    (commit.to_string(), change.to_string())
}

fn ws_name(thread: &Thread) -> String {
    thread
        .workspace
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

fn file(bytes: &[u8], executable: bool) -> Entry {
    Entry::File {
        executable,
        blob: kiki::update::entry::blob_id(bytes),
    }
}

/// Every file and link in `dir`, without `.jj` and `.git`.
fn folder(dir: &Path) -> Folder {
    let mut found = Folder::new();
    walk(dir, dir, &mut found);
    found
}

fn walk(dir: &Path, top: &Path, found: &mut Folder) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        if dir == top && (name == ".jj" || name == ".git") {
            continue;
        }
        let relative = path
            .strip_prefix(top)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        match Entry::read(&path).unwrap() {
            Entry::Folder => walk(&path, top, found),
            entry => {
                found.insert(relative, entry);
            }
        }
    }
}

fn assert_folder(found: &Folder, want: &Folder) {
    let differ: Vec<String> = found
        .keys()
        .chain(want.keys())
        .filter(|path| found.get(*path) != want.get(*path))
        .map(|path| format!("{path}: {:?} != {:?}", found.get(path), want.get(path)))
        .collect();
    assert!(differ.is_empty(), "files differ:\n{}", differ.join("\n"));
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}
