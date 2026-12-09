//! `kk inbox` for a thread in `recovery`, and for a `diverged` one. The
//! rows are in the "No edit is lost" table of
//! `docs/reference/book/14-testing.md`, and the crash tests follow its
//! "Crash tests" section.
//!
//! A thread gets into recovery the way the book describes: an update
//! moves it, and the jj shim changes a byte of a saved file just after jj
//! runs, so the proof fails. Everything else is real: `kk`, SQLite, files,
//! and jj.

use crate::support;

use std::path::PathBuf;

use kiki::operations::{forward_stop_points, undo_stop_points};
use kiki::thread::repair::REPAIR;
use serde_json::{Value, json};
use support::{Home, Thread, wait_for};

/// What `tests` holds in `src/app.txt` before the update: the template's
/// line, and its own unsaved edit.
const EDITED: &[u8] = b"T0\nedited by tests\n";

/// A repo `app` with `auth` on trunk and its child `tests`. `tests` has
/// an unsaved edit of `src/app.txt`, and an update moved it onto the
/// target, but a byte of that file changed after the move. So `tests` is
/// in recovery.
struct World {
    home: Home,
    repo: PathBuf,
    auth: Thread,
    tests: Thread,
}

/// The "Move" shape: `auth` finishes A2 on top of A1.
fn moved() -> World {
    let w = start();
    let a2 = w.home.finish(&w.auth, "a2.txt", "A2");
    w.fail_update("rebase", &a2);
    w
}

/// The "Rewritten" shape: `auth` changes A1 itself, so `tests` goes stale
/// with its edits only on disk. jj then holds two copies of its working
/// revision: the clean one and the one with the edits.
fn stale() -> World {
    let w = start();
    std::fs::write(w.auth.workspace.join("a1b.txt"), "added to A1\n").unwrap();
    w.home.jj(&w.auth.workspace, &["squash"]);
    let a1 = w.home.commit(&w.repo, "description(substring:A1)");
    w.fail_update("update-stale", &a1);
    w
}

fn start() -> World {
    let (home, (repo, auth, tests)) = Home::prepared("recovery", |home| {
        let repo = std::fs::canonicalize(home.repo("app")).unwrap();
        let repo_id = home.register(&repo);
        let auth = home.add_thread(&repo, &repo_id, "auth");
        let a1 = home.finish(&auth, "a1.txt", "A1");
        let tests = home.add_child(&repo, &repo_id, "tests", &auth, &a1);
        home.finish(&tests, "b1.txt", "B1");
        (repo, auth, tests)
    });
    home.write_config("[update]\nquiet_period = \"0s\"\n");
    // `auth`'s agent made `tests`, so it may repair it.
    home.write_db(|tx| {
        tx.execute(
            "UPDATE threads SET created_by = ?1 WHERE thread_id = ?2",
            [&auth.id, &tests.id],
        )
        .unwrap();
    });
    std::fs::write(tests.workspace.join("src/app.txt"), EDITED).unwrap();
    std::fs::create_dir_all(tests.workspace.join("docs")).unwrap();
    std::fs::rename(
        tests.workspace.join("README.md"),
        tests.workspace.join("docs/README.md"),
    )
    .unwrap();
    World {
        home,
        repo,
        auth,
        tests,
    }
}

impl World {
    /// Moves `tests` onto `to`, while the jj shim flips the first byte of
    /// `src/app.txt` just after the jj command named `word` ends.
    fn fail_update(&self, word: &str, to: &str) {
        self.home.jj_fault(
            "flip",
            json!({"match": [word], "action": "flip_byte",
                   "path": self.app(), "offset": 0}),
        );
        let run = self.home.drive(&["update", "tests", to]);
        run.expect_ok();
        assert_eq!(run.json()["state"], "recovery", "{}", run.stdout);
        assert_eq!(self.read_app(), flipped());
    }

    fn kk(&self, args: &[&str]) -> support::Run {
        self.home.kk_in(&self.repo, args)
    }

    /// `kk inbox` as `auth`'s agent.
    fn kk_as_auth(&self, args: &[&str]) -> support::Run {
        self.home
            .kk_env(&self.repo, args, &[("KIKI_THREAD", &self.auth.id)])
    }

    fn app(&self) -> PathBuf {
        self.tests.workspace.join("src/app.txt")
    }

    fn read_app(&self) -> Vec<u8> {
        std::fs::read(self.app()).unwrap()
    }

