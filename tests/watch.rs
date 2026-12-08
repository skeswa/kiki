//! The watcher, `kk watch`, and notifications, end to end. See
//! `docs/reference/book/13-architecture/op-log-watcher.md#the-watcher`,
//! `docs/reference/book/12-observability.md#notifications`, and the rows
//! under "Catch-up and the watcher" in `docs/reference/book/14-testing.md`.
//!
//! The watcher's waits read the fake clock. A test waits until the watcher
//! says what it waits for (`Home::waiting_until`), then moves the clock to
//! that time. So no test sleeps, and a catch-up happens exactly when the
//! test lets it.

use crate::support;

use std::path::Path;
use std::time::Duration;

use kiki::outside::{OsProcesses, Processes};
use serde_json::{Value, json};
use support::{Home, process_exists, wait_for};

const SOON: Duration = Duration::from_secs(10);

fn setup() -> (Home, std::path::PathBuf, String) {
    let home = Home::new();
    let repo = home.repo("app");
    let repo_id = home.register(&repo);
    (home, repo, repo_id)
}

fn catch_ups(home: &Home) -> i64 {
    home.watch_last()["catch_ups"].as_i64().unwrap_or(0)
}

/// Lets the watcher's current burst end: waits until it waits for the
/// burst, then moves the clock there. Returns the number of catch-ups
/// before.
fn end_burst(home: &Home, watcher: u32) -> i64 {
    let before = catch_ups(home);
    let until = home.waiting_until(watcher, "burst");
    home.set_clock(until);
    wait_for("the catch-up after the burst", SOON, || {
        (catch_ups(home) > before).then_some(())
    });
    before
}

/// Lets every burst end until the watcher sleeps on its timer, and
/// returns when the timer rings. The Rex connection, for one, wakes the
/// watcher when it starts.
fn settle(home: &Home, watcher: u32) -> i64 {
    wait_for("the watcher to settle", SOON, || {
        let wait = home
            .waits()
            .into_iter()
            .find(|wait| wait["pid"] == watcher)?;
        let until = wait["until"].as_i64()?;
        if wait["why"] == "idle" {
            return Some(until);
        }
        home.set_clock(until.max(home.now_ms()));
        None
    })
}

fn alive(starts: &[Value]) -> Vec<i64> {
    starts
        .iter()
        .filter_map(|start| start["pid"].as_i64())
        .filter(|pid| process_exists(*pid))
        .collect()
}

fn add_event(home: &Home, kind: &str, level: &str, thread: Option<&str>) -> i64 {
    let now = home.now_ms();
    home.write_db(|tx| {
        tx.execute(
            "INSERT INTO events (at, thread_id, actor, kind, level, detail)
             VALUES (?1, ?2, 'kiki', ?3, ?4, '{}')",
            rusqlite::params![now, thread, kind, level],
        )
        .unwrap();
        tx.last_insert_rowid()
    })
}

fn notified_at(home: &Home, seq: i64) -> Value {
    home.rows(&format!("SELECT notified_at FROM events WHERE seq = {seq}"))[0]["notified_at"]
        .clone()
}

#[test]
fn status_reports_no_watcher_and_starts_none() {
    let (home, repo, _) = setup();
    home.allow_watcher();

    let run = home.kk_in(&repo, &["watch", "--status"]);
    run.expect_ok();
    assert_eq!(run.stdout.trim(), "not running");
    let json = home.kk_in(&repo, &["watch", "--status", "--json"]).json();
    assert_eq!(json["running"], false);
    assert!(home.watch_starts().is_empty(), "--status starts no watcher");
}

