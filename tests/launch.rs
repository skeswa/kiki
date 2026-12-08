//! Launching an agent once: `kk launch` claims its attempt in the
//! database, and only the first claim starts a harness. See
//! `docs/reference/book/13-architecture/terminal-runtime.md#launching-an-agent-once`
//! and the "Creating and launching" table in
//! `docs/reference/book/14-testing.md`.
//!
//! These tests start an agent with `kk-test drive start`, which runs the
//! library step that `kk new` runs, so each case can start from a thread
//! row made by the kit. The fake Rex server, the real `kk launch`, and the
//! scripted harness do the rest. `tests/new.rs` tests `kk new` itself.

use crate::support;

use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};
use support::{Home, KK_TEST, Run, Thread, finish, process_exists, read_lines, wait_for};

const SOON: Duration = Duration::from_secs(10);

fn setup() -> (Home, Thread) {
    let home = Home::new();
    let repo = home.repo("app");
    let repo_id = home.register(&repo);
    let thread = home.add_thread(&repo, &repo_id, "login");
    (home, thread)
}

fn session_rows(home: &Home) -> Vec<Value> {
    home.rows("SELECT * FROM sessions ORDER BY attempt")
}

fn kinds(home: &Home) -> Vec<String> {
    home.events()
        .iter()
        .map(|event| event["kind"].as_str().unwrap().to_string())
        .collect()
}

/// A claimed attempt. Its harness may already have reported in through the
/// session-start hook, which makes the row `running`.
fn assert_claimed(state: &Value) {
    assert!(state == "claimed" || state == "running", "{state}");
}

fn creates(home: &Home) -> usize {
    home.rex_requests()
        .iter()
        .filter(|request| request["method"] == "session.create")
        .count()
}

#[test]
fn a_new_agent_starts_once_in_its_own_terminal_with_its_first_prompt() {
    let (home, thread) = setup();
    home.add_prompt(&thread.id, "add login");

    let run = home.drive(&["start", &thread.id]);
    run.expect_ok();
    let out = run.json();
    assert_claimed(&out["state"]);
    assert_eq!(out["attempt"], 1);
    assert_eq!(out["reply_lost"], false);

    // One `session.create`, labeled for people, that runs `kk launch`
    // directly: no shell and no login program between.
    let requests = home.rex_requests();
    let create = requests
        .iter()
        .find(|request| request["method"] == "session.create")
        .unwrap();
    assert_eq!(creates(&home), 1);
    let payload = &create["payload"];
    assert_eq!(payload["label"], "app/login");
    let options = &payload["initial_windows"][0]["layout"]["block"]["options"];
    assert_eq!(
        options["command"],
        json!([KK_TEST, "launch", thread.id, "1"])
    );
    assert_eq!(options["cwd"], json!(thread.workspace));
    assert_eq!(options["shell"], "none");
    assert_eq!(options["login"], false);

    // The claim names the launcher's process and its terminal.
    let session = &session_rows(&home)[0];
    assert_claimed(&session["state"]);
    assert_eq!(session["reason"], "new");
    assert_eq!(session["rex_block"], out["rex_block"]);
    let server = &home.rows("SELECT * FROM rex_server")[0];
    assert_eq!(session["rex_instance"], server["instance_id"]);
    let thread_row = &home.rows("SELECT rex_session FROM threads")[0];
    assert_eq!(thread_row["rex_session"], out["rex_session"]);

    // The launcher became the harness: same process, in the workspace,
    // with the first prompt, `KIKI_THREAD`, and no `REX_*` variable.
    let start = wait_for("the harness to start", SOON, || {
        home.harness_starts().into_iter().next()
    });
    assert_eq!(start["pid"], session["pid"]);
    assert_eq!(
        Path::new(start["cwd"].as_str().unwrap())
            .canonicalize()
            .unwrap(),
        thread.workspace
    );
    assert!(
        start["args"]
            .as_array()
            .unwrap()
            .contains(&json!("add login")),
        "{start}"
    );
    let env = start["env"].as_object().unwrap();
    assert_eq!(env["KIKI_THREAD"], thread.id.as_str());
    assert!(env.keys().all(|key| !key.starts_with("REX_")), "{env:?}");
    assert!(!env.contains_key("CLAUDE_CONFIG_DIR"));
    assert!(
        home.state_dir()
            .join("threads")
            .join(&thread.id)
            .join("claude-settings.json")
            .is_file()
    );

    // The prompt went to this session only.
    let note = &home.rows("SELECT * FROM notes")[0];
    assert_eq!(note["given_session"], session["session_id"]);
    assert_eq!(note["attempts"], 1);
    assert!(kinds(&home).contains(&"agent_launched".to_string()));

    // A second start while this agent lives is refused.
    home.drive(&["start", &thread.id]).expect_code(4);
    assert_eq!(home.harness_starts().len(), 1);
}