    /// The one problem `kk inbox` lists.
    fn problem(&self) -> Value {
        let listed = self.kk(&["inbox", "--json"]);
        listed.expect_ok();
        let problems = listed.json()["problems"].clone();
        assert_eq!(problems.as_array().unwrap().len(), 1, "{problems}");
        problems[0].clone()
    }

    fn choice_names(&self) -> Vec<String> {
        self.problem()["choices"]
            .as_array()
            .unwrap()
            .iter()
            .map(|choice| choice["name"].as_str().unwrap().to_string())
            .collect()
    }

    fn update_state(&self) -> String {
        self.home.base_updates(&self.tests.id).last().unwrap()["state"]
            .as_str()
            .unwrap()
            .to_string()
    }

    /// The bytes of `src/app.txt` in a revision of `tests`.
    fn app_in(&self, revset: &str) -> Vec<u8> {
        let mut command = self.home.command(self.home.layout().program("jj"));
        command.current_dir(&self.repo).args([
            "--ignore-working-copy",
            "file",
            "show",
            "-r",
            revset,
            "src/app.txt",
        ]);
        let run = support::Run::of(command);
        assert_eq!(run.code, Some(0), "{run:?}");
        run.stdout.into_bytes()
    }

    fn commit_of(&self, revset: &str) -> String {
        self.home.commit(&self.repo, revset)
    }

    /// Whether jj hides `commit`.
    fn hidden(&self, commit: &str) -> bool {
        self.home.jj(
            &self.repo,
            &[
                "--ignore-working-copy",
                "log",
                "--no-graph",
                "-r",
                commit,
                "-T",
                "hidden",
            ],
        ) == "true"
    }

    /// The recovery trash entries, oldest first.
    fn kept(&self) -> Vec<Value> {
        self.home.rows(
            "SELECT trash_path, delete_after, moved_at FROM trash
             WHERE kind = 'recovery' ORDER BY created_at, trash_path",
        )
    }

    /// The update's recovery folder.
    fn update_folder(&self) -> PathBuf {
        PathBuf::from(
            self.home
                .rows("SELECT recovery_path FROM base_updates WHERE state IN ('recovery','done')")
                [0]["recovery_path"]
                .as_str()
                .unwrap(),
        )
    }
}

fn flipped() -> Vec<u8> {
    let mut bytes = EDITED.to_vec();
    bytes[0] ^= 0x01;
    bytes
}

fn conditions(w: &World) -> Value {
    let status = w.kk(&["status", "tests", "--json"]);
    status.expect_ok();
    status.json()["conditions"].clone()
}

#[test]
fn an_agent_may_restore_the_saved_files_in_a_new_revision_but_not_keep_a_copy() {
    let w = moved();
    let problem = w.problem();
    assert_eq!(problem["kind"], "recovery");
    assert_eq!(
        problem["what"],
        "recovery: an update could not prove that src/app.txt was kept"
    );
    let here = w.commit_of("\"app-kiki-tests\"@");
    let keep = format!("keep-{}", &here[..8]);
    assert_eq!(w.choice_names(), ["restore".to_string(), keep.clone()]);
    assert_eq!(problem["choices"][0]["owner_only"], false);
    assert_eq!(problem["choices"][1]["owner_only"], true);

    // An agent that did not make `tests` may not repair it; the one that
    // did may take only the choice that discards nothing.
    let other = w.home.add_thread(&w.repo, &w.home_repo_id(), "other");
    w.home
        .kk_env(
            &w.repo,
            &["inbox", "tests", "--choose", "restore"],
            &[("KIKI_THREAD", &other.id)],
        )
        .expect_code(3);
    let refused = w.kk_as_auth(&["inbox", "tests", "--choose", &keep, "--json"]);
    refused.expect_code(3);
    assert_eq!(refused.json()["error"]["reason"], "owner_only");
    assert_eq!(w.update_state(), "recovery");

    let run = w.kk_as_auth(&["inbox", "tests", "--choose", "restore", "--json"]);
    run.expect_ok();
    assert_eq!(run.json()["choice"], "restore");

    // A new revision holds the saved bytes, on disk too. The revision
    // below holds the file as it was, so nothing was overwritten.
    assert_eq!(w.read_app(), EDITED);
    assert_eq!(w.app_in("\"app-kiki-tests\"@"), EDITED);
    assert_eq!(w.app_in("\"app-kiki-tests\"@-"), flipped());
    assert_eq!(w.update_state(), "done");
    assert!(
        !conditions(&w)
            .as_array()
            .unwrap()
            .contains(&json!("recovery"))
    );
    assert_eq!(w.kk(&["inbox", "--json"]).json()["problems"], json!([]));

    // Both recovery folders are kept as trash: the update's and the
    // repair's own save.
    let kept = w.kept();
    assert_eq!(kept.len(), 2, "{kept:?}");
    assert!(
        PathBuf::from(kept[1]["trash_path"].as_str().unwrap())
            .join("files/src/app.txt")
            .is_file()
    );
    let settled = w.home.events_of("recovery_settled");
    assert_eq!(settled.len(), 1);
    assert_eq!(settled[0]["actor"], w.auth.id);
    let notes = w
        .home
        .rows("SELECT text FROM notes WHERE kind = 'update' AND cause LIKE 'repair:%'");
    assert!(
        notes[0]["text"].as_str().unwrap().contains("src/app.txt"),
        "{notes:?}"
    );
}