#[test]
fn a_command_starts_one_detached_watcher_even_when_ten_run_at_once() {
    let (home, repo, _) = setup();
    home.allow_watcher();

    std::thread::scope(|scope| {
        let runs: Vec<_> = (0..10)
            .map(|_| scope.spawn(|| home.kk_in(&repo, &["ls"])))
            .collect();
        for run in runs {
            run.join().unwrap().expect_ok();
        }
    });
    let starts = home.watch_starts();
    assert!(!starts.is_empty(), "a command started a watcher");

    // Every watcher but one waits for the lock, by the fake clock.
    let waiting = wait_for("every extra watcher to wait for the lock", SOON, || {
        let waiting: Vec<Value> = home
            .waits()
            .into_iter()
            .filter(|wait| wait["why"] == "watch.lock")
            .collect();
        (waiting.len() == starts.len() - 1).then_some(waiting)
    });
    let latest = waiting
        .iter()
        .filter_map(|wait| wait["until"].as_i64())
        .max()
        .unwrap_or(home.now_ms());
    home.set_clock(latest);
    let winner = wait_for("one watcher to remain", SOON, || {
        let alive = alive(&starts);
        (alive.len() == 1).then(|| alive[0])
    });

    let status = home.kk_in(&repo, &["watch", "--status", "--json"]).json();
    assert_eq!(status["running"], true);
    assert_eq!(status["pid"], winner);
    // Detached: its own session, working in `/`.
    // SAFETY: `getsid` only reads.
    assert_eq!(unsafe { libc::getsid(winner as i32) }, winner as i32);
    assert_eq!(
        OsProcesses.cwd(winner as i32).as_deref(),
        Some(Path::new("/"))
    );

    // With one running, the next command starts none.
    home.kk_in(&repo, &["ls"]).expect_ok();
    assert_eq!(home.watch_starts().len(), starts.len());
}

#[test]
fn a_hook_starts_a_missing_watcher() {
    let (home, repo, _) = setup();
    home.allow_watcher();

    home.hook(&repo, "Stop", &json!({}), &[]).expect_ok();
    let started = wait_for("a watcher", SOON, || {
        home.watch_starts()
            .first()
            .and_then(|start| start["pid"].as_i64())
    });
    wait_for("it to take the lock", SOON, || {
        (home.meta("watch.pid") == Some(started.to_string())).then_some(())
    });
}

#[test]
fn a_second_watcher_says_one_runs_and_exits_zero() {
    let (home, repo, _) = setup();
    let first = home.start_watcher();

    let text = home.kk_in(&repo, &["watch", "--status"]);
    text.expect_ok();
    let line = text.stdout.trim();
    assert!(
        line.starts_with(&format!("running, process {}, since ", first.id())),
        "{line}"
    );
    assert!(line.ends_with("last catch-up 0 seconds ago"), "{line}");

    let second = home.spawn_watcher_from(Path::new(support::KK_TEST));
    let until = home.waiting_until(second.id(), "watch.lock");
    home.set_clock(until);
    let run = second.finish();
    run.expect_ok();
    assert_eq!(
        run.stdout.trim(),
        format!("a watcher is already running, process {}", first.id())
    );
    assert!(process_exists(first.id() as i64));
}

#[test]
fn only_the_owner_stops_it_and_the_next_command_starts_another() {
    let (home, repo, _) = setup();
    let first = home.start_watcher();
    home.allow_watcher();

    let agent = home.kk_env(&repo, &["watch", "--stop"], &[("KIKI_THREAD", "t1")]);
    agent.expect_code(3);
    assert!(process_exists(first.id() as i64));

    let run = home.kk_in(&repo, &["watch", "--stop"]);
    run.expect_ok();
    assert_eq!(
        run.stdout.trim(),
        format!("stopped the watcher, process {}", first.id())
    );
    let ended = first.finish();
    assert_eq!(ended.signal, Some(libc::SIGTERM));

    // Neither `--status` nor another `--stop` starts one again.
    let starts = home.watch_starts().len();
    assert_eq!(
        home.kk_in(&repo, &["watch", "--status"]).stdout.trim(),
        "not running"
    );
    assert_eq!(
        home.kk_in(&repo, &["watch", "--stop"]).stdout.trim(),
        "no watcher was running"
    );
    assert_eq!(home.watch_starts().len(), starts);

    home.kk_in(&repo, &["ls"]).expect_ok();
    let next = wait_for("a new watcher", SOON, || {
        home.watch_starts()
            .get(starts)
            .and_then(|start| start["pid"].as_i64())
    });
    wait_for("it to run", SOON, || {
        (home.meta("watch.pid") == Some(next.to_string())).then_some(())
    });
}

