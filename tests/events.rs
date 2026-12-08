//! `kk events`: the event list as text or JSON Lines, with a `seq` cursor.
//! See `docs/reference/book/09-commands.md#kk-events` and
//! `docs/reference/book/12-observability.md#events`.

use crate::support;

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use serde_json::Value;
use support::{Home, KK_TEST};

fn lines(stdout: &str) -> Vec<Value> {
    stdout
        .lines()
        .map(|line| serde_json::from_str(line).expect("each line is one JSON object"))
        .collect()
}

/// A home with two repos, each with one thread made by `kk new`.
fn setup() -> (Home, PathBuf, PathBuf) {
    let home = Home::new();
    let app = home.repo("app");
    let blog = home.repo("blog");
    home.register(&app);
    home.register(&blog);
    home.kk_in(&app, &["new", "login"]).expect_ok();
    home.kk_in(&blog, &["new", "post"]).expect_ok();
    (home, app, blog)
}

#[test]
fn events_print_json_lines_with_a_cursor_that_works_from_any_folder() {
    let (home, app, blog) = setup();

    // Outside a repo: every event, oldest first, with the book's keys.
    let all = home.kk(&["events", "--json"]);
    all.expect_ok();
    let events = lines(&all.stdout);
    assert!(events.len() >= 2);
    for event in &events {
        for key in [
            "seq",
            "time",
            "repo_id",
            "thread_id",
            "actor",
            "kind",
            "detail",
        ] {
            assert!(event.get(key).is_some(), "{key} missing from {event}");
        }
    }
    let seqs: Vec<i64> = events.iter().map(|e| e["seq"].as_i64().unwrap()).collect();
    assert!(seqs.windows(2).all(|pair| pair[0] < pair[1]), "{seqs:?}");
    let created: Vec<&Value> = events
        .iter()
        .filter(|event| event["kind"] == "thread_created")
        .collect();
    assert_eq!(created.len(), 2);
    assert_eq!(created[0]["actor"], "owner");

    // In a repo: only its events.
    let app_events = lines(&home.kk_in(&app, &["events", "--json"]).stdout);
    let app_repo = app_events[0]["repo_id"].clone();
    assert!(app_events.iter().all(|event| event["repo_id"] == app_repo));
    assert!(app_events.len() < events.len());

    // `--since` takes a cursor from one folder and goes on in another.
    let cursor = app_events.last().unwrap()["seq"].as_i64().unwrap();
    let later = lines(
        &home
            .kk_in(&blog, &["events", "--json", "--since", &cursor.to_string()])
            .stdout,
    );
    assert!(
        later
            .iter()
            .all(|event| event["seq"].as_i64().unwrap() > cursor)
    );
    assert!(later.iter().all(|event| event["repo_id"] != app_repo));

    // A thread's name keeps that thread's events.
    let login = lines(&home.kk(&["events", "--json", "login"]).stdout);
    assert!(!login.is_empty());
    let id = login[0]["thread_id"].clone();
    assert!(login.iter().all(|event| event["thread_id"] == id));

    // Text: one line each, starting with the seq.
    let text = home.kk(&["events"]);
    text.expect_ok();
    assert_eq!(text.stdout.lines().count(), events.len());
    let first = text
        .stdout
        .lines()
        .find(|line| line.contains("thread_created"))
        .unwrap();
    assert!(first.contains("login"), "{first}");
}

#[test]
fn follow_prints_new_events_as_they_happen() {
    let home = Home::new();
    let app = home.repo("app");
    home.register(&app);

    let mut child = home
        .command(KK_TEST)
        .args(["events", "--follow", "--json"])
        .current_dir(&app)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    // A reader thread passes each line on, so a hang fails the test
    // instead of blocking it.
    let stdout = child.stdout.take().unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if send.send(line).is_err() {
                break;
            }
        }
    });

    home.kk_in(&app, &["new", "login"]).expect_ok();
    let created = loop {
        let line = receive
            .recv_timeout(Duration::from_secs(10))
            .expect("kk events --follow printed the new event");
        let event: Value = serde_json::from_str(&line).unwrap();
        if event["kind"] == "thread_created" {
            break event;
        }
    };
    assert_eq!(created["detail"]["name"], "login");
    child.kill().unwrap();
    child.wait().unwrap();
}

/// 14-testing.md, "Commands and output": a cursor from earlier, then
/// `--follow`, prints every later event once, in order. The stored
/// events and the live ones meet while other commands keep writing, so a
/// repeat or a gap would show at that seam.
#[test]
fn a_cursor_then_follow_prints_every_later_event_once_in_order() {
    let (home, app, _blog) = setup();
    let cursor = lines(&home.kk(&["events", "--json"]).stdout)[0]["seq"]
        .as_i64()
        .unwrap();

    // Writers start before the follower, and go on while it starts.
    let writers: Vec<_> = (0..4)
        .map(|n| {
            let flag = if n % 2 == 0 { "--pin" } else { "--no-pin" };
            home.command(KK_TEST)
                .args(["set", "login", flag])
                .current_dir(&app)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap()
        })
        .collect();
    let mut child = home
        .command(KK_TEST)
        .args([
            "events",
            "--since",
            &cursor.to_string(),
            "--follow",
            "--json",
        ])
        .current_dir(home.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if send.send(line).is_err() {
                break;
            }
        }
    });
    for writer in writers {
        support::finish(writer);
    }
    // One more event after the follower surely runs.
    home.kk_in(&app, &["set", "login", "--mode", "guarded"])
        .expect_ok();

    let expected: Vec<i64> = home
        .rows(&format!(
            "SELECT seq FROM events WHERE seq > {cursor} ORDER BY seq"
        ))
        .iter()
        .map(|row| row["seq"].as_i64().unwrap())
        .collect();
    assert!(expected.len() >= 2, "{expected:?}");
    let mut printed = Vec::new();
    while printed.last() != expected.last() {
        let line = receive
            .recv_timeout(Duration::from_secs(10))
            .unwrap_or_else(|_| panic!("printed {printed:?}, expected {expected:?}"));
        let event: Value = serde_json::from_str(&line).unwrap();
        printed.push(event["seq"].as_i64().unwrap());
    }
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(printed, expected);
}