#[test]
fn a_lost_reply_is_not_sent_again_and_starts_one_harness() {
    let (home, thread) = setup();
    home.rex_fault(
        "lost",
        json!({"method": "session.create", "action": "drop_reply"}),
    );

    let run = home.drive(&["start", &thread.id]);
    run.expect_ok();
    let out = run.json();
    assert_eq!(out["reply_lost"], true);
    assert_claimed(&out["state"]);
    assert_eq!(creates(&home), 1, "kiki called Rex again");
    assert_eq!(home.rex_blocks().len(), 1);

    // The claim named the terminal, and kiki found its session from it.
    assert!(out["rex_session"].is_string(), "{out}");
    let thread_row = &home.rows("SELECT rex_session FROM threads")[0];
    assert_eq!(thread_row["rex_session"], out["rex_session"]);
    wait_for("the harness to start", SOON, || {
        (home.harness_starts().len() == 1).then_some(())
    });
}

#[test]
fn when_rex_runs_the_call_twice_the_second_launcher_exits() {
    let (home, thread) = setup();
    home.rex_fault(
        "twice",
        json!({"method": "session.create", "action": "twice"}),
    );

    home.drive(&["start", &thread.id]).expect_ok();
    let blocks = wait_for("two terminals", SOON, || {
        let blocks = home.rex_blocks();
        (blocks.len() == 2).then_some(blocks)
    });
    let refused = wait_for("the second launcher to refuse", SOON, || {
        blocks.iter().find_map(|block| {
            let output = home.rex_block_output(block["block_id"].as_str().unwrap());
            output
                .contains("another launcher claimed it first")
                .then_some(output)
        })
    });
    assert!(refused.contains("attempt 1"), "{refused}");
    wait_for("the harness to start", SOON, || {
        (home.harness_starts().len() == 1).then_some(())
    });
    assert_eq!(session_rows(&home).len(), 1);
}

#[test]
fn a_launcher_in_the_wrong_folder_claims_nothing_and_the_attempt_fails() {
    let (home, thread) = setup();
    home.rex_fault(
        "home",
        json!({"method": "session.create", "action": "wrong_cwd"}),
    );

    let driver = home.drive_in_background(&["start", &thread.id]);
    let block = wait_for("the terminal", SOON, || {
        home.rex_blocks().into_iter().next()
    });
    let output = wait_for("the launcher to refuse", SOON, || {
        let output = home.rex_block_output(block["block_id"].as_str().unwrap());
        output.contains("claimed nothing").then_some(output)
    });
    assert!(output.contains("not in the thread's folder"), "{output}");

    // Nothing claims the attempt, so it fails at its deadline.
    home.advance_clock(Duration::from_secs(61));
    let run = finish(driver);
    run.expect_code(1);
    assert!(run.stderr.contains("deadline"), "{}", run.stderr);
    assert_eq!(session_rows(&home)[0]["state"], "failed");
    assert!(home.harness_starts().is_empty());
    assert_eq!(
        kinds(&home)
            .iter()
            .filter(|kind| *kind == "launch_failed")
            .count(),
        1
    );
}

/// Runs `kk launch` by hand, in `dir`, with `REX_BLOCK` set or not.
fn launch_by_hand(home: &Home, dir: &Path, thread: &Thread, block: Option<&str>) -> Run {
    let mut command = home.command(KK_TEST);
    command.args(["launch", &thread.id, "1"]).current_dir(dir);
    if let Some(block) = block {
        command.env("REX_BLOCK", block);
    }
    Run::of(command)
}

/// Plans attempt 1 of `thread` with a deadline `ms` from now, as
/// `kk-test drive start` would, without asking Rex for a terminal.
fn plan(home: &Home, thread: &Thread, ms: i64) {
    let deadline = home.now_ms() + ms;
    home.write_db(|tx| {
        tx.execute(
            "INSERT INTO sessions (session_id, thread_id, attempt, reason, state, deadline, created_at)
             VALUES (?1, ?2, 1, 'new', 'planned', ?3, ?4)",
            rusqlite::params![kiki::store::new_id(), thread.id, deadline, deadline - ms],
        )
        .unwrap();
    });
}

#[test]
fn a_launcher_outside_a_terminal_or_after_the_deadline_claims_nothing() {
    let (home, thread) = setup();
    plan(&home, &thread, 60_000);

    // Not a terminal kiki asked for, or in the wrong folder.
    let run = launch_by_hand(&home, &thread.workspace, &thread, None);
    run.expect_code(4);
    assert!(run.stderr.contains("claimed nothing"), "{}", run.stderr);
    let run = launch_by_hand(&home, home.path(), &thread, Some("block:9"));
    run.expect_code(4);
    assert!(run.stderr.contains("thread's folder"), "{}", run.stderr);

    // Past the deadline, even the right terminal in the right folder
    // claims nothing.
    home.advance_clock(Duration::from_secs(60));
    let run = launch_by_hand(&home, &thread.workspace, &thread, Some("block:9"));
    run.expect_code(4);
    assert!(run.stderr.contains("deadline passed"), "{}", run.stderr);
    assert_eq!(session_rows(&home)[0]["state"], "planned");
    assert!(home.harness_starts().is_empty());

    // Catch-up ends it, once.
    home.kk(&["ls"]).expect_ok();
    assert_eq!(session_rows(&home)[0]["state"], "failed");
    let events = home.events().len();
    home.kk(&["ls"]).expect_ok();
    assert_eq!(home.events().len(), events);
}