#[test]
fn a_jj_command_by_hand_is_seen_with_no_kk_command() {
    let (home, repo, repo_id) = setup();
    let watcher = home.start_watcher();

    home.jj(&repo, &["commit", "-m", "by hand"]);
    end_burst(&home, watcher.id());
    let seen = home.rows(&format!(
        "SELECT op_heads FROM jj_seen WHERE repo_id = '{repo_id}'"
    ));
    let heads: Vec<String> = serde_json::from_str(seen[0]["op_heads"].as_str().unwrap()).unwrap();
    assert_eq!(heads, home.op_heads(&repo));
    assert!(
        home.watch_last()["woke_by"]
            .as_array()
            .unwrap()
            .contains(&json!("op_heads")),
        "{}",
        home.watch_last()
    );
}

#[test]
fn fifty_jj_operations_in_one_burst_make_one_catch_up() {
    let (home, repo, repo_id) = setup();
    let watcher = home.start_watcher();

    for at in 0..50 {
        home.jj(
            &repo,
            &[
                "--ignore-working-copy",
                "bookmark",
                "set",
                &format!("b{at}"),
                "-r",
                "main",
            ],
        );
    }
    let before = end_burst(&home, watcher.id());
    assert_eq!(catch_ups(&home), before + 1);
    let seen = home.rows(&format!(
        "SELECT op_heads FROM jj_seen WHERE repo_id = '{repo_id}'"
    ));
    let heads: Vec<String> = serde_json::from_str(seen[0]["op_heads"].as_str().unwrap()).unwrap();
    assert_eq!(heads, home.op_heads(&repo), "it saw the last operation");
}

#[test]
fn the_timer_catches_up_after_30_seconds_of_quiet() {
    let (home, _repo, _) = setup();
    let watcher = home.start_watcher();
    let last_at = home.watch_last()["at"].as_i64().unwrap();

    let until = home.waiting_until(watcher.id(), "idle");
    assert_eq!(until, last_at + 30_000);
    home.set_clock(until);
    wait_for("the timer's catch-up", SOON, || {
        (catch_ups(&home) == 2).then_some(())
    });
    assert_eq!(home.watch_last()["woke_by"], json!(["timer"]));
}

#[test]
fn a_killed_harness_shows_blocked_and_sends_a_loud_notification() {
    let (home, repo, repo_id) = setup();
    let thread = home.add_thread(&repo, &repo_id, "login");
    home.drive(&["start", &thread.id]).expect_ok();
    let pid = wait_for("the harness to report in", SOON, || {
        home.rows("SELECT pid FROM sessions WHERE state = 'running'")
            .first()
            .and_then(|row| row["pid"].as_i64())
    });
    let watcher = home.start_watcher();

    // SAFETY: this only sends a signal to the scripted harness.
    unsafe {
        libc::kill(pid as i32, libc::SIGKILL);
    }
    // The end may come as several hints: the process, then Rex's event.
    // Keep letting each burst end until the notification is out.
    let sent = wait_for("the notification", SOON, || {
        if let Some(until) = home
            .waits()
            .into_iter()
            .find(|wait| wait["pid"] == watcher.id() && wait["why"] == "burst")
            .and_then(|wait| wait["until"].as_i64())
        {
            home.set_clock(until.max(home.now_ms()));
        }
        home.notifications()
            .into_iter()
            .find(|sent| sent["event"]["kind"] == "agent_crashed")
    });
    assert_eq!(sent["provider"], "macos");
    assert_eq!(sent["title"], "login");
    assert_eq!(sent["sound"], true);
    assert_eq!(sent["event"]["thread_id"], json!(thread.id));

    let ls = home.kk_in(&repo, &["ls", "--json"]);
    ls.expect_ok();
    assert!(ls.stdout.contains("\"blocked\""), "{}", ls.stdout);
}

