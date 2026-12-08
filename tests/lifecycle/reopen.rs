//! `kk resume` of a closed thread. See `docs/reference/book/03-threads.md#reopening`.

use std::process::Stdio;
use std::time::Duration;

use serde_json::json;

use super::support::{KK_TEST, finish};
use super::{read, world};

#[test]
fn a_kept_thread_reopens_at_its_tip_with_its_ignored_files_and_conversation() {
    let w = world();
    w.new_thread("login");
    let conversation = w.live_sessions("login")[0]["harness_session_id"].clone();
    let tip = w.finish_revision("login", "src/login.txt", "login page\n");
    w.write("login", ".env", "SECRET=1\n");
    w.kk(&["close", "login", "--keep"]).expect_ok();
    let folder = w.folder("login");
    assert!(!folder.exists());

    // A closed thread keeps its account when it comes back, and the old
    // command is gone (D-0038).
    let run = w.kk(&["resume", "login", "--account", "work", "--json"]);
    run.expect_code(2);
    assert_eq!(run.json()["error"]["reason"], "account_with_closed");
    w.kk(&["reopen", "login"]).expect_code(2);

    let run = w.kk(&["resume", "login", "--json"]);
    run.expect_ok();
    let shown = run.json();
    assert_eq!(shown["resumed"], "reopened");
    assert_eq!(shown["lifecycle"], "active");
    assert_eq!(shown["start"], json!(tip));
    assert_eq!(shown["copied"], json!([".env"]));

    // The same path and the same thread, at the finished tip.
    assert_eq!(w.thread("login")["lifecycle"], "active");
    assert_eq!(w.thread("login")["thread_id"], shown["thread_id"]);
    assert_eq!(read(&folder.join(".env")), "SECRET=1\n");
    assert_eq!(read(&folder.join("src/login.txt")), "login page\n");
    let parent = w.home.jj(
        &folder,
        &["log", "--no-graph", "-r", "@-", "-T", "commit_id"],
    );
    assert_eq!(parent.trim(), tip);
    // The kept bookmark stays where it was.
    assert!(w.bookmarks().contains("login "), "{}", w.bookmarks());

    // The conversation resumes: one live harness, on the same session.
    let live = w.live_sessions("login");
    assert_eq!(live.len(), 1);
    assert_eq!(live[0]["harness_session_id"], conversation);
    assert_eq!(live[0]["reason"], "reopen");
    let starts = w.home.harness_starts();
    assert_eq!(starts.last().unwrap()["resumed"], true);

    // The events name the old revisions. The trash entry stays.
    let reopened = w.home.events_of("thread_reopened");
    assert_eq!(reopened.len(), 1);
    assert!(reopened[0]["detail"].as_str().unwrap().contains(&tip));
    assert_eq!(w.trash()[0]["state"], "held");
}

#[test]
fn a_thread_with_no_changes_reopens_at_its_base_with_a_new_bookmark() {
    let w = world();
    let made = w.new_thread("login");
    w.kk(&["close", "login"]).expect_ok();
    assert!(!w.bookmarks().contains("login "));
    let run = w.kk(&["resume", "login", "--json"]);
    run.expect_ok();
    assert_eq!(run.json()["start"], made["synced_base"]);
    assert!(w.bookmarks().contains("login "), "{}", w.bookmarks());
    assert_eq!(w.thread("login")["bookmark"], "login");
}

#[test]
fn reopen_prints_how_to_bring_back_unfinished_work() {
    let w = world();
    w.new_thread("login");
    w.write("login", "src/app.txt", "half done\n");
    let closed = w.kk(&["close", "login", "--unfinished", "--json"]);
    closed.expect_ok();
    let commit = closed.json()["unfinished"][0]["commit"]
        .as_str()
        .unwrap()
        .to_string();
    let run = w.kk(&["resume", "login"]);
    run.expect_ok();
    assert!(
        run.stderr.contains(&format!("jj restore --from {commit}")),
        "{}",
        run.stderr
    );
}

#[test]
fn two_reopens_at_once_let_one_win() {
    let w = world();
    w.new_thread("login");
    w.kk(&["close", "login"]).expect_ok();
    let start = || {
        w.home
            .command(KK_TEST)
            .args(["resume", "login", "--json"])
            .current_dir(&w.repo)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let (a, b) = (start(), start());
    let (a, b) = (finish(a), finish(b));
    let mut codes = [a.code, b.code];
    codes.sort();
    assert_eq!(codes, [Some(0), Some(4)], "{a:?}\n{b:?}");
    assert_eq!(w.thread("login")["lifecycle"], "active");
    assert_eq!(w.live_sessions("login").len(), 1);
}

#[test]
fn reopen_is_refused_at_the_agent_cap_unless_the_owner_goes_over() {
    let w = world();
    w.home.write_config("[limits]\nlive_agents = 1\n");
    w.new_thread("login");
    w.kk(&["close", "login"]).expect_ok();
    w.new_thread("other");
    let run = w.kk(&["resume", "login", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "agent_cap");
    w.kk(&["resume", "login", "--over-limit"]).expect_ok();
    assert_eq!(w.thread("login")["lifecycle"], "active");
}

#[test]
fn an_agent_that_never_reports_in_leaves_the_thread_closed_and_edits_for_repair() {
    let w = world();
    w.new_thread("login");
    w.kk(&["close", "login"]).expect_ok();
    // The new harness writes a file but never reports in.
    w.home.harness_script(
        "default",
        json!({
            "session_start": false,
            "steps": [{ "do": "write", "path": "src/new.txt", "text": "an edit\n" }],
        }),
    );
    let folder = w.folder("login");
    let mut reopen = w.home.spawn_kk(&w.repo, &["resume", "login", "--json"]);
    reopen.wait_for("the harness to write", || {
        folder.join("src/new.txt").is_file().then_some(())
    });
    w.home.advance_clock(Duration::from_secs(61));
    let run = reopen.finish();
    run.expect_code(1);
    assert_eq!(run.json()["error"]["reason"], "reopen_failed");

    // Closed again, and the folder with its edit is kept.
    assert_eq!(w.thread("login")["lifecycle"], "closed");
    assert_eq!(read(&folder.join("src/new.txt")), "an edit\n");
    assert!(w.live_sessions("login").is_empty());

    let listed = w.kk(&["repair", "--json"]);
    listed.expect_ok();
    let problems = listed.json()["problems"].clone();
    assert_eq!(problems[0]["kind"], "reopen_left_edits", "{problems}");

    w.kk(&["repair", "login", "--choose", "adopt"]).expect_ok();
    assert_eq!(w.thread("login")["lifecycle"], "active");
    let after = w.kk(&["repair", "--json"]);
    assert_eq!(after.json()["problems"], json!([]));
}
