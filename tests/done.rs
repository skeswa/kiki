//! `kk done`: finishing the working revision. See
//! `docs/reference/book/03-threads.md#finishing-work`,
//! `docs/reference/book/09-commands.md#kk-done`, and the "Finishing and
//! bases" table in `docs/reference/book/14-testing.md`.
//!
//! Each test edits a thread's folder as an agent would, then runs the real
//! `kk done` there, with real jj and SQLite. Threads come from
//! [`Home::add_thread`] and [`Home::add_child`], which start no agent.

mod support;

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use support::{Home, Thread};

/// A registered repo `app` with thread `auth` on trunk, which has its
/// bookmark.
fn setup() -> (Home, PathBuf, String, Thread) {
    let home = Home::new();
    let repo = std::fs::canonicalize(home.repo("app")).unwrap();
    let repo_id = home.register(&repo);
    let auth = home.add_thread(&repo, &repo_id, "auth");
    home.add_bookmark(&repo, &auth);
    (home, repo, repo_id, auth)
}

fn commit(home: &Home, dir: &Path, rev: &str) -> String {
    home.jj(dir, &["log", "--no-graph", "-r", rev, "-T", "commit_id"])
        .trim()
        .to_string()
}

fn description(home: &Home, dir: &Path, rev: &str) -> String {
    home.jj(dir, &["log", "--no-graph", "-r", rev, "-T", "description"])
        .trim()
        .to_string()
}

fn bookmark(home: &Home, repo: &Path, name: &str) -> Option<String> {
    let out = home.jj(
        repo,
        &[
            "bookmark",
            "list",
            &format!("exact:{name}"),
            "-T",
            r#"if(normal_target, normal_target.commit_id(), "") ++ "\n""#,
        ],
    );
    out.lines()
        .next()
        .filter(|line| !line.is_empty())
        .map(str::to_string)
}

fn write(thread: &Thread, file: &str, text: &str) {
    std::fs::write(thread.workspace.join(file), text).unwrap();
}

fn updates(home: &Home, thread: &Thread) -> Vec<Value> {
    home.rows(&format!(
        "SELECT shape, from_commit, to_commit, state FROM base_updates
         WHERE thread_id = '{}' ORDER BY created_at",
        thread.id
    ))
}

#[test]
fn done_finishes_the_working_revision_moves_the_bookmark_and_names_the_child() {
    let (home, repo, repo_id, auth) = setup();
    let trunk = commit(&home, &repo, "main");
    let tests = home.add_child(&repo, &repo_id, "tests", &auth, &trunk);
    write(&auth, "login.txt", "login\n");

    let run = home.kk_in(&auth.workspace, &["done", "-m", "Add login"]);
    run.expect_ok();
    let finished = commit(&home, &auth.workspace, "@-");
    assert_eq!(description(&home, &auth.workspace, "@-"), "Add login");
    assert_eq!(
        run.stdout,
        format!(
            "finished {}  Add login\nwill update: tests\n",
            &finished[..8]
        )
    );
    assert_eq!(bookmark(&home, &repo, "auth"), Some(finished.clone()));
    // The child is behind: one waiting move, from trunk to the new tip.
    assert_eq!(
        updates(&home, &tests),
        [
            json!({ "shape": "move", "from_commit": trunk, "to_commit": finished, "state": "waiting" })
        ]
    );
    let shown = home.kk_in(&repo, &["status", "tests", "--json"]);
    shown.expect_ok();
    let shown = shown.json();
    assert!(
        shown["conditions"]
            .as_array()
            .unwrap()
            .contains(&json!("behind"))
    );
    assert_eq!(shown["update"]["to"], json!(finished));
    assert_eq!(shown["update"]["shape"], "move");

    // Looking again changes nothing and repeats no event.
    home.kk_in(&repo, &["ls"]).expect_ok();
    assert_eq!(home.events_of("update_waiting").len(), 1);
    assert_eq!(home.events_of("bookmark_moved").len(), 1);
}