#[test]
fn a_hung_harness_stays_working_and_is_not_restarted() {
    let (home, repo, repo_id) = setup();
    let thread = home.add_thread(&repo, &repo_id, "login");
    home.harness_script(
        &thread.id,
        json!({"steps": [
            {"do": "prompt", "text": "go"},
            {"do": "wait_file", "path": "never"}
        ]}),
    );
    home.drive(&["start", &thread.id]).expect_ok();
    wait_for("the turn to start", SOON, || {
        home.rows("SELECT turn FROM sessions WHERE turn = 'working'")
            .first()
            .cloned()
    });
    let watcher = home.start_watcher();

    let until = settle(&home, watcher.id());
    let before = catch_ups(&home);
    home.set_clock(until + 30 * 60 * 1000);
    wait_for("a catch-up 30 minutes on", SOON, || {
        (catch_ups(&home) > before).then_some(())
    });
    let ls = home.kk_in(&repo, &["ls", "--json"]);
    ls.expect_ok();
    assert!(ls.stdout.contains("\"working\""), "{}", ls.stdout);
    assert!(ls.stdout.contains("\"last_hook\""), "{}", ls.stdout);
    assert_eq!(home.harness_starts().len(), 1, "not restarted");
}

#[test]
fn a_command_provider_gets_each_event_as_kk_events_prints_it() {
    let (home, _repo, _) = setup();
    let notify = home.layout().program("kiki-notify");
    home.write_config(&format!(
        "[notifications]\nprovider = \"command\"\ncommand = [\"{}\", \"--channel\", \"shop\"]\nlanded = \"silent\"\n",
        notify.display()
    ));
    let watcher = home.start_watcher();

    let loud = add_event(&home, "agent_blocked", "loud", None);
    let quieted = add_event(&home, "landed", "soft", None);
    let silent = add_event(&home, "trunk_moved", "silent", None);
    end_burst(&home, watcher.id());
    assert!(
        home.watch_last()["woke_by"]
            .as_array()
            .unwrap()
            .contains(&json!("database"))
    );

    let sent = home.notifications();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0]["args"], json!(["--channel", "shop"]));
    let printed = home.kk(&["events", "--json", "--since", &(loud - 1).to_string()]);
    let first: Value = serde_json::from_str(printed.stdout.lines().next().unwrap()).unwrap();
    assert_eq!(sent[0]["event"], first);
    assert!(notified_at(&home, loud).is_i64());
    assert!(notified_at(&home, quieted).is_i64(), "handled, not sent");
    assert!(notified_at(&home, silent).is_null());

    // A failing command loses only its own notification.
    std::fs::create_dir_all(home.layout().notify()).unwrap();
    std::fs::write(home.layout().notify().join("fail"), "").unwrap();
    let failed = add_event(&home, "gate_failed", "loud", None);
    end_burst(&home, watcher.id());
    std::fs::remove_file(home.layout().notify().join("fail")).unwrap();
    let next = add_event(&home, "diverged", "loud", None);
    end_burst(&home, watcher.id());

    let sent = home.notifications();
    assert_eq!(sent.len(), 3);
    assert_eq!(
        (sent[1]["event"]["seq"].clone(), sent[1]["failed"].clone()),
        (json!(failed), json!(true))
    );
    assert_eq!(
        (sent[2]["event"]["seq"].clone(), sent[2]["failed"].clone()),
        (json!(next), json!(false))
    );
    assert!(notified_at(&home, failed).is_i64(), "not tried again");
    let events = home.kk(&["events", "--json"]);
    assert!(events.stdout.contains("\"gate_failed\""), "the event stays");
}