#[test]
fn a_launcher_that_finds_the_thread_locked_until_the_deadline_gives_up() {
    let (home, thread) = setup();
    plan(&home, &thread, 60_000);
    let lock = home
        .try_lock(&format!("thread-{}.lock", thread.id))
        .unwrap();

    let mut command = home.command(KK_TEST);
    command
        .args(["launch", &thread.id, "1"])
        .current_dir(&thread.workspace)
        .env("REX_BLOCK", "block:9")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let launcher = command.spawn().unwrap();
    home.advance_clock(Duration::from_secs(61));
    let run = finish(launcher);
    run.expect_code(6);
    assert!(run.stderr.contains("stayed busy"), "{}", run.stderr);
    drop(lock);
    assert_eq!(session_rows(&home)[0]["state"], "planned");
}

#[test]
fn a_launcher_killed_before_its_claim_starts_no_harness() {
    let (home, thread) = setup();
    home.stop_at("launch.claim:before");

    let driver = home.drive_in_background(&["start", &thread.id]);
    wait_for("the launcher to die at its stop point", SOON, || {
        home.layout()
            .root
            .join("stop-at.fired")
            .exists()
            .then_some(())
    });
    home.advance_clock(Duration::from_secs(61));
    finish(driver).expect_code(1);

    home.kk(&["ls"]).expect_ok();
    assert_eq!(session_rows(&home)[0]["state"], "failed");
    let events = home.events().len();
    home.kk(&["ls"]).expect_ok();
    assert_eq!(home.events().len(), events);
    assert!(home.harness_starts().is_empty());
}

#[test]
fn a_launcher_killed_after_its_claim_starts_no_harness_and_catch_up_ends_the_row() {
    let (home, thread) = setup();
    home.stop_at("launch.claim:after");

    let out = home.drive(&["start", &thread.id]);
    out.expect_ok();
    let session = &session_rows(&home)[0];
    assert_eq!(session["state"], "claimed");
    let pid = session["pid"].as_i64().unwrap();
    wait_for("the launcher to die", SOON, || {
        (!process_exists(pid)).then_some(())
    });

    home.kk(&["ls"]).expect_ok();
    let session = &session_rows(&home)[0];
    assert_eq!(session["state"], "ended");
    assert_eq!(session["end_reason"], "crashed");
    assert!(kinds(&home).contains(&"agent_crashed".to_string()));
    let events = home.events().len();
    home.kk(&["ls"]).expect_ok();
    assert_eq!(home.events().len(), events);
    assert!(home.harness_starts().is_empty());
    assert_eq!(creates(&home), 1);
}

#[test]
fn a_missing_harness_ends_the_claimed_attempt_at_once() {
    let (home, thread) = setup();
    home.trust_codex("default");
    std::fs::remove_file(home.layout().program("codex")).unwrap();
    home.write_db(|tx| {
        tx.execute("UPDATE threads SET harness = 'codex'", [])
            .unwrap();
    });

    // The driver may see the claim or the failure first; the row's end is
    // what matters.
    let _ = home.drive(&["start", &thread.id]);
    let session = wait_for("the attempt to fail", SOON, || {
        session_rows(&home)
            .into_iter()
            .next()
            .filter(|row| row["state"] == "failed")
    });
    assert_eq!(session["end_reason"], "failed");
    let block = &home.rex_blocks()[0];
    let output = home.rex_block_output(block["block_id"].as_str().unwrap());
    assert!(output.contains("codex was not found"), "{output}");
    assert!(home.harness_starts().is_empty());
}

/// The row "An ignored unknown setting": a Rex that does not know the
/// `shell` setting accepts it silently and starts the program through a
/// shell. Kiki never takes the reply as proof that a setting worked
/// (`13-architecture/terminal-runtime.md`), so the claim in the database
/// still starts exactly one harness.
#[test]
fn a_setting_rex_ignores_changes_nothing_kiki_relies_on() {
    let (home, thread) = setup();
    home.rex_fault(
        "ignore",
        json!({"method": "session.create", "action": "ignore", "setting": "shell"}),
    );
    home.drive(&["start", &thread.id]).expect_ok();
    wait_for("the harness to start", SOON, || {
        (home.harness_starts().len() == 1).then_some(())
    });
    let ignored = read_lines(&home.layout().rex().join("ignored.jsonl"));
    assert_eq!(
        ignored,
        [json!({"method": "session.create", "setting": "shell"})]
    );
    let rows = session_rows(&home);
    assert_eq!(rows.len(), 1);
    assert_claimed(&rows[0]["state"]);
    assert_eq!(home.rex_blocks().len(), 1);
}