#[test]
fn done_with_json_prints_the_thread_and_what_it_finished() {
    let (home, _repo, _, auth) = setup();
    write(&auth, "login.txt", "login\n");
    let run = home.kk_in(&auth.workspace, &["done", "-m", "Add login", "--json"]);
    run.expect_ok();
    let json = run.json();
    let finished = commit(&home, &auth.workspace, "@-");
    assert_eq!(json["name"], "auth");
    assert_eq!(json["finished"]["commit"], json!(finished));
    assert_eq!(json["finished"]["title"], "Add login");
    assert_eq!(json["finished_tip"], json!(finished));
    assert_eq!(json["finished_revisions"], 1);
    assert_eq!(json["will_update"], json!([]));
}

#[test]
fn a_commit_by_hand_queues_the_same_update_at_the_next_catch_up() {
    let (home, repo, repo_id, auth) = setup();
    let trunk = commit(&home, &repo, "main");
    let tests = home.add_child(&repo, &repo_id, "tests", &auth, &trunk);
    write(&auth, "login.txt", "login\n");
    home.jj(&auth.workspace, &["commit", "-m", "Add login"]);
    let finished = commit(&home, &auth.workspace, "@-");

    home.kk_in(&repo, &["ls"]).expect_ok();
    assert_eq!(bookmark(&home, &repo, "auth"), Some(finished.clone()));
    assert_eq!(
        updates(&home, &tests),
        [
            json!({ "shape": "move", "from_commit": trunk, "to_commit": finished, "state": "waiting" })
        ]
    );
}

#[test]
fn a_failing_done_check_prints_its_output_and_commits_nothing() {
    let (home, _repo, _, auth) = setup();
    home.write_config("[done]\ncheck = \"echo the tests failed; exit 3\"\n");
    write(&auth, "login.txt", "login\n");
    let before = commit(&home, &auth.workspace, "@-");

    let run = home.kk_in(&auth.workspace, &["done", "-m", "Add login"]);
    run.expect_code(1);
    assert!(run.stderr.contains("the tests failed"), "{}", run.stderr);
    assert!(run.stderr.contains("code 3"), "{}", run.stderr);
    assert_eq!(commit(&home, &auth.workspace, "@-"), before);
    assert_eq!(description(&home, &auth.workspace, "@"), "");
}

#[test]
fn a_passing_done_check_runs_in_the_workspace_first() {
    let (home, _repo, _, auth) = setup();
    // It runs in the thread's folder, the only place with login.txt, and
    // leaves a mark outside it.
    home.write_config("[done]\ncheck = \"test -f login.txt && touch $HOME/check-ran\"\n");
    write(&auth, "login.txt", "login\n");
    home.kk_in(&auth.workspace, &["done", "-m", "Add login"])
        .expect_ok();
    assert_eq!(description(&home, &auth.workspace, "@-"), "Add login");
    assert!(home.path().join("check-ran").is_file());
}

