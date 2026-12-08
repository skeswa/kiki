//! `kk ls`, `kk status`, and which thread a command means. See
//! `docs/reference/book/09-commands.md` and the "Commands and output"
//! table in `docs/reference/book/14-testing.md`.
//!
//! Most tests make threads with [`Home::add_thread`], which is fast
//! because it starts no agent. One test uses the real `kk new`, to see a
//! live agent in the list.

use crate::support;

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use support::{Home, Thread};

/// A registered repo `app` in a fresh home.
fn setup() -> (Home, PathBuf, String) {
    let home = Home::new();
    let repo = home.repo("app");
    let repo_id = home.register(&repo);
    (home, std::fs::canonicalize(repo).unwrap(), repo_id)
}

fn trunk(home: &Home, repo: &Path) -> String {
    home.jj(
        repo,
        &["log", "--no-graph", "-r", "main@origin", "-T", "commit_id"],
    )
    .trim()
    .to_string()
}

/// Finishes a revision in the thread's workspace with `jj commit`, which
/// catch-up notices.
fn finish_revision(home: &Home, thread: &Thread, file: &str, title: &str) -> String {
    std::fs::write(thread.workspace.join(file), format!("{title}\n")).unwrap();
    home.jj(&thread.workspace, &["commit", "-m", title]);
    home.jj(
        &thread.workspace,
        &["log", "--no-graph", "-r", "@-", "-T", "commit_id"],
    )
    .trim()
    .to_string()
}

/// The keys of the thread shape in `docs/reference/book/09-commands.md#output-for-scripts`.
const SHAPE: &[&str] = &[
    "thread_id",
    "name",
    "parent",
    "created_by",
    "lifecycle",
    "arrived_how",
    "conditions",
    "agent",
    "last_hook",
    "outcome",
    "harness",
    "account",
    "mode",
    "permissions",
    "pinned",
    "workspace",
    "bookmark",
    "finished_tip",
    "synced_base",
    "finished_revisions",
    "unfinished_files",
    "unsaved_files",
];

fn assert_shape(thread: &Value) {
    let keys: Vec<&str> = thread
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    for key in SHAPE {
        assert!(keys.contains(key), "{key} missing from {thread}");
    }
}

#[test]
fn ls_lists_a_live_agent_with_glyphs_words_and_the_json_shape() {
    let (home, repo, repo_id) = setup();
    home.kk_in(&repo, &["new", "login"]).expect_ok();
    let base = trunk(&home, &repo);

    let listed = home.kk_in(&repo, &["ls", "--json"]);
    listed.expect_ok();
    let json = listed.json();
    let entry = &json["repos"][0];
    assert_eq!(entry["repo_id"], json!(repo_id));
    assert_eq!(entry["trunk"], json!(base));
    assert_eq!(entry["live_agents"], 1);
    assert_eq!(entry["live_agents_limit"], 5);
    let thread = &entry["threads"][0];
    assert_shape(thread);
    assert_eq!(thread["name"], "login");
    assert_eq!(thread["lifecycle"], "active");
    assert_eq!(thread["conditions"], json!([]));
    assert_eq!(thread["finished_tip"], json!(base));
    assert_eq!(thread["unsaved_files"], json!([]));

    // Text: the repo line, then a row with the base glyph, the agent's
    // glyph, and its state in words.
    let text = home.kk_in(&repo, &["ls"]);
    text.expect_ok();
    let lines: Vec<&str> = text.stdout.lines().collect();
    assert_eq!(
        lines[0],
        format!("app  trunk {}  1 of 5 agents live", &base[..8])
    );
    let agent = thread["agent"].as_str().unwrap();
    let glyph = match agent {
        "idle" => "○",
        "working" => "●",
        other => panic!("a new agent is {other}"),
    };
    assert!(
        lines[1].starts_with(&format!("  login  ──  {glyph} {agent}")),
        "{:?}",
        lines[1]
    );
}

