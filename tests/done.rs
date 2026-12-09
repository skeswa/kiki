//! `kk done`: finishing the working revision. See
//! `docs/reference/book/03-threads.md#finishing-work`,
//! `docs/reference/book/09-commands.md#kk-done`, and the "Finishing and
//! bases" table in `docs/reference/book/14-testing.md`.
//!
//! Each test edits a thread's folder as an agent would, then runs the real
//! `kk done` there, with real jj and SQLite. Threads come from
//! [`Home::add_thread`] and [`Home::add_child`], which start no agent.

use crate::support;

use std::path::{Path, PathBuf};

use serde_json::json;
use support::{Home, Thread};

/// A registered repo `app` with thread `auth` on trunk, which has its
/// bookmark.
fn setup() -> (Home, PathBuf, String, Thread) {
    let (home, (repo, repo_id, auth)) = Home::prepared("done", |home| {
        let repo = std::fs::canonicalize(home.repo("app")).unwrap();
        let repo_id = home.register(&repo);
        let auth = home.add_thread(&repo, &repo_id, "auth");
        home.add_bookmark(&repo, &auth);
        (repo, repo_id, auth)
    });
    (home, repo, repo_id, auth)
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

#[test]
fn done_finishes_the_working_revision_moves_the_bookmark_and_names_the_child() {
    let (home, repo, repo_id, auth) = setup();
    let trunk = home.commit(&repo, "main");
    let tests = home.add_child(&repo, &repo_id, "tests", &auth, &trunk);
    write(&auth, "login.txt", "login\n");

    let run = home.kk_in(&auth.workspace, &["done", "-m", "Add login"]);
    run.expect_ok();
    let finished = home.commit(&auth.workspace, "@-");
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
        home.base_updates(&tests.id),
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
    let finished = home.commit(&auth.workspace, "@-");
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
    let trunk = home.commit(&repo, "main");
    let tests = home.add_child(&repo, &repo_id, "tests", &auth, &trunk);
    write(&auth, "login.txt", "login\n");
    home.jj(&auth.workspace, &["commit", "-m", "Add login"]);
    let finished = home.commit(&auth.workspace, "@-");

    home.kk_in(&repo, &["ls"]).expect_ok();
    assert_eq!(bookmark(&home, &repo, "auth"), Some(finished.clone()));
    assert_eq!(
        home.base_updates(&tests.id),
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
    let before = home.commit(&auth.workspace, "@-");

    let run = home.kk_in(&auth.workspace, &["done", "-m", "Add login"]);
    run.expect_code(1);
    assert!(run.stderr.contains("the tests failed"), "{}", run.stderr);
    assert!(run.stderr.contains("code 3"), "{}", run.stderr);
    assert_eq!(home.commit(&auth.workspace, "@-"), before);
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
    let side = home.commit(&repo, "@");
    home.jj(&auth.workspace, &["new", "@", &side]);
    write(&auth, "login.txt", "login\n");
    let run = home.kk_in(&auth.workspace, &["done", "-m", "Add login", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "diverged");
}

#[test]
fn done_refuses_a_thread_in_recovery() {
    let (home, repo, repo_id, auth) = setup();
    let trunk = home.commit(&repo, "main");
    let tests = home.add_child(&repo, &repo_id, "tests", &auth, &trunk);
    let a1 = home.finish(&auth, "a1.txt", "A1");
    write(&tests, "login.txt", "login\n");
    // A byte that changes while jj moves the files fails the update's
    // proof, so the real update leaves `tests` in recovery.
    home.jj_fault(
        "flip",
        json!({
            "match": ["rebase"],
            "action": "flip_byte",
            "path": tests.workspace.join("login.txt"),
            "offset": 0,
        }),
    );
    let moved = home.drive(&["update", "tests", &a1]);
    moved.expect_ok();
    assert_eq!(moved.json()["state"], "recovery");

    let run = home.kk_in(&tests.workspace, &["done", "-m", "Add login", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "recovery");
}

#[test]
fn done_in_a_stale_workspace_refuses_and_names_kk_sync() {
    let (home, repo, _, auth) = setup();
    // Moving the thread's `@` from the main folder, onto a commit with
    // another file, leaves its files behind: the workspace is stale.
    let head = home.commit(&auth.workspace, "@");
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
    let r1 = home.commit(&auth.workspace, "@-");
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
    let trunk = home.commit(&repo, "main");
    let tests = home.add_child(&repo, &repo_id, "tests", &auth, &trunk);
    write(&auth, "login.txt", "login\n");
    home.stop_at("done.commit:after");
    let run = home.kk_in(&auth.workspace, &["done", "-m", "Add login"]);
    assert_eq!(run.signal, Some(9), "{}", run.stderr);
    std::fs::remove_file(home.layout().stop_at()).ok();

    home.kk_in(&repo, &["ls"]).expect_ok();
    let finished = home.commit(&auth.workspace, "@-");
    assert_eq!(description(&home, &auth.workspace, "@-"), "Add login");
    assert_eq!(bookmark(&home, &repo, "auth"), Some(finished.clone()));
    assert_eq!(home.base_updates(&tests.id).len(), 1);
    // Again: nothing changes.
    home.kk_in(&repo, &["ls"]).expect_ok();
    assert_eq!(home.base_updates(&tests.id).len(), 1);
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

/// `tests` on A1 in `auth`, moved by a real update onto A2, which changed
/// `f.txt` from `old` to `new`. Returns the home, the repo, `tests`, and
/// the update.
fn moved_from_to(old: &str, new: &str) -> (Home, PathBuf, Thread, String) {
    let (home, repo, repo_id, auth) = setup();
    write(&auth, "f.txt", old);
    home.jj(&auth.workspace, &["commit", "-m", "A1"]);
    let a1 = home.commit(&auth.workspace, "@-");
    let tests = home.add_child(&repo, &repo_id, "tests", &auth, &a1);
    write(&auth, "f.txt", new);
    home.jj(&auth.workspace, &["commit", "-m", "A2"]);
    let a2 = home.commit(&auth.workspace, "@-");
    let moved = home.drive(&["update", "tests", &a2]);
    moved.expect_ok();
    let moved = moved.json();
    assert_eq!(moved["state"], "done", "{moved}");
    assert!(
        moved["changed"]
            .as_array()
            .unwrap()
            .contains(&json!("f.txt")),
        "{moved}"
    );
    let update_id = moved["update_id"].as_str().unwrap().to_string();
    (home, repo, tests, update_id)
}

/// Five lines, and the same with a line that the base update adds.
const BEFORE: &str = "alpha\nbeta\ngamma\ndelta\nepsilon\n";
const AFTER: &str = "alpha\nfrom the base\nbeta\ngamma\ndelta\nepsilon\n";

/// The attention items of the repo, from `kk status` outside any thread.
fn attention(home: &Home, repo: &Path) -> Vec<serde_json::Value> {
    let status = home.kk_in(repo, &["status", "--json"]);
    status.expect_ok();
    status.json()["attention"].as_array().unwrap().clone()
}

/// D-0032: an edit that puts back the old base's version of a file that
/// the last update changed is refused once. The second `kk done` goes
/// ahead, records a soft event, and the attention list shows it.
#[test]
fn an_edit_that_undoes_the_last_update_is_refused_once_then_listed() {
    let (home, repo, tests, update_id) = moved_from_to("one\n", "two\n");
    // An editor that still held the old file saves it again.
    write(&tests, "f.txt", "one\n");

    let run = home.kk_in(&tests.workspace, &["done", "-m", "Put it back", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "undoes_update");
    let cause = format!("undo:{update_id}");
    let notes = home.rows(&format!(
        "SELECT kind, cause FROM notes WHERE cause = '{cause}'"
    ));
    assert_eq!(notes, [json!({ "kind": "update", "cause": cause })]);
    assert!(home.events_of("base_change_undone").is_empty());

    // Once is enough: the agent may mean it.
    home.kk_in(&tests.workspace, &["done", "-m", "Put it back"])
        .expect_ok();
    assert_eq!(description(&home, &tests.workspace, "@-"), "Put it back");
    let events = home.events_of("base_change_undone");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["level"], "soft");
    assert_eq!(events[0]["thread_id"], json!(tests.id));
    let detail: serde_json::Value =
        serde_json::from_str(events[0]["detail"].as_str().unwrap()).unwrap();
    assert_eq!(detail["update_id"], json!(update_id));
    assert_eq!(detail["files"], json!(["f.txt"]));

    let items = attention(&home, &repo);
    let undone: Vec<_> = items
        .iter()
        .filter(|item| item["kind"] == "base_change_undone")
        .collect();
    assert_eq!(undone.len(), 1, "{items:?}");
    assert_eq!(undone[0]["thread"], "tests");
    assert_eq!(undone[0]["about"], "f.txt");
    assert_eq!(
        undone[0]["detail"],
        "base change undone on purpose in f.txt"
    );
}

/// The probe's failing case (observation 4): a shell command rewrites the
/// whole file from the agent's memory. The agent's own edit is in it, but
/// the line the base update added is not. The file equals neither base,
/// so only a line-by-line check sees it.
#[test]
fn a_rewrite_that_keeps_the_agents_edit_but_drops_the_bases_line_is_refused() {
    let (home, _, tests, _) = moved_from_to(BEFORE, AFTER);
    write(&tests, "f.txt", &format!("{BEFORE}from the agent\n"));

    let run = home.kk_in(&tests.workspace, &["done", "-m", "Add a line", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "undoes_update");
    assert!(
        run.json()["error"]["message"]
            .as_str()
            .unwrap()
            .contains("f.txt"),
        "{}",
        run.stdout
    );
}

/// Changing the base's new line on purpose is the agent's own work, not
/// an undo, even though the added line is gone.
#[test]
fn an_edit_of_the_bases_new_line_is_not_an_undo() {
    let (home, _, tests, _) = moved_from_to(BEFORE, AFTER);
    write(
        &tests,
        "f.txt",
        "alpha\nfrom the base, improved\nbeta\ngamma\ndelta\nepsilon\n",
    );
    home.kk_in(&tests.workspace, &["done", "-m", "Improve it"])
        .expect_ok();
    assert!(home.events_of("base_change_undone").is_empty());
}

#[test]
fn an_edit_that_changes_the_file_further_is_not_an_undo() {
    let (home, _, tests, _) = moved_from_to("one\n", "two\n");
    write(&tests, "f.txt", "three\n");
    home.kk_in(&tests.workspace, &["done", "-m", "Three"])
        .expect_ok();
}

/// Two jj commands that run at once can each leave an operation head,
/// and jj joins them at its next ordinary command
/// (`docs/reference/book/13-architecture/op-log-watcher.md#several-operation-heads`).
/// When that happens in the middle of `kk done`, kiki cannot read jj, which
/// is exit code 5 ("an outside tool is not answering"), not 6, which means
/// time ran out (`docs/reference/book/09-commands.md#exit-codes`).
#[test]
fn done_that_meets_several_operation_heads_exits_with_code_5() {
    let (home, repo, _, auth) = setup();
    write(&auth, "login.txt", "login\n");
    let older = home.jj(
        &repo,
        &["op", "log", "--no-graph", "-n1", "-T", r#"id ++ "\n""#],
    );
    // Right after kiki saves the folder, another jj writes from an older
    // operation, which leaves a second head.
    home.jj_fault(
        "second-head",
        json!({
            "match": ["status"],
            "action": "run",
            "when": "after",
            "argv": [
                home.layout().bin().join("jj"),
                "-R", repo,
                format!("--at-op={}", older.trim()),
                "--ignore-working-copy",
                "describe", "-m", "a second head",
            ],
        }),
    );

    let run = home.kk_in(&auth.workspace, &["done", "-m", "Add login"]);
    assert_eq!(run.code, Some(5), "{run:?}");
    assert!(
        run.stderr.contains("several operation heads"),
        "{}",
        run.stderr
    );
    assert_eq!(home.op_heads(&repo).len(), 2);
    // Nothing was finished, and the next call joins the heads and works.
    home.kk_in(&auth.workspace, &["done", "-m", "Add login"])
        .expect_ok();
    assert_eq!(description(&home, &auth.workspace, "@-"), "Add login");
}
