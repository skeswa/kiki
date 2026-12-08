//! `kk new`: making a root thread and starting its agent. See
//! `docs/reference/book/03-threads.md#creating-a-thread`,
//! `docs/reference/book/09-commands.md#kk-new`, and the "Creating and
//! launching" table in `docs/reference/book/14-testing.md`.
//!
//! Each test runs the real `kk new` with the fake Rex server and the
//! scripted harness. The harness reports in through the real
//! `kk hook SessionStart`, unless its script says not to.

use crate::support;

use std::path::{Path, PathBuf};
use std::time::Duration;

use kiki::operations::{forward_stop_points, undo_stop_points};
use kiki::thread::create::CREATE;
use serde_json::{Value, json};
use support::{Home, wait_for};

const SOON: Duration = Duration::from_secs(10);

/// A registered repo `app` in a fresh home.
fn setup() -> (Home, PathBuf, String) {
    let home = Home::new();
    let repo = home.repo("app");
    let repo_id = home.register(&repo);
    (home, std::fs::canonicalize(repo).unwrap(), repo_id)
}

/// Where `kk new <slug>` puts the workspace: next to the repo.
fn folder(home: &Home, slug: &str) -> PathBuf {
    std::fs::canonicalize(home.path())
        .unwrap()
        .join(format!("app-kiki-{slug}"))
}

fn trunk(home: &Home, repo: &Path) -> String {
    home.jj(
        repo,
        &["log", "--no-graph", "-r", "main@origin", "-T", "commit_id"],
    )
    .trim()
    .to_string()
}

fn thread(home: &Home, slug: &str) -> Value {
    home.rows(&format!("SELECT * FROM threads WHERE slug = '{slug}'"))
        .pop()
        .unwrap_or_else(|| panic!("no thread {slug}"))
}

fn bookmarks(home: &Home, repo: &Path) -> String {
    home.jj(
        repo,
        &[
            "--ignore-working-copy",
            "bookmark",
            "list",
            "-T",
            r#"name ++ " " ++ if(normal_target, normal_target.commit_id(), "") ++ "\n""#,
        ],
    )
}

fn workspaces(home: &Home, repo: &Path) -> String {
    home.jj(
        repo,
        &[
            "--ignore-working-copy",
            "workspace",
            "list",
            "-T",
            r#"name ++ "\n""#,
        ],
    )
}

fn session_creates(home: &Home) -> usize {
    home.rex_requests()
        .iter()
        .filter(|request| request["method"] == "session.create")
        .count()
}

/// A harness that starts but never runs its session-start hook.
fn silent_harness(home: &Home) {
    home.harness_script("default", json!({ "session_start": false }));
}

#[test]
fn new_makes_the_workspace_bookmark_and_terminal_and_starts_the_agent_once() {
    let (home, repo, repo_id) = setup();
    let base = trunk(&home, &repo);

    let run = home.kk_in(&repo, &["new", "login", "-m", "add a login page", "--json"]);
    println!("kk new took {:?}", run.took);
    run.expect_ok();
    let shown = run.json();
    assert_eq!(shown["name"], "login");
    assert_eq!(shown["lifecycle"], "active");
    assert_eq!(shown["harness"], "claude-code");
    assert_eq!(shown["mode"], "autonomous");
    assert_eq!(shown["permissions"], "reviewed");
    assert_eq!(shown["parent"], Value::Null);
    assert_eq!(shown["created_by"], "owner");
    assert_eq!(shown["bookmark"], "login");
    assert_eq!(shown["synced_base"], json!(base));
    assert_eq!(shown["finished_revisions"], 0);
    let workspace = folder(&home, "login");
    assert_eq!(shown["workspace"], json!(workspace));

    // The workspace sits on trunk, and the bookmark at trunk.
    assert!(workspace.join("src/app.txt").is_file());
    assert!(workspaces(&home, &repo).contains("app-kiki-login"));
    assert!(bookmarks(&home, &repo).contains(&format!("login {base}")));
    let parent = home.jj(
        &workspace,
        &["log", "--no-graph", "-r", "@-", "-T", "commit_id"],
    );
    assert_eq!(parent.trim(), base);

    // One Rex session, labeled `<repo>/<name>`, and one harness with the
    // first prompt.
    assert_eq!(session_creates(&home), 1);
    let starts = wait_for("the harness to start", SOON, || {
        let starts = home.harness_starts();
        (!starts.is_empty()).then_some(starts)
    });
    assert_eq!(starts.len(), 1);
    assert!(
        starts[0]["args"]
            .as_array()
            .unwrap()
            .contains(&json!("add a login page"))
    );

    let row = thread(&home, "login");
    assert_eq!(row["repo_id"], json!(repo_id));
    assert_eq!(row["lifecycle"], "active");
    assert_eq!(row["bookmark_commit"], json!(base));
    let operation = &home.rows("SELECT * FROM operations")[0];
    assert_eq!(operation["kind"], "create");
    assert_eq!(operation["state"], "done");
    let kinds: Vec<Value> = home
        .events()
        .iter()
        .map(|event| event["kind"].clone())
        .collect();
    assert!(kinds.contains(&json!("thread_created")), "{kinds:?}");

    // Text output names the thread, its base, and how to see it.
    let (home2, repo2, _) = setup();
    let text = home2.kk_in(&repo2, &["new", "docs"]);
    text.expect_ok();
    assert!(
        text.stdout.starts_with("docs  on trunk "),
        "{}",
        text.stdout
    );
    assert!(text.stdout.contains("claude-code  autonomous"));
    assert!(text.stdout.contains("Show it: kk switch docs"));
}