#[test]
fn ls_marks_the_current_thread_and_shows_work_and_lifecycles_in_words() {
    let (home, repo, repo_id) = setup();
    let login = home.add_thread(&repo, &repo_id, "login");
    finish_revision(&home, &login, "login.txt", "Add the login form");
    std::fs::write(login.workspace.join("draft.txt"), "draft\n").unwrap();
    home.jj(&login.workspace, &["status"]);
    home.add_thread_row(&repo_id, "broken", "failed");
    home.add_thread_row(&repo_id, "old", "closed");

    let listed = home.kk_in(&login.workspace, &["ls"]);
    listed.expect_ok();
    let rows: Vec<&str> = listed.stdout.lines().skip(1).collect();
    assert_eq!(rows.len(), 2, "{}", listed.stdout);
    let login_row = rows.iter().find(|row| row.contains("login")).unwrap();
    assert!(login_row.starts_with("▸ login"), "{login_row}");
    assert!(login_row.contains("· stopped"), "{login_row}");
    assert!(
        login_row.contains("1 finished, 1 file unfinished"),
        "{login_row}"
    );
    let broken = rows.iter().find(|row| row.contains("broken")).unwrap();
    assert!(broken.contains("! failed"), "{broken}");

    // `--all` adds closed threads.
    let all = home.kk_in(&repo, &["ls", "--all", "--json"]);
    all.expect_ok();
    let names: Vec<Value> = all.json()["repos"][0]["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|thread| thread["name"].clone())
        .collect();
    assert!(names.contains(&json!("old")), "{names:?}");
    let all_text = home.kk_in(&repo, &["ls", "--all"]);
    assert!(all_text.stdout.contains("□ closed"), "{}", all_text.stdout);

    // The JSON counts the work too.
    let json = home.kk_in(&repo, &["ls", "--json"]).json();
    let login_json = json["repos"][0]["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|thread| thread["name"] == "login")
        .unwrap()
        .clone();
    assert_eq!(login_json["finished_revisions"], 1);
    assert_eq!(login_json["unfinished_files"], 1);
    assert_eq!(login_json["conditions"], json!(["unfinished"]));
    assert_eq!(login_json["agent"], "stopped");
}

#[test]
fn ls_lists_this_repo_inside_it_and_every_repo_elsewhere_or_with_all_repos() {
    let home = Home::new();
    let app = home.repo("app");
    let blog = home.repo("blog");
    home.register(&app);
    home.register(&blog);

    let count = |dir: &Path, args: &[&str]| {
        let run = home.kk_in(dir, args);
        run.expect_ok();
        run.json()["repos"].as_array().unwrap().len()
    };
    assert_eq!(count(&app, &["ls", "--json"]), 1);
    assert_eq!(count(home.path(), &["ls", "--json"]), 2);
    assert_eq!(count(&app, &["ls", "--all-repos", "--json"]), 2);

    // `kk` alone, with no terminal, prints what `kk ls` prints.
    let bare = home.kk_in(&app, &[]);
    bare.expect_ok();
    assert_eq!(bare.stdout, home.kk_in(&app, &["ls"]).stdout);
}

#[test]
fn which_thread_follows_the_argument_then_kiki_thread_then_the_folder() {
    let (home, repo, repo_id) = setup();
    let login = home.add_thread(&repo, &repo_id, "login");
    let docs = home.add_thread(&repo, &repo_id, "docs");
    let name = |run: support::Run| {
        run.expect_ok();
        run.json()["name"].as_str().unwrap().to_string()
    };

    // The folder decides when nothing else does.
    assert_eq!(
        name(home.kk_in(&login.workspace, &["status", "--json"])),
        "login"
    );
    // KIKI_THREAD beats the folder.
    assert_eq!(
        name(home.kk_env(
            &login.workspace,
            &["status", "--json"],
            &[("KIKI_THREAD", &docs.id)]
        )),
        "docs"
    );
    // An argument beats both, as a name or as an id.
    assert_eq!(
        name(home.kk_env(
            &login.workspace,
            &["status", "login", "--json"],
            &[("KIKI_THREAD", &docs.id)]
        )),
        "login"
    );
    assert_eq!(
        name(home.kk_in(&repo, &["status", &docs.id, "--json"])),
        "docs"
    );

    // A name that means nothing exits 2 and names `kk ls`.
    let missing = home.kk_in(&repo, &["status", "nope", "--json"]);
    missing.expect_code(2);
    assert_eq!(missing.json()["error"]["next"], json!(["kk ls"]));
    // Outside any repo, with no thread, there is nothing to show.
    home.kk(&["status", "--json"]).expect_code(2);
}

#[test]
fn status_explains_one_thread_with_the_added_fields() {
    let (home, repo, repo_id) = setup();
    let login = home.add_thread(&repo, &repo_id, "login");
    let tip = finish_revision(&home, &login, "login.txt", "Add the login form");
    let base = trunk(&home, &repo);

    let run = home.kk_in(&repo, &["status", "login", "--json"]);
    run.expect_ok();
    let json = run.json();
    assert_shape(&json);
    assert_eq!(json["base"], json!({ "thread": null, "commit": base }));
    assert_eq!(json["update"], Value::Null);
    assert_eq!(json["notes_waiting"], 0);
    assert_eq!(json["messages_waiting"], 0);
    assert_eq!(json["last_message"], Value::Null);
    assert_eq!(json["arrival"], Value::Null);
    assert_eq!(json["problems"], json!([]));
    assert_eq!(json["finished_tip"], json!(tip));

    let text = home.kk_in(&repo, &["status", "login"]);
    text.expect_ok();
    let lines: Vec<&str> = text.stdout.lines().collect();
    assert!(lines[0].starts_with("login  active"), "{}", text.stdout);
    assert!(lines[0].contains("· stopped"), "{}", text.stdout);
    assert_eq!(lines[1], format!("  base      trunk {}", &base[..8]));
    assert_eq!(
        lines[2],
        format!(
            "  work      1 finished revision, tip {}, bookmark none",
            &tip[..8]
        )
    );
    assert_eq!(lines[3], "  agent     claude-code, autonomous, reviewed");
    assert!(text.stdout.contains("  gates     none"));
}

#[test]
fn status_in_a_repo_with_no_thread_shows_the_repo_and_what_needs_attention() {
    let (home, repo, repo_id) = setup();
    home.add_thread_row(&repo_id, "broken", "failed");

    let run = home.kk_in(&repo, &["status", "--json"]);
    run.expect_ok();
    let json = run.json();
    assert_eq!(json["repo"]["repo_id"], json!(repo_id));
    assert_eq!(json["watcher"]["running"], false);
    assert_eq!(json["attention"][0]["thread"], "broken");
    assert_eq!(json["attention"][0]["kind"], "failed");

    let text = home.kk_in(&repo, &["status"]);
    text.expect_ok();
    assert!(text.stdout.starts_with("app  trunk "), "{}", text.stdout);
    assert!(text.stdout.contains("watcher   not running"));
    assert!(text.stdout.contains("attention broken  failed"));
}

#[test]
fn status_lists_the_threads_revisions_then_trunk() {
    let (home, repo, repo_id) = setup();
    let login = home.add_thread(&repo, &repo_id, "login");
    let first = finish_revision(&home, &login, "a.txt", "Add the login model");
    let second = finish_revision(&home, &login, "b.txt", "Add the login form");
    std::fs::write(login.workspace.join("c.txt"), "draft\n").unwrap();
    home.jj(&login.workspace, &["status"]);
    let base = trunk(&home, &repo);

    let run = home.kk_in(&login.workspace, &["status"]);
    run.expect_ok();
    let lines: Vec<&str> = run.stdout.lines().collect();
    let start = lines
        .iter()
        .position(|line| *line == "  revisions")
        .unwrap_or_else(|| panic!("no revisions in:\n{}", run.stdout));
    let lines = &lines[start + 1..];
    assert!(lines[0].starts_with("    @  "), "{}", run.stdout);
    assert!(lines[0].contains("(no description)"));
    assert!(lines[0].ends_with("unfinished, 1 file"), "{}", lines[0]);
    assert!(lines[1].starts_with(&format!("    ●  {}  Add the login form", &second[..8])));
    assert!(lines[1].ends_with("finished tip"), "{}", lines[1]);
    assert!(lines[2].starts_with(&format!("    ●  {}  Add the login model", &first[..8])));
    assert!(
        lines[3].starts_with(&format!("  trunk     {}", &base[..8])),
        "{}",
        run.stdout
    );

    let json = home.kk_in(&login.workspace, &["status", "--json"]).json();
    let revisions = json["revisions"].as_array().unwrap();
    assert_eq!(revisions.len(), 3);
    assert_eq!(revisions[1]["commit"], json!(second));
    assert_eq!(revisions[1]["finished_tip"], true);
    assert_eq!(json["trunk"]["commit"], json!(base));

    // The old command is gone (D-0038).
    home.kk_in(&login.workspace, &["log"]).expect_code(2);
}

#[test]
fn help_lists_every_command_in_a_group_and_leaves_out_the_watcher() {
    let (home, repo, _) = setup();
    let run = home.kk_in(&repo, &["--help"]);
    run.expect_ok();
    let titles: Vec<&str> = run
        .stdout
        .lines()
        .filter(|line| line.ends_with(':') && !line.starts_with(' '))
        .collect();
    // A command that nobody put in a group would show under "Other:".
    assert_eq!(
        titles,
        [
            "Every day:",
            "For agents:",
            "Thread upkeep:",
            "Setup:",
            "Options:"
        ],
        "{}",
        run.stdout
    );
    assert!(run.stdout.contains("\n  new      "), "{}", run.stdout);
    assert!(!run.stdout.contains("\n  watch "), "{}", run.stdout);
    assert!(!run.stdout.contains("\n  hook "), "{}", run.stdout);
    // Hidden commands still run.
    home.kk_in(&repo, &["watch", "--status"]).expect_ok();
}

#[test]
fn looking_changes_nothing_in_jj() {
    let (home, repo, repo_id) = setup();
    let login = home.add_thread(&repo, &repo_id, "login");
    std::fs::write(login.workspace.join("draft.txt"), "not saved yet\n").unwrap();
    let heads = home.op_heads(&repo);

    for args in [vec!["ls"], vec!["status", "login"], vec!["status"]] {
        home.kk_in(&repo, &args).expect_ok();
    }
    assert_eq!(home.op_heads(&repo), heads);
}

#[test]
fn a_mistyped_command_with_json_prints_a_json_error() {
    let (home, repo, _) = setup();
    let run = home.kk_in(&repo, &["ls", "--json", "--no-such-flag"]);
    run.expect_code(2);
    let error = &run.json()["error"];
    assert_eq!(error["code"], 2);
    assert_eq!(error["reason"], "usage");
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("--no-such-flag"),
        "{error}"
    );
    // Without --json, clap's own message goes to standard error.
    let run = home.kk_in(&repo, &["ls", "--no-such-flag"]);
    run.expect_code(2);
    assert!(run.stdout.is_empty());
    assert!(run.stderr.contains("--no-such-flag"), "{}", run.stderr);
    // Help is not a mistake.
    home.kk_in(&repo, &["ls", "--json", "--help"]).expect_ok();
}