#[test]
fn macos_notifications_name_the_thread_and_soft_ones_are_silent_sound() {
    let (home, _repo, repo_id) = setup();
    let thread = home.add_thread_row(&repo_id, "login", "active");
    let watcher = home.start_watcher();

    add_event(&home, "landed", "soft", Some(&thread));
    end_burst(&home, watcher.id());
    let sent = home.notifications();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["title"], "login");
    assert_eq!(
        sent[0]["body"],
        "landed: work landed and its thread was cleaned up"
    );
    assert_eq!(sent[0]["sound"], false);

    home.write_config("[notifications]\nprovider = \"off\"\n");
    let off = add_event(&home, "agent_blocked", "loud", Some(&thread));
    end_burst(&home, watcher.id());
    assert_eq!(home.notifications().len(), 1, "off sends nothing");
    assert!(notified_at(&home, off).is_i64());
}

#[test]
fn a_crash_after_sending_repeats_the_notification_and_never_drops_it() {
    let (home, _repo, _) = setup();
    let first = home.start_watcher();
    home.stop_at("watch.notify:sent");

    let seq = add_event(&home, "agent_blocked", "loud", None);
    let until = home.waiting_until(first.id(), "burst");
    home.set_clock(until);
    let ended = first.finish();
    assert_eq!(ended.signal, Some(libc::SIGKILL));
    assert_eq!(home.notifications().len(), 1);
    assert!(notified_at(&home, seq).is_null());

    // The next watcher sends it again, then marks it.
    let _second = home.start_watcher();
    let sent = home.notifications();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1]["event"]["seq"], seq);
    assert!(notified_at(&home, seq).is_i64());
}

#[test]
fn a_killed_watcher_loses_only_speed() {
    let (home, repo, _) = setup();
    let first = home.start_watcher();
    // SAFETY: this only sends a signal to the watcher.
    unsafe {
        libc::kill(first.id() as i32, libc::SIGKILL);
    }
    first.finish();
    let seq = add_event(&home, "agent_crashed", "loud", None);

    home.allow_watcher();
    home.kk_in(&repo, &["ls"]).expect_ok();
    wait_for("the new watcher to send it", SOON, || {
        home.notifications()
            .into_iter()
            .find(|sent| sent["event"]["seq"] == seq)
    });
}

#[test]
fn an_old_watcher_ends_after_a_migration() {
    let (home, _repo, _) = setup();
    let watcher = home.start_watcher();

    let newer = (kiki::store::SCHEMA_VERSION + 1).to_string();
    home.write_db(|tx| {
        tx.execute(
            "UPDATE meta SET value = ?1 WHERE key = 'schema_version'",
            [&newer],
        )
        .unwrap();
    });
    let until = home.waiting_until(watcher.id(), "burst");
    home.set_clock(until);
    let run = watcher.finish();
    run.expect_ok();
    assert!(
        run.stdout
            .contains("the watcher ended because the database is at schema version"),
        "{}",
        run.stdout
    );
    assert!(home.try_lock("watch.lock").is_some(), "the lock is free");
}

#[test]
fn a_watcher_ends_when_its_program_file_changes() {
    let (home, _repo, _) = setup();
    // A copy, not a hard link. With a hard link, macOS sometimes killed a
    // kk-test that another test started at the same time, with SIGKILL
    // before its `main` ran (7 runs of this file in 40; none without
    // this test).
    let program = home.path().join("kk-copy");
    std::fs::copy(support::KK_TEST, &program).unwrap();
    let watcher = home.spawn_watcher_from(&program);
    let pid = watcher.id().to_string();
    wait_for("the watcher to start", SOON, || {
        (home.meta("watch.pid") == Some(pid.clone())).then_some(())
    });

    // An upgrade puts a new file in its place.
    let new = home.path().join("kk-new");
    std::fs::write(&new, "a new kk").unwrap();
    std::fs::rename(&new, &program).unwrap();
    let run = watcher.finish();
    run.expect_ok();
    assert_eq!(
        run.stdout.trim(),
        "the watcher ended because the kk program file changed"
    );
    let status = home.kk(&["watch", "--status"]);
    assert_eq!(
        status.stdout.trim(),
        "not running; the last watcher ended because the kk program file changed"
    );
}
