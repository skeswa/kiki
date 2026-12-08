//! `kk switch`: showing a thread's terminals in Rex.app, through the Rex
//! control API. See `docs/reference/book/09-commands.md#kk-switch` and
//! `docs/reference/book/13-architecture/terminal-runtime.md#showing-a-thread`.
//!
//! The fake Rex server answers `client.list` from `viewers.json` and
//! plays macOS's `open -a`. No test opens a real app.

use crate::support;

use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use kiki::outside::fake::read_lines;
use serde_json::{Value, json};
use support::{Home, KK_TEST, finish, wait_for};

/// A repo `app` with one thread, `login`, made by `kk new`.
fn setup() -> (Home, PathBuf, String) {
    let home = Home::new();
    let repo = home.repo("app");
    home.register(&repo);
    let run = home.kk_in(&repo, &["new", "login", "--json"]);
    run.expect_ok();
    let session: String = home
        .db()
        .query_row("SELECT rex_session FROM threads", [], |row| row.get(0))
        .unwrap();
    (home, repo, session)
}

fn set_viewers(home: &Home, file: &str, viewers: Value) {
    std::fs::write(home.layout().rex().join(file), viewers.to_string()).unwrap();
}

fn viewer(id: &str) -> Value {
    json!({ "client_id": id, "kind": "app", "name": "Rex" })
}

fn performs(home: &Home) -> Vec<Value> {
    home.rex_requests()
        .into_iter()
        .filter(|request| request["method"] == "client.perform")
        .collect()
}

fn opened(home: &Home) -> Vec<Value> {
    read_lines(&home.layout().rex().join("opened.jsonl"))
}

#[test]
fn with_one_viewer_it_asks_that_viewer_to_show_the_session() {
    let (home, repo, session) = setup();
    set_viewers(&home, "viewers.json", json!([viewer("client:1")]));

    let run = home.kk_in(&repo, &["switch", "login", "--json"]);
    run.expect_ok();
    assert_eq!(run.json()["label"], "app/login");
    assert_eq!(run.json()["client_id"], "client:1");
    let asked = performs(&home);
    assert_eq!(asked.len(), 1);
    assert_eq!(
        asked[0]["payload"],
        json!({ "client_id": "client:1", "action": "select_session", "session_id": session })
    );
    assert!(opened(&home).is_empty());

    // `kk attach` is another name for it. The thread itself is unchanged.
    let before = home.rows("SELECT * FROM threads");
    home.kk_in(&repo, &["attach", "login"]).expect_ok();
    assert_eq!(home.rows("SELECT * FROM threads"), before);
}

#[test]
fn with_no_viewer_it_opens_rex_app_and_uses_the_one_that_attaches() {
    let (home, repo, _) = setup();
    set_viewers(&home, "viewer-on-open.json", json!([viewer("client:7")]));

    let run = home.kk_in(&repo, &["switch", "login", "--json"]);
    run.expect_ok();
    assert_eq!(
        opened(&home),
        vec![json!({ "app": "/Applications/Rex.app" })]
    );
    assert_eq!(performs(&home)[0]["payload"]["client_id"], "client:7");
}

#[test]
fn with_no_viewer_after_opening_or_several_it_prints_the_label_and_exits_4() {
    let (home, repo, _) = setup();
    // Nothing attaches. Once the app was opened, the fake clock moves past
    // the wait.
    let child = home
        .command(KK_TEST)
        .args(["switch", "login"])
        .current_dir(&repo)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    wait_for("Rex.app to be opened", Duration::from_secs(10), || {
        (!opened(&home).is_empty()).then_some(())
    });
    home.advance_clock(Duration::from_secs(6));
    let run = finish(child);
    run.expect_code(4);
    assert!(run.stderr.contains("app/login"), "{}", run.stderr);
    assert!(performs(&home).is_empty());

    set_viewers(
        &home,
        "viewers.json",
        json!([viewer("client:1"), viewer("client:2")]),
    );
    let run = home.kk_in(&repo, &["switch", "login", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "several_viewers");
    assert!(
        run.json()["error"]["message"]
            .as_str()
            .unwrap()
            .contains("app/login")
    );
    assert!(performs(&home).is_empty());
}

#[test]
fn an_app_that_cannot_be_reached_exits_5_and_the_agent_keeps_working() {
    let (home, repo, _) = setup();
    std::fs::write(home.layout().rex().join("open-fails"), "").unwrap();
    let run = home.kk_in(&repo, &["switch", "login", "--json"]);
    run.expect_code(5);
    assert_eq!(run.json()["error"]["reason"], "rex_app_unreachable");
    let live = home.rows("SELECT * FROM sessions WHERE state IN ('claimed','running')");
    assert_eq!(live.len(), 1);

    // A viewer that refuses, as one with Remote Control off would.
    std::fs::remove_file(home.layout().rex().join("open-fails")).unwrap();
    set_viewers(&home, "viewers.json", json!([viewer("client:1")]));
    home.rex_fault(
        "refuse",
        json!({ "method": "client.perform", "action": "fail" }),
    );
    let run = home.kk_in(&repo, &["switch", "login", "--json"]);
    run.expect_code(5);
    assert_eq!(run.json()["error"]["reason"], "rex_app_refused");
}

#[test]
fn a_gone_session_names_kk_restart_and_an_agent_may_not_switch() {
    let (home, repo, session) = setup();
    let thread: String = home
        .db()
        .query_row("SELECT thread_id FROM threads", [], |row| row.get(0))
        .unwrap();

    let agent = home.kk_env(
        &repo,
        &["switch", "login", "--json"],
        &[("KIKI_THREAD", &thread)],
    );
    agent.expect_code(3);

    // The session ends behind kiki's back.
    home.write_db(|tx| {
        tx.execute(
            "UPDATE threads SET rex_session = 'session:gone' WHERE rex_session = ?1",
            [&session],
        )
        .unwrap();
    });
    let run = home.kk_in(&repo, &["switch", "login", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "session_gone");
    assert_eq!(run.json()["error"]["next"], json!(["kk resume login"]));
}