#[test]
fn a_done_check_that_changes_files_stops_before_committing() {
    let (home, _repo, _, auth) = setup();
    home.write_config("[done]\ncheck = \"echo formatted >> login.txt\"\n");
    write(&auth, "login.txt", "login\n");
    let run = home.kk_in(&auth.workspace, &["done", "-m", "Add login", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "changed_during_check");
    assert_eq!(description(&home, &auth.workspace, "@"), "");
}

#[test]
fn done_refuses_with_no_changes() {
    let (home, _repo, _, auth) = setup();
    let run = home.kk_in(&auth.workspace, &["done", "-m", "Nothing", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "no_changes");
}

#[test]
fn done_refuses_a_diverged_thread() {
    let (home, repo, _, auth) = setup();
    // A merge in the chain: `@` gets a second parent.
    home.jj(&repo, &["new", "root()", "-m", "side"]);
    let side = commit(&home, &repo, "@");
    home.jj(&auth.workspace, &["new", "@", &side]);
    write(&auth, "login.txt", "login\n");
    let run = home.kk_in(&auth.workspace, &["done", "-m", "Add login", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "diverged");
}

#[test]
fn done_refuses_a_thread_in_recovery() {
    let (home, _repo, _, auth) = setup();
    write(&auth, "login.txt", "login\n");
    // Only a failed proof makes `recovery`, and updates are another
    // module's; the row is what kk done reads.
    let now = home.now_ms();
    home.write_db(|tx| {
        tx.execute(
            "INSERT INTO base_updates (update_id, thread_id, shape, from_commit, to_commit,
               state, created_at)
             VALUES ('u1', ?1, 'move', 'a', 'b', 'recovery', ?2)",
            rusqlite::params![auth.id, now],
        )
        .unwrap();
    });
    let run = home.kk_in(&auth.workspace, &["done", "-m", "Add login", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "recovery");
}

#[test]
fn done_in_a_stale_workspace_refuses_and_names_kk_sync() {
    let (home, repo, _, auth) = setup();
    // Moving the thread's `@` from the main folder, onto a commit with
    // another file, leaves its files behind: the workspace is stale.
    let head = commit(&home, &auth.workspace, "@");
    std::fs::write(repo.join("side.txt"), "side\n").unwrap();
    home.jj(&repo, &["commit", "-m", "side"]);
    home.jj(&repo, &["rebase", "-r", &head, "-d", "@-"]);
    write(&auth, "login.txt", "login\n");
    let run = home.kk_in(&auth.workspace, &["done", "-m", "Add login", "--json"]);
    run.expect_code(4);
    let error = &run.json()["error"];
    assert_eq!(error["reason"], "stale");
    assert_eq!(error["next"], json!(["kk sync"]));
    // The edit is still on disk.
    assert_eq!(
        std::fs::read_to_string(auth.workspace.join("login.txt")).unwrap(),
        "login\n"
    );
}

#[test]
fn a_conflict_beneath_the_working_revision_needs_a_squash_first() {
    let (home, _repo, _, auth) = setup();
    write(&auth, "x.txt", "1\n");
    home.jj(&auth.workspace, &["commit", "-m", "r1"]);
    let r1 = commit(&home, &auth.workspace, "@-");
    write(&auth, "x.txt", "2\n");
    home.jj(&auth.workspace, &["commit", "-m", "r2"]);
    // Change r1 under r2, so r2 no longer applies cleanly.
    home.jj(&auth.workspace, &["edit", &r1]);
    write(&auth, "x.txt", "3\n");
    home.jj(&auth.workspace, &["status"]);
    let r2 = home
        .jj(
            &auth.workspace,
            &[
                "log",
                "--no-graph",
                "-r",
                "description(exact:'r2\n')",
                "-T",
                "commit_id",
            ],
        )
        .trim()
        .to_string();
    home.jj(&auth.workspace, &["new", &r2]);
    // The fix lands in `@`, but r2 keeps its conflict.
    write(&auth, "x.txt", "2\n");

    let run = home.kk_in(&auth.workspace, &["done", "-m", "Fix it"]);
    run.expect_code(4);
    let r2_now = home
        .jj(
            &auth.workspace,
            &["log", "--no-graph", "-r", "@-", "-T", "commit_id"],
        )
        .trim()
        .to_string();
    assert!(
        run.stderr
            .contains(&format!("jj squash --into {}", &r2_now[..8])),
        "{}",
        run.stderr
    );
    assert!(run.stderr.contains("x.txt"), "{}", run.stderr);

    home.jj(&auth.workspace, &["squash", "--into", &r2_now]);
    write(&auth, "y.txt", "more\n");
    home.kk_in(&auth.workspace, &["done", "-m", "More"])
        .expect_ok();
    assert_eq!(description(&home, &auth.workspace, "@-"), "More");
}

#[test]
fn a_bookmark_someone_deleted_is_left_alone_and_done_says_so() {
    let (home, repo, _, auth) = setup();
    home.jj(&repo, &["bookmark", "delete", "auth"]);
    write(&auth, "login.txt", "login\n");
    let run = home.kk_in(&auth.workspace, &["done", "-m", "Add login"]);
    run.expect_ok();
    assert!(
        run.stderr.contains("bookmark auth was deleted or renamed"),
        "{}",
        run.stderr
    );
    assert_eq!(bookmark(&home, &repo, "auth"), None);
    assert_eq!(description(&home, &auth.workspace, "@-"), "Add login");
}

#[test]
fn a_file_jj_left_out_is_named_and_stays_unfinished() {
    let (home, repo, _, auth) = setup();
    write(&auth, "login.txt", "login\n");
    let big: Vec<u8> = (0..2 * 1024 * 1024).map(|at| (at % 251) as u8).collect();
    std::fs::write(auth.workspace.join("big.bin"), &big).unwrap();

    let run = home.kk_in(&auth.workspace, &["done", "-m", "Add login"]);
    run.expect_ok();
    assert!(run.stdout.contains("left out: big.bin"), "{}", run.stdout);
    let files = home.jj(&auth.workspace, &["file", "list", "-r", "@-"]);
    assert!(
        files.contains("login.txt") && !files.contains("big.bin"),
        "{files}"
    );
    assert_eq!(std::fs::read(auth.workspace.join("big.bin")).unwrap(), big);
    let status = home.kk_in(&repo, &["status", "auth", "--json"]);
    assert_eq!(status.json()["unsaved_files"], json!(["big.bin"]));
}

#[test]
fn an_agent_may_finish_only_its_own_thread() {
    let (home, repo, repo_id, auth) = setup();
    let other = home.add_thread(&repo, &repo_id, "other");
    write(&auth, "login.txt", "login\n");
    let run = home.kk_env(
        &repo,
        &["done", "auth", "-m", "Add login", "--json"],
        &[("KIKI_THREAD", &other.id)],
    );
    run.expect_code(3);
    // Its own thread works, from its folder.
    home.kk_env(
        &auth.workspace,
        &["done", "-m", "Add login"],
        &[("KIKI_THREAD", &auth.id)],
    )
    .expect_ok();
}

/// Killed just after `jj commit`: the next catch-up moves the bookmark and
/// writes the child's update, as for a plain `jj commit`.
#[test]
fn a_crash_after_the_commit_is_finished_by_catch_up() {
    let (home, repo, repo_id, auth) = setup();
    let trunk = commit(&home, &repo, "main");
    let tests = home.add_child(&repo, &repo_id, "tests", &auth, &trunk);
    write(&auth, "login.txt", "login\n");
    home.stop_at("done.commit:after");
    let run = home.kk_in(&auth.workspace, &["done", "-m", "Add login"]);
    assert_eq!(run.signal, Some(9), "{}", run.stderr);
    std::fs::remove_file(home.layout().stop_at()).ok();

    home.kk_in(&repo, &["ls"]).expect_ok();
    let finished = commit(&home, &auth.workspace, "@-");
    assert_eq!(description(&home, &auth.workspace, "@-"), "Add login");
    assert_eq!(bookmark(&home, &repo, "auth"), Some(finished.clone()));
    assert_eq!(updates(&home, &tests).len(), 1);
    // Again: nothing changes.
    home.kk_in(&repo, &["ls"]).expect_ok();
    assert_eq!(updates(&home, &tests).len(), 1);
    assert_eq!(home.events_of("bookmark_moved").len(), 1);
}

/// Killed just before `jj commit`: nothing happened, and a second run works.
#[test]
fn a_crash_before_the_commit_leaves_the_edit_for_another_run() {
    let (home, _repo, _, auth) = setup();
    write(&auth, "login.txt", "login\n");
    home.stop_at("done.commit:before");
    let run = home.kk_in(&auth.workspace, &["done", "-m", "Add login"]);
    assert_eq!(run.signal, Some(9), "{}", run.stderr);
    std::fs::remove_file(home.layout().stop_at()).ok();
    assert_eq!(description(&home, &auth.workspace, "@"), "");
    home.kk_in(&auth.workspace, &["done", "-m", "Add login"])
        .expect_ok();
    assert_eq!(description(&home, &auth.workspace, "@-"), "Add login");
}

/// Provisional rule for issue #3: a child's edit that puts back the old
/// base's version of a file its last update brought is refused once.
#[test]
fn an_edit_that_undoes_the_last_update_is_refused_once() {
    let (home, repo, repo_id, auth) = setup();
    write(&auth, "f.txt", "one\n");
    home.jj(&auth.workspace, &["commit", "-m", "A1"]);
    let a1 = commit(&home, &auth.workspace, "@-");
    let tests = home.add_child(&repo, &repo_id, "tests", &auth, &a1);
    write(&auth, "f.txt", "two\n");
    home.jj(&auth.workspace, &["commit", "-m", "A2"]);
    let a2 = commit(&home, &auth.workspace, "@-");
    // What the update module leaves after a move: the child on A2, and a
    // `done` row that names the files the move changed.
    home.jj(&tests.workspace, &["rebase", "-b", "@", "-d", &a2]);
    let change = home.jj(&repo, &["log", "--no-graph", "-r", &a2, "-T", "change_id"]);
    let now = home.now_ms();
    home.write_db(|tx| {
        tx.execute(
            "INSERT INTO base_updates (update_id, thread_id, shape, from_commit, to_commit,
               state, changed_paths, ended_at, created_at)
             VALUES ('u1', ?1, 'move', ?2, ?3, 'done', '[\"f.txt\"]', ?4, ?4)",
            rusqlite::params![tests.id, a1, a2, now],
        )
        .unwrap();
        tx.execute(
            "UPDATE threads SET synced_base = ?1, base_change = ?2 WHERE thread_id = ?3",
            rusqlite::params![a2, change.trim(), tests.id],
        )
        .unwrap();
    });
    // An editor that still held the old file saves it again.
    write(&tests, "f.txt", "one\n");

    let run = home.kk_in(&tests.workspace, &["done", "-m", "Put it back", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "undoes_update");
    let notes = home.rows("SELECT kind, cause FROM notes WHERE cause = 'undo:u1'");
    assert_eq!(notes, [json!({ "kind": "update", "cause": "undo:u1" })]);
    // Once is enough: the agent may mean it.
    home.kk_in(&tests.workspace, &["done", "-m", "Put it back"])
        .expect_ok();
    assert_eq!(description(&home, &tests.workspace, "@-"), "Put it back");
}

#[test]
fn an_edit_that_changes_the_file_further_is_not_an_undo() {
    let (home, repo, repo_id, auth) = setup();
    write(&auth, "f.txt", "one\n");
    home.jj(&auth.workspace, &["commit", "-m", "A1"]);
    let a1 = commit(&home, &auth.workspace, "@-");
    let tests = home.add_child(&repo, &repo_id, "tests", &auth, &a1);
    let now = home.now_ms();
    home.write_db(|tx| {
        tx.execute(
            "INSERT INTO base_updates (update_id, thread_id, shape, from_commit, to_commit,
               state, changed_paths, ended_at, created_at)
             VALUES ('u1', ?1, 'move', ?2, ?2, 'done', '[\"f.txt\"]', ?3, ?3)",
            rusqlite::params![tests.id, a1, now],
        )
        .unwrap();
    });
    write(&tests, "f.txt", "three\n");
    home.kk_in(&tests.workspace, &["done", "-m", "Three"])
        .expect_ok();
}