#[test]
fn new_without_a_name_picks_an_unnamed_one() {
    let (home, repo, _) = setup();
    let run = home.kk_in(&repo, &["new", "--json"]);
    run.expect_ok();
    let name = run.json()["name"].as_str().unwrap().to_string();
    assert!(name.starts_with("unnamed-") && name.len() == 12, "{name}");
    assert!(folder(&home, &name).is_dir());
}

#[test]
fn a_name_that_a_bookmark_has_is_refused_before_anything_is_made() {
    let (home, repo, _) = setup();
    home.jj(&repo, &["bookmark", "create", "login", "-r", "main"]);

    let run = home.kk_in(&repo, &["new", "login", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "bookmark_exists");
    assert!(!folder(&home, "login").exists());
    assert!(home.rows("SELECT * FROM threads").is_empty());
    assert_eq!(session_creates(&home), 0);

    // A bookmark only on the remote counts too.
    let (home, repo, _) = setup();
    home.jj(&repo, &["bookmark", "create", "shared", "-r", "main"]);
    home.jj(&repo, &["git", "push", "--bookmark", "shared"]);
    home.jj(&repo, &["bookmark", "forget", "shared"]);
    home.jj(&repo, &["git", "fetch"]);
    let run = home.kk_in(&repo, &["new", "shared", "--json"]);
    // `forget` drops the remote record too, so fetch brought it back.
    run.expect_code(4);
    assert!(
        run.json()["error"]["message"]
            .as_str()
            .unwrap()
            .contains("on origin"),
        "{}",
        run.stdout
    );
}

#[test]
fn an_open_thread_name_and_a_bad_name_are_refused() {
    let (home, repo, _) = setup();
    home.kk_in(&repo, &["new", "login"]).expect_ok();
    let again = home.kk_in(&repo, &["new", "login", "--json"]);
    again.expect_code(4);
    assert_eq!(again.json()["error"]["reason"], "name_taken");

    let bad = home.kk_in(&repo, &["new", "no spaces", "--json"]);
    bad.expect_code(2);
    assert_eq!(bad.json()["error"]["reason"], "bad_name");

    // Outside any repo, it names `kk init`.
    let outside = home.kk(&["new", "x", "--json"]);
    outside.expect_code(2);
    assert_eq!(outside.json()["error"]["reason"], "not_in_repo");
}

#[test]
fn a_folder_that_exists_is_never_written_into() {
    let (home, repo, _) = setup();
    let taken = folder(&home, "login");
    std::fs::create_dir_all(&taken).unwrap();
    std::fs::write(taken.join("mine.txt"), "keep me").unwrap();

    let run = home.kk_in(&repo, &["new", "login", "--json"]);
    run.expect_ok();
    let made = PathBuf::from(run.json()["workspace"].as_str().unwrap());
    assert_eq!(made, folder(&home, "login-2"));
    assert_eq!(
        std::fs::read_to_string(taken.join("mine.txt")).unwrap(),
        "keep me"
    );
    assert_eq!(std::fs::read_dir(&taken).unwrap().count(), 1);
}

#[test]
fn a_missing_harness_or_rex_stops_new_with_code_5_before_anything_is_made() {
    let (home, repo, _) = setup();
    std::fs::remove_file(home.layout().program("codex")).unwrap();
    let run = home.kk_in(&repo, &["new", "x", "--harness", "codex", "--json"]);
    run.expect_code(5);
    assert_eq!(run.json()["error"]["reason"], "harness_missing");
    assert!(!folder(&home, "x").exists());
    assert!(home.rows("SELECT * FROM threads").is_empty());

    std::fs::remove_file(home.layout().program("rex")).unwrap();
    let run = home.kk_in(&repo, &["new", "y", "--json"]);
    run.expect_code(5);
    assert!(!folder(&home, "y").exists());
    assert!(home.rows("SELECT * FROM threads").is_empty());
}

#[test]
fn the_agent_cap_refuses_a_new_agent_and_over_limit_passes_it() {
    let (home, repo, _) = setup();
    home.write_config("[limits]\nlive_agents = 1\n");
    home.kk_in(&repo, &["new", "one"]).expect_ok();

    let run = home.kk_in(&repo, &["new", "two", "--json"]);
    run.expect_code(4);
    let error = &run.json()["error"];
    assert_eq!(error["reason"], "agent_cap");
    assert_eq!(error["message"], "1 of 1 agents are live in app");
    assert_eq!(error["next"], json!(["kk ls", "kk close <thread>"]));
    assert!(!folder(&home, "two").exists());

    home.kk_in(&repo, &["new", "two", "--over-limit"])
        .expect_ok();
}

#[test]
fn an_agent_may_not_use_owner_flags_or_start_on_trunk_but_may_start_a_helper() {
    let (home, repo, _) = setup();
    home.kk_in(&repo, &["new", "lead"]).expect_ok();
    let lead = thread(&home, "lead");
    let id = lead["thread_id"].as_str().unwrap();
    let workspace = PathBuf::from(lead["workspace_path"].as_str().unwrap());
    let as_agent = [("KIKI_THREAD", id)];

    for args in [
        vec!["new", "x", "--over-limit", "--json"],
        vec!["new", "x", "--permissions", "unchecked", "--json"],
        vec!["new", "x", "--base", "trunk", "--json"],
    ] {
        let run = home.kk_env(&workspace, &args, &as_agent);
        run.expect_code(3);
    }
    assert!(!folder(&home, "x").exists());
    // Its default base is its own thread: a helper. `tests/bases.rs` has
    // more on children.
    let child = home.kk_env(&workspace, &["new", "x", "--json"], &as_agent);
    child.expect_ok();
    assert_eq!(child.json()["parent"], json!(id));
}

#[test]
fn an_agent_that_never_reports_in_fails_the_thread_and_trashes_the_folder() {
    let (home, repo, _) = setup();
    silent_harness(&home);
    let base = trunk(&home, &repo);

    let mut new = home.spawn_kk(&repo, &["new", "login", "--json"]);
    // Once the harness runs, move the fake clock past the 60 seconds.
    new.wait_for("the harness to start", || {
        (!home.harness_starts().is_empty()).then_some(())
    });
    home.advance_clock(Duration::from_secs(61));
    let run = new.finish();
    run.expect_code(1);
    assert_eq!(run.json()["error"]["reason"], "create_failed");

    // The row stays, failed. The folder is in the trash, the bookmark and
    // the jj workspace are gone, and the harness was ended.
    let row = thread(&home, "login");
    assert_eq!(row["lifecycle"], "failed");
    assert!(!folder(&home, "login").exists());
    let trash = &home.rows("SELECT * FROM trash")[0];
    assert_eq!(trash["state"], "held");
    assert!(Path::new(trash["trash_path"].as_str().unwrap()).is_dir());
    assert!(!bookmarks(&home, &repo).contains(&format!("login {base}")));
    assert!(!workspaces(&home, &repo).contains("app-kiki-login"));
    let session = &home.rows("SELECT * FROM sessions")[0];
    assert_eq!(session["state"], "failed");
    let destroys = home
        .rex_requests()
        .iter()
        .filter(|request| request["method"] == "session.destroy")
        .count();
    assert_eq!(destroys, 1);

    // kk status shows it failed, and the name is free again.
    let status = home.kk_in(&repo, &["status", "login", "--json"]);
    status.expect_ok();
    assert_eq!(status.json()["lifecycle"], "failed");
    home.harness_script("default", json!({}));
    home.kk_in(&repo, &["new", "login"]).expect_ok();
}

/// The row "Rex starts the launcher in the wrong folder": the launcher
/// refuses, so no harness starts, and the thread ends `failed`.
#[test]
fn a_launcher_started_in_the_wrong_folder_refuses_and_the_thread_fails() {
    let (home, repo, _) = setup();
    home.rex_fault(
        "home",
        json!({"method": "session.create", "action": "wrong_cwd"}),
    );

    let mut new = home.spawn_kk(&repo, &["new", "login", "--json"]);
    let block = new.wait_for("the terminal", || home.rex_blocks().into_iter().next());
    let output = new.wait_for("the launcher to refuse", || {
        let output = home.rex_block_output(block["block_id"].as_str().unwrap());
        output.contains("claimed nothing").then_some(output)
    });
    assert!(output.contains("not in the thread's folder"), "{output}");

    home.advance_clock(Duration::from_secs(61));
    let run = new.finish();
    run.expect_code(1);
    assert_eq!(run.json()["error"]["reason"], "create_failed");
    assert_eq!(thread(&home, "login")["lifecycle"], "failed");
    assert!(home.harness_starts().is_empty());
    assert!(!folder(&home, "login").exists());
}

#[test]
fn a_lost_session_create_reply_still_starts_one_harness() {
    let (home, repo, _) = setup();
    home.rex_fault(
        "lost",
        json!({ "method": "session.create", "action": "drop_reply" }),
    );
    let run = home.kk_in(&repo, &["new", "login", "--json"]);
    run.expect_ok();
    assert_eq!(run.json()["lifecycle"], "active");
    assert_eq!(session_creates(&home), 1);
    assert_eq!(home.harness_starts().len(), 1);
}

/// Kills `kk new` at `point`, then lets catch-up finish or undo it. The
/// harness stays silent, so the fake clock decides whether it reported.
fn crash_at(point: &str, reported: bool) -> (Home, PathBuf) {
    let (home, repo, _) = setup();
    if !reported {
        silent_harness(&home);
    }
    home.stop_at(point);
    let run = home.kk_in(&repo, &["new", "login", "--json"]);
    assert_eq!(run.signal, Some(9), "{point}: {}", run.stderr);
    std::fs::remove_file(home.layout().stop_at()).ok();
    (home, repo)
}

/// Every stop point of the create operation gets its own test below, so
/// they run in parallel. This checks that none is missing.
#[test]
fn every_stop_point_has_a_crash_test() {
    let mut expected = forward_stop_points(&CREATE);
    expected.extend(undo_stop_points(&CREATE));
    let mut tested: Vec<String> = BEFORE_REPORT
        .iter()
        .chain(AFTER_REPORT)
        .chain(UNDOING)
        .map(|point| point.to_string())
        .collect();
    expected.sort();
    tested.sort();
    assert_eq!(tested, expected);
}

/// Points where the agent has not reported in yet.
const BEFORE_REPORT: &[&str] = &[
    "create.add_workspace:before",
    "create.add_workspace:after",
    "create.create_bookmark:before",
    "create.create_bookmark:after",
    "create.start_agent:before",
    "create.start_agent:after",
    "create.session_started:before",
];

/// Points after the report: the thread only goes forward.
const AFTER_REPORT: &[&str] = &["create.session_started:after", "create.finish:before"];

/// Points while the steps are undone.
const UNDOING: &[&str] = &[
    "create.add_workspace.undo:before",
    "create.add_workspace.undo:after",
    "create.create_bookmark.undo:before",
    "create.create_bookmark.undo:after",
    "create.start_agent.undo:before",
    "create.start_agent.undo:after",
    "create.session_started.undo:before",
    "create.session_started.undo:after",
    "create.undone:before",
];

/// A crash before the report: catch-up leaves the operation to `kk new`
/// until the 60 seconds pass, then undoes it.
fn crash_before_report(point: &str) {
    let (home, repo) = crash_at(point, false);
    let base = trunk(&home, &repo);

    home.kk_in(&repo, &["ls"]).expect_ok();
    assert_eq!(thread(&home, "login")["lifecycle"], "creating", "{point}");

    home.advance_clock(Duration::from_secs(61));
    let listed = home.kk_in(&repo, &["ls", "--json"]);
    listed.expect_ok();
    assert_eq!(thread(&home, "login")["lifecycle"], "failed", "{point}");
    assert_eq!(
        listed.json()["repos"][0]["threads"][0]["lifecycle"],
        "failed",
        "{point}"
    );
    assert!(!folder(&home, "login").exists(), "{point}");
    assert!(
        !bookmarks(&home, &repo).contains(&format!("login {base}")),
        "{point}"
    );
    assert!(
        !workspaces(&home, &repo).contains("app-kiki-login"),
        "{point}"
    );
    let live = home.rows("SELECT * FROM sessions WHERE state IN ('planned','claimed','running')");
    assert!(live.is_empty(), "{point}: {live:?}");
}

/// A crash after the report: catch-up finishes the thread.
fn crash_after_report(point: &str) {
    let (home, repo) = crash_at(point, true);
    home.advance_clock(Duration::from_secs(61));
    home.kk_in(&repo, &["ls"]).expect_ok();
    let row = thread(&home, "login");
    assert_eq!(row["lifecycle"], "active", "{point}");
    assert_eq!(row["bookmark"], "login", "{point}");
    assert!(folder(&home, "login").is_dir(), "{point}");
}

/// A crash while undoing: catch-up finishes the undo.
fn crash_while_undoing(point: &str) {
    let (home, repo, _) = setup();
    silent_harness(&home);
    home.stop_at(point);
    let mut new = home.spawn_kk(&repo, &["new", "login", "--json"]);
    new.wait_for("the harness to start", || {
        (!home.harness_starts().is_empty()).then_some(())
    });
    home.advance_clock(Duration::from_secs(61));
    let run = new.finish();
    assert_eq!(run.signal, Some(9), "{point}: {}", run.stderr);
    std::fs::remove_file(home.layout().stop_at()).ok();

    home.kk_in(&repo, &["ls"]).expect_ok();
    assert_eq!(thread(&home, "login")["lifecycle"], "failed", "{point}");
    assert!(!folder(&home, "login").exists(), "{point}");
    assert!(
        !workspaces(&home, &repo).contains("app-kiki-login"),
        "{point}"
    );
}

/// One test per stop point.
macro_rules! crash_tests {
    ($check:ident: $($name:ident => $point:literal,)*) => {
        $(
            #[test]
            fn $name() {
                $check($point);
            }
        )*
    };
}

crash_tests! { crash_before_report:
    crash_before_adding_the_workspace => "create.add_workspace:before",
    crash_after_adding_the_workspace => "create.add_workspace:after",
    crash_before_the_bookmark => "create.create_bookmark:before",
    crash_after_the_bookmark => "create.create_bookmark:after",
    crash_before_starting_the_agent => "create.start_agent:before",
    crash_after_starting_the_agent => "create.start_agent:after",
    crash_while_waiting_for_the_report => "create.session_started:before",
}

crash_tests! { crash_after_report:
    crash_after_the_report => "create.session_started:after",
    crash_before_finishing => "create.finish:before",
}

crash_tests! { crash_while_undoing:
    crash_before_undoing_the_workspace => "create.add_workspace.undo:before",
    crash_after_undoing_the_workspace => "create.add_workspace.undo:after",
    crash_before_undoing_the_bookmark => "create.create_bookmark.undo:before",
    crash_after_undoing_the_bookmark => "create.create_bookmark.undo:after",
    crash_before_ending_the_agent => "create.start_agent.undo:before",
    crash_after_ending_the_agent => "create.start_agent.undo:after",
    crash_before_undoing_the_wait => "create.session_started.undo:before",
    crash_after_undoing_the_wait => "create.session_started.undo:after",
    crash_before_marking_it_failed => "create.undone:before",
}