/// Listing only shows things, so it reads jj at the operation that
/// catch-up saved. A plain jj read would join a second operation head as
/// it loads the repo, and that join is a write
/// (`docs/reference/book/02-invariants.md#looking-changes-nothing`).
#[test]
fn listing_repairs_reads_jj_at_one_operation_and_joins_no_heads() {
    let w = moved();
    w.kk(&["ls"]).expect_ok();
    let ops = w.home.jj(
        &w.repo,
        &["op", "log", "--no-graph", "-n2", "-T", r#"id ++ "\n""#],
    );
    let older = ops.lines().nth(1).unwrap();
    // Right after catch-up, another jj writes from an older operation, so
    // jj has two heads while kiki lists.
    w.home.jj_fault(
        "second-head",
        json!({
            "match": ["log"],
            "action": "run",
            "argv": [
                w.home.layout().bin().join("jj"),
                "-R", w.repo,
                format!("--at-op={}", older.trim()),
                "--ignore-working-copy",
                "describe", "-m", "a second head",
            ],
        }),
    );
    let listed = w.kk(&["inbox", "--json"]);
    listed.expect_ok();
    assert_eq!(listed.json()["problems"].as_array().unwrap().len(), 1);
    assert_eq!(w.home.op_heads(&w.repo).len(), 2);
}

#[test]
fn the_owner_keeps_the_folder_as_it_is_and_the_saved_copy_stays_for_seven_days() {
    let w = moved();
    let here = w.commit_of("\"app-kiki-tests\"@");
    let keep = format!("keep-{}", &here[..8]);
    w.kk(&["inbox", "tests", "--choose", &keep]).expect_ok();
    assert_eq!(w.read_app(), flipped());
    assert_eq!(w.update_state(), "done");
    let kept = w.kept();
    let update_folder = w.update_folder();
    let entry = kept
        .iter()
        .find(|entry| entry["trash_path"] == json!(update_folder.to_string_lossy()))
        .expect("the update's folder is kept");
    let days = (entry["delete_after"].as_i64().unwrap() - entry["moved_at"].as_i64().unwrap())
        / 86_400_000;
    assert_eq!(days, 7);
    assert_eq!(
        std::fs::read(update_folder.join("files/src/app.txt")).unwrap(),
        EDITED
    );
}

/// Which copy jj makes the working revision changes from run to run
/// (`src/update/save.rs`), so the test reads what the other copy holds
/// and checks that the folder ends up the same.
#[test]
fn the_owner_picks_the_other_copy_and_the_folder_as_it_was_is_kept() {
    let w = stale();
    let here = w.commit_of("\"app-kiki-tests\"@");
    let names = w.choice_names();
    assert_eq!(names.len(), 3, "{names:?}");
    assert_eq!(names[0], "restore");
    assert_eq!(names[1], format!("keep-{}", &here[..8]));
    let copy = w.commit_of(&format!("change_id({}) ~ {here}", w.change_of(&here)));
    assert_eq!(names[2], format!("keep-{}", &copy[..8]));
    let text = w.kk(&["inbox", "tests"]);
    assert!(
        text.stderr.contains(&format!(
            "use copy {}; set {} aside",
            &copy[..8],
            &here[..8]
        )),
        "{}",
        text.stderr
    );
    let wanted = w.app_in(&copy);
    let files = w.home.jj(
        &w.repo,
        &["--ignore-working-copy", "file", "list", "-r", &copy],
    );

    w.kk(&["inbox", "tests", "--choose", &names[2]]).expect_ok();
    // The copy's bytes are on disk and in `@`, a rename is whole, and the
    // copy is hidden, with a record of it beside the repair's save.
    assert_eq!(w.read_app(), wanted);
    assert_eq!(w.app_in("\"app-kiki-tests\"@"), wanted);
    for path in ["README.md", "docs/README.md"] {
        assert_eq!(
            w.tests.workspace.join(path).is_file(),
            files.lines().any(|line| line == path),
            "{path}: {files}"
        );
    }
    assert!(w.hidden(&copy));
    assert_eq!(w.update_state(), "done");
    let save = PathBuf::from(w.kept().last().unwrap()["trash_path"].as_str().unwrap());
    assert!(
        save.join("set-aside")
            .join(format!("{copy}.json"))
            .is_file()
    );
    // The folder as it was before the choice is in the save, with the
    // byte that changed.
    assert_eq!(
        std::fs::read(save.join("files/src/app.txt")).unwrap(),
        flipped()
    );
    // With the copy gone, the chain is straight again.
    w.kk(&["ls"]).expect_ok();
    assert!(
        !conditions(&w)
            .as_array()
            .unwrap()
            .contains(&json!("diverged"))
    );
}

#[test]
fn a_restore_in_a_stale_folder_also_sets_the_second_copy_aside() {
    let w = stale();
    let names = w.choice_names();
    let copy = names[2].trim_start_matches("keep-").to_string();
    w.kk_as_auth(&["inbox", "tests", "--choose", "restore"])
        .expect_ok();
    assert_eq!(w.read_app(), EDITED);
    assert_eq!(w.app_in("\"app-kiki-tests\"@-"), flipped());
    assert!(w.hidden(&w.commit_of(&copy)));
    w.kk(&["ls"]).expect_ok();
    let conditions = conditions(&w);
    assert!(!conditions.as_array().unwrap().contains(&json!("diverged")));
    assert!(!conditions.as_array().unwrap().contains(&json!("recovery")));
}

#[test]
fn a_file_that_changes_after_the_list_is_shown_stops_the_choice() {
    let w = moved();
    let mut terminal = w.home.kk_at_terminal(&w.repo, &["inbox", "tests"]);
    terminal.wait_for("Choice:");
    std::fs::write(w.tests.workspace.join("late.txt"), "written meanwhile\n").unwrap();
    terminal.type_line("restore");
    let run = terminal.finish();
    run.expect_code(4);
    // The refusal lists the choices as they are now.
    assert!(run.stderr.contains("no longer true"), "{}", run.stderr);
    assert!(run.stderr.contains("Now:"), "{}", run.stderr);
    assert!(run.stderr.contains("restore"), "{}", run.stderr);
    assert!(
        w.home
            .rows("SELECT 1 FROM operations WHERE kind = 'repair'")
            .is_empty()
    );
    assert_eq!(w.update_state(), "recovery");
    assert_eq!(w.read_app(), flipped());
}

#[test]
fn a_file_that_changes_while_the_repair_saves_undoes_it_and_keeps_the_save() {
    let w = moved();
    // The repair's own snapshot is its first `jj status`. A program writes
    // a file just after it.
    w.home.jj_fault(
        "late",
        json!({"match": ["status"], "action": "write", "when": "after",
               "path": w.tests.workspace.join("late.txt"), "text": "late\n"}),
    );
    let run = w.kk(&["inbox", "tests", "--choose", "restore", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "changed");
    let ops = w
        .home
        .rows("SELECT state FROM operations WHERE kind = 'repair'");
    assert_eq!(ops[0]["state"], "undone");
    assert_eq!(w.update_state(), "recovery");
    assert_eq!(w.read_app(), flipped());
    // The save is kept as trash; the update's folder has no entry yet, so
    // it cannot expire while recovery lasts.
    let kept = w.kept();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_ne!(
        kept[0]["trash_path"],
        json!(w.update_folder().to_string_lossy())
    );
    // Asked again, it works.
    w.kk(&["inbox", "tests", "--choose", "restore"]).expect_ok();
    assert_eq!(w.read_app(), EDITED);
}

#[test]
fn a_repair_waits_for_the_agent_to_end_its_turn_and_saves_before_it_applies() {
    let w = moved();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    w.home
        .agent_hook(&agent, "UserPromptSubmit", json!({"prompt": "go on"}))
        .expect_ok();
    let repair = w
        .home
        .spawn_kk(&w.repo, &["inbox", "tests", "--choose", "restore"]);
    w.home.waiting_until(repair.id(), "repair");
    assert!(
        w.home
            .rows("SELECT 1 FROM operations WHERE kind = 'repair'")
            .is_empty()
    );
    assert_eq!(w.read_app(), flipped());

    w.home
        .agent_hook(
            &agent,
            "Stop",
            json!({"stop_hook_active": false, "last_assistant_message": "done",
                   "background_tasks": []}),
        )
        .expect_ok();
    repair.finish().expect_ok();
    assert_eq!(w.read_app(), EDITED);
    let steps = w.home.rows(
        "SELECT s.kind, s.state FROM operation_steps s JOIN operations o USING (operation_id)
         WHERE o.kind = 'repair' ORDER BY position",
    );
    let order: Vec<&str> = steps.iter().map(|s| s["kind"].as_str().unwrap()).collect();
    assert_eq!(order, ["save", "check_still_true", "apply", "prove"]);
    assert!(steps.iter().all(|step| step["state"] == "done"));
}

#[test]
fn a_child_on_work_its_parent_never_finished_can_be_detached_by_the_owner() {
    let home = Home::new();
    let repo = std::fs::canonicalize(home.repo("app")).unwrap();
    let repo_id = home.register(&repo);
    let auth = home.add_thread(&repo, &repo_id, "auth");
    home.finish(&auth, "a1.txt", "A1");
    std::fs::write(auth.workspace.join("draft.txt"), "not finished\n").unwrap();
    home.jj(&auth.workspace, &["status"]);
    let draft = home.commit(&repo, "\"app-kiki-auth\"@");
    let ui = home.add_child(&repo, &repo_id, "ui", &auth, &draft);
    home.finish(&ui, "u1.txt", "U1");

    let listed = home.kk_in(&repo, &["inbox", "--json"]);
    listed.expect_ok();
    let problem = listed.json()["problems"][0].clone();
    assert_eq!(problem["kind"], "diverged", "{problem}");
    assert_eq!(problem["choices"][0]["name"], "detach");
    assert_eq!(problem["choices"][0]["owner_only"], true);
    assert!(!problem["advice"].as_array().unwrap().is_empty());

    home.kk_env(
        &repo,
        &["inbox", "ui", "--choose", "detach"],
        &[("KIKI_THREAD", &auth.id)],
    )
    .expect_code(3);
    home.kk_in(&repo, &["inbox", "ui", "--choose", "detach"])
        .expect_ok();
    let row = &home.rows(&format!(
        "SELECT parent_id, detached_from FROM threads WHERE thread_id = '{}'",
        ui.id
    ))[0];
    assert_eq!(row["parent_id"], Value::Null);
    assert_eq!(row["detached_from"], json!(auth.id));
    assert_eq!(
        home.kk_in(&repo, &["inbox", "--json"]).json()["problems"],
        json!([])
    );
    // Asked again, the problem is gone: refused with 4.
    home.kk_in(&repo, &["inbox", "ui", "--choose", "detach"])
        .expect_code(4);
}

// Crash tests: `kk inbox tests --choose restore` dies at each stop point.
// Before the change begins, catch-up undoes it: the thread stays in
// recovery and the next repair works. From then on, catch-up finishes
// it. Either way, the choice is made once or not at all, and every
// version of `src/app.txt` still exists.

fn crash_forward(point: &str) {
    let w = moved();
    w.home.stop_at(point);
    let run = w.kk(&["inbox", "tests", "--choose", "restore"]);
    assert_eq!(run.signal, Some(libc::SIGKILL), "{point}: {run:?}");
    std::fs::remove_file(w.home.layout().stop_at()).ok();
    settle(&w, point);
}

/// Kills the repair as it looks again, then kills catch-up at `point`
/// while it undoes the repair. The next catch-up finishes the undo.
fn crash_undoing(point: &str) {
    let w = moved();
    w.home.stop_at("repair.check_still_true:before");
    let run = w.kk(&["inbox", "tests", "--choose", "restore"]);
    assert_eq!(run.signal, Some(libc::SIGKILL), "{point}: {run:?}");
    w.home.stop_at(point);
    let run = w.kk(&["ls"]);
    assert_eq!(run.signal, Some(libc::SIGKILL), "{point}: {run:?}");
    std::fs::remove_file(w.home.layout().stop_at()).ok();
    settle(&w, point);
}

fn settle(w: &World, point: &str) {
    wait_for(
        &format!("{point}: the repair to settle"),
        std::time::Duration::from_secs(10),
        || {
            w.kk(&["ls"]).expect_ok();
            w.home
                .rows("SELECT 1 FROM operations WHERE state IN ('running','undoing')")
                .is_empty()
                .then_some(())
        },
    );
    let state = w
        .home
        .rows("SELECT state FROM operations WHERE kind = 'repair'")[0]["state"]
        .as_str()
        .unwrap()
        .to_string();
    // The update's saved copy exists whatever happened.
    assert_eq!(
        std::fs::read(w.update_folder().join("files/src/app.txt")).unwrap(),
        EDITED,
        "{point}"
    );
    match state.as_str() {
        "undone" => {
            assert_eq!(w.update_state(), "recovery", "{point}");
            assert_eq!(w.read_app(), flipped(), "{point}");
            let before = snapshot(w);
            w.kk(&["ls"]).expect_ok();
            assert_eq!(
                snapshot(w),
                before,
                "{point}: a second catch-up changed something"
            );
            w.kk(&["inbox", "tests", "--choose", "restore"]).expect_ok();
        }
        "done" => {
            let before = snapshot(w);
            w.kk(&["ls"]).expect_ok();
            assert_eq!(
                snapshot(w),
                before,
                "{point}: a second catch-up changed something"
            );
        }
        other => panic!("{point}: the repair is {other}"),
    }
    assert_eq!(w.update_state(), "done", "{point}");
    assert_eq!(w.read_app(), EDITED, "{point}");
    assert_eq!(w.app_in("\"app-kiki-tests\"@"), EDITED, "{point}");
    assert_eq!(w.app_in("\"app-kiki-tests\"@-"), flipped(), "{point}");
    let notes = w
        .home
        .rows("SELECT 1 FROM notes WHERE kind = 'update' AND cause LIKE 'repair:%'");
    assert_eq!(notes.len(), 1, "{point}");
}

/// What a second catch-up could change.
fn snapshot(w: &World) -> Value {
    json!({
        "operations": w.home.rows("SELECT operation_id, state FROM operations ORDER BY operation_id"),
        "steps": w.home.rows("SELECT * FROM operation_steps ORDER BY operation_id, position"),
        "updates": w.home.rows("SELECT * FROM base_updates ORDER BY update_id"),
        "trash": w.kept(),
        "events": w.home.events().len(),
        "op_heads": w.home.op_heads(&w.repo),
        "app": w.read_app(),
    })
}

macro_rules! crash_tests {
    ($($name:ident: $run:ident($point:expr),)*) => {
        $(#[test] fn $name() { $run($point) })*
        const NAMED: &[&str] = &[$($point),*];
    };
}

crash_tests! {
    save_before: crash_forward("repair.save:before"),
    save_after: crash_forward("repair.save:after"),
    look_again_before: crash_forward("repair.check_still_true:before"),
    look_again_after: crash_forward("repair.check_still_true:after"),
    apply_before: crash_forward("repair.apply:before"),
    apply_after: crash_forward("repair.apply:after"),
    prove_before: crash_forward("repair.prove:before"),
    prove_after: crash_forward("repair.prove:after"),
    finish_before: crash_forward("repair.finish:before"),
    undo_look_again_before: crash_undoing("repair.check_still_true.undo:before"),
    undo_look_again_after: crash_undoing("repair.check_still_true.undo:after"),
    undo_save_before: crash_undoing("repair.save.undo:before"),
    undo_save_after: crash_undoing("repair.save.undo:after"),
    undone_before: crash_undoing("repair.undone:before"),
}

/// Every stop point of a repair before its change begins, and its undo,
/// has a crash test. The steps from `apply` on are never undone.
#[test]
fn the_crash_tests_name_every_reachable_stop_point_of_a_repair() {
    let mut points = forward_stop_points(&REPAIR);
    points.extend(undo_stop_points(&REPAIR).into_iter().filter(|point| {
        point.starts_with("repair.save.")
            || point.starts_with("repair.check_still_true.")
            || point == "repair.undone:before"
    }));
    for point in &points {
        assert!(
            NAMED.contains(&point.as_str()),
            "no crash test stops at {point}"
        );
    }
}

impl World {
    fn change_of(&self, commit: &str) -> String {
        self.home.jj(
            &self.repo,
            &[
                "--ignore-working-copy",
                "log",
                "--no-graph",
                "-r",
                commit,
                "-T",
                "change_id",
            ],
        )
    }

    fn home_repo_id(&self) -> String {
        self.home.rows("SELECT repo_id FROM repos")[0]["repo_id"]
            .as_str()
            .unwrap()
            .to_string()
    }
}
