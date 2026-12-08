//! Wakes, end to end: the wake half of "Notes and wakes" in
//! `docs/reference/book/14-testing.md`. A wake starts a turn in an agent
//! that is not working, by its harness's own route or by restarting it
//! (`docs/reference/book/13-architecture/harness-adapter.md#starting-a-turn`).
//!
//! The real `kk launch` starts the scripted harness, which runs the real
//! hooks. Both routes come from the harnesses' documentation and are not
//! proven against the real programs yet, so the scripted harness follows
//! the book: an `asyncRewake` hook that exits with 2 starts a turn with no
//! prompt event, and `codex queue` leaves a prompt in the session's inbox.
//! `kk-test drive wakes` runs the watcher's wake step once, so each test
//! moves the fake clock between passes instead of sleeping.

mod support;

use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Value, json};
use support::{Home, Thread, wait_for};

const SOON: Duration = Duration::from_secs(10);

struct World {
    home: Home,
    repo: PathBuf,
    thread: Thread,
}

/// A repo `app` with the thread `login` for `harness`, whose folder
/// counts as quiet at once. No agent runs yet.
fn world(harness: &str) -> World {
    let home = Home::new();
    let repo = std::fs::canonicalize(home.repo("app")).unwrap();
    let repo_id = home.register(&repo);
    let thread = home.add_thread(&repo, &repo_id, "login");
    home.write_db(|tx| {
        tx.execute(
            "UPDATE threads SET harness = ?1 WHERE thread_id = ?2",
            [harness, thread.id.as_str()],
        )
        .unwrap();
    });
    home.write_config("[update]\nquiet_period = \"0s\"\n");
    World { home, repo, thread }
}

impl World {
    /// Starts the agent with `steps`, then idle, and waits until it
    /// reported in.
    fn start(&self, steps: Value) {
        self.home
            .harness_script(&self.thread.id, json!({"steps": steps, "then": "idle"}));
        self.home.drive(&["start", &self.thread.id]).expect_ok();
        self.hook_done("SessionStart", 1);
    }

    /// Waits until the harness ran its `count`th hook for `event`, and
    /// returns that log entry. The harness logs a hook after it ended.
    fn hook_done(&self, event: &str, count: usize) -> Value {
        wait_for(&format!("{event} hook number {count}"), SOON, || {
            self.home
                .harness_log()
                .into_iter()
                .filter(|entry| entry["kind"] == "hook" && entry["event"] == event)
                .nth(count - 1)
        })
    }

    /// Log entries of one kind, oldest first.
    fn logged(&self, kind: &str) -> Vec<Value> {
        self.home
            .harness_log()
            .into_iter()
            .filter(|entry| entry["kind"] == kind)
            .collect()
    }

    /// The newest session row.
    fn session(&self) -> Value {
        self.home
            .rows("SELECT * FROM sessions ORDER BY attempt DESC")
            .remove(0)
    }

    /// Waits until the newest run's waiting `Stop` hook has named itself.
    fn waiter_runs(&self) {
        let session_id = self.session()["session_id"].as_str().unwrap().to_string();
        wait_for("the waiting hook", SOON, || {
            self.home.meta(&format!("wait.{session_id}")).map(|_| ())
        });
    }

    fn prompt(&self, text: &str) -> String {
        let run = self
            .home
            .kk_in(&self.repo, &["prompt", "login", "-m", text, "--json"]);
        run.expect_ok();
        run.json()["message_id"].as_str().unwrap().to_string()
    }

    /// One pass of the watcher's wake step.
    fn wakes(&self) {
        let run = self.home.drive(&["wakes"]);
        run.expect_ok();
        assert_eq!(run.json()["warnings"], json!([]), "{}", run.stdout);
    }

    fn wake(&self) -> Value {
        let rows = self.home.rows("SELECT * FROM wakes ORDER BY created_at");
        assert_eq!(rows.len(), 1, "{rows:?}");
        rows[0].clone()
    }

    fn wait_for_wake(&self, state: &str) -> Value {
        wait_for(&format!("the wake to be {state}"), SOON, || {
            let wake = self.wake();
            (wake["state"] == state).then_some(wake)
        })
    }

    /// The details of each event of one kind.
    fn details(&self, kind: &str) -> Vec<Value> {
        self.home
            .events_of(kind)
            .iter()
            .map(|event| serde_json::from_str(event["detail"].as_str().unwrap()).unwrap())
            .collect()
    }

    fn fault(&self, name: &str) {
        let dir = self.home.layout().harness().join("faults");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name), "").unwrap();
    }

    /// Kiki never typed into a terminal: no request to the fake Rex server
    /// writes to one.
    fn nothing_typed(&self) {
        let requests = self.home.rex_requests();
        assert!(
            !requests.iter().any(|request| {
                let method = request["method"].as_str().unwrap_or_default();
                method == "block.event" || method.ends_with(".write") || method.contains("input")
            }),
            "{requests:?}"
        );
    }
}

#[test]
fn claude_codes_waiting_stop_hook_wakes_the_agent_and_marks_it_working_first() {
    let w = world("claude-code");
    w.start(json!([
        {"do": "prompt", "text": "Write the page"},
        {"do": "stop", "message": "Wrote the page"},
        {"do": "prompt"},
        {"do": "wait_file", "path": w.home.path().join("hold")},
        {"do": "stop", "message": "Added the test"},
    ]));
    w.hook_done("Stop", 1);
    w.waiter_runs();
    let id = w.prompt("Also add a test");
    assert_eq!(w.wake()["state"], "waiting");

    w.wakes();
    // The waiting hook took the message, marked the agent `working`, and
    // exited with 2. The woken turn holds before its first hook, so this
    // is the state between the hand-over and the next hook.
    let woken = wait_for("the woken turn", SOON, || {
        w.logged("woken").into_iter().next()
    });
    assert_eq!(
        woken["text"],
        format!("[kiki message {id}] Also add a test")
    );
    assert_eq!(w.session()["turn"], "working");
    let row = w.home.kk_in(&w.repo, &["ls", "--json"]).json();
    assert_eq!(row["repos"][0]["threads"][0]["agent"], "working", "{row}");
    let wake = w.wake();
    assert_eq!(
        (
            wake["state"].clone(),
            wake["route"].clone(),
            wake["attempts"].clone()
        ),
        (json!("sent"), json!("harness"), json!(1))
    );
    let handed = w.details("wake_handed");
    assert_eq!(handed.len(), 1);
    assert_eq!(handed[0]["session_id"], w.session()["session_id"]);

    // The turn's next hook shows that the message arrived.
    std::fs::write(w.home.path().join("hold"), "").unwrap();
    w.hook_done("Stop", 2);
    let wake = w.wait_for_wake("delivered");
    assert_eq!(wake["attempts"], 1);
    let delivered = w.details("wake_delivered");
    assert_eq!(delivered.len(), 1);
    assert_eq!(delivered[0]["seen_in"], "turn");
    let note = w
        .home
        .rows(&format!("SELECT * FROM notes WHERE note_id = '{id}'"));
    assert!(note[0]["given_at"].is_i64() && note[0]["seen_at"].is_i64());
    let status = w.home.kk_in(&w.repo, &["status", "login", "--json"]).json();
    assert_eq!(status["messages_waiting"], 0, "{status}");

    // A second pass sends nothing.
    w.wakes();
    assert_eq!(w.details("wake_sent").len(), 1);
    w.nothing_typed();
}

#[test]
fn codex_is_woken_by_codex_queue_under_its_accounts_folder() {
    let w = world("codex");
    w.start(json!([
        {"do": "prompt", "text": "Write the page"},
        {"do": "stop", "message": "Wrote the page"},
    ]));
    w.hook_done("Stop", 1);
    let id = w.prompt("Also add a test");
    w.wakes();

    // The queued message arrives as a prompt that carries its id.
    let prompt = w.hook_done("UserPromptSubmit", 2);
    assert_eq!(
        prompt["payload"]["prompt"],
        format!("[kiki message {id}] Also add a test")
    );
    let wake = w.wait_for_wake("delivered");
    assert_eq!(wake["route"], "harness");
    assert_eq!(w.details("wake_delivered")[0]["seen_in"], "prompt");
    let queued = w.logged("queue");
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0]["thread"], w.session()["harness_session_id"]);
    // The call gets the account's folder, as the run it wakes does.
    let folder = w.home.state_dir().join("accounts/codex/default");
    assert_eq!(queued[0]["account"], folder.to_str().unwrap());
    w.nothing_typed();
}

#[test]
fn a_lost_codex_wake_is_tried_three_times_then_the_harness_restarts_with_it() {
    let w = world("codex");
    w.start(json!([
        {"do": "prompt", "text": "Write the page"},
        {"do": "stop", "message": "Wrote the page"},
    ]));
    w.hook_done("Stop", 1);
    let conversation = w.session()["harness_session_id"].clone();
    let id = w.prompt("Also add a test");

    // Each try says it worked and loses the message. Nothing happens
    // before [wake] timeout, 60 seconds.
    for attempt in 1..=3 {
        w.fault("queue-drop");
        w.wakes();
        assert_eq!(w.logged("queue").len(), attempt);
        assert_eq!(w.wake()["attempts"], attempt);
        w.home.advance_clock(Duration::from_secs(59));
        w.wakes();
        assert_eq!(w.logged("queue").len(), attempt);
        w.home.advance_clock(Duration::from_secs(1));
    }

    // Then a restart that resumes the same conversation with the message.
    w.wakes();
    let starts = w.home.harness_starts();
    assert_eq!(starts.len(), 2);
    assert_eq!(starts[1]["resumed"], true);
    let args: Vec<&str> = starts[1]["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|arg| arg.as_str().unwrap())
        .collect();
    assert!(args.contains(&conversation.as_str().unwrap()), "{args:?}");
    assert!(
        args.contains(&format!("[kiki message {id}] Also add a test").as_str()),
        "{args:?}"
    );
    let wake = w.wait_for_wake("delivered");
    assert_eq!(
        (wake["route"].clone(), wake["attempts"].clone()),
        (json!("restart"), json!(4))
    );
    assert_eq!(
        w.details("wake_route_failed")[0]["why"],
        "no new turn after 3 tries"
    );
    let live = w
        .home
        .rows("SELECT reason, resume_wake FROM sessions WHERE state = 'running'");
    assert_eq!(live.len(), 1);
    assert_eq!(live[0]["reason"], "wake");
    assert_eq!(live[0]["resume_wake"], wake["wake_id"]);
    assert_eq!(w.logged("queue").len(), 3);
    w.nothing_typed();
}

#[test]
fn a_lost_claude_code_wake_goes_to_the_restart_because_its_waiting_hook_is_gone() {
    let w = world("claude-code");
    w.start(json!([
        {"do": "prompt", "text": "Write the page"},
        {"do": "stop", "message": "Wrote the page"},
    ]));
    w.hook_done("Stop", 1);
    w.waiter_runs();
    let id = w.prompt("Also add a test");
    w.fault("drop-wake");
    w.wakes();
    let dropped = wait_for("the lost wake", SOON, || {
        w.logged("wake_hook").into_iter().next()
    });
    assert_eq!(dropped["copies"], 0);

    w.home.advance_clock(Duration::from_secs(60));
    w.wakes();
    let wake = w.wait_for_wake("delivered");
    assert_eq!(
        (wake["route"].clone(), wake["attempts"].clone()),
        (json!("restart"), json!(2))
    );
    assert_eq!(
        w.details("wake_route_failed")[0]["why"],
        "no waiting Stop hook runs"
    );
    let starts = w.home.harness_starts();
    assert_eq!(starts.len(), 2);
    assert!(
        starts[1]["args"]
            .as_array()
            .unwrap()
            .contains(&json!(format!("[kiki message {id}] Also add a test")))
    );
    w.nothing_typed();
}

#[test]
fn a_wake_that_arrives_twice_is_handled_once_and_shows_its_id_both_times() {
    let w = world("claude-code");
    w.start(json!([
        {"do": "prompt", "text": "Write the page"},
        {"do": "stop", "message": "Wrote the page"},
    ]));
    w.hook_done("Stop", 1);
    w.waiter_runs();
    let id = w.prompt("Also add a test");
    w.fault("double-wake");
    w.wakes();

    // Two woken turns, each ending with a `Stop`.
    w.hook_done("Stop", 3);
    let woken = w.logged("woken");
    assert_eq!(woken.len(), 2);
    for turn in &woken {
        assert_eq!(turn["text"], format!("[kiki message {id}] Also add a test"));
    }
    w.wait_for_wake("delivered");
    assert_eq!(w.details("wake_delivered").len(), 1);

    // Nothing is sent again.
    w.home.advance_clock(Duration::from_secs(120));
    w.wakes();
    assert_eq!(w.details("wake_sent").len(), 1);
    assert_eq!(w.home.harness_starts().len(), 1);
    w.nothing_typed();
}

#[test]
fn a_restart_waits_while_rex_app_shows_the_terminal_then_goes_ahead() {
    let w = world("claude-code");
    // No turn yet, so no waiting `Stop` hook: the restart is the route.
    w.start(json!([]));
    let id = w.prompt("Start with the login page");
    let block = w.session()["rex_block"].as_str().unwrap().to_string();
    std::fs::write(
        w.home.layout().rex().join("shown.json"),
        json!([block]).to_string(),
    )
    .unwrap();

    w.wakes();
    let wake = w.wake();
    assert_eq!(
        (wake["state"].clone(), wake["route"].clone()),
        (json!("waiting"), json!("restart"))
    );
    assert_eq!(wake["restart_ok"], w.home.now_ms() + 600_000);
    w.home.advance_clock(Duration::from_secs(9 * 60));
    w.wakes();
    assert_eq!(w.home.harness_starts().len(), 1);
    assert_eq!(w.wake()["state"], "waiting");

    w.home.advance_clock(Duration::from_secs(60));
    w.wakes();
    assert_eq!(w.home.harness_starts().len(), 2);
    w.wait_for_wake("delivered");
    let prompt = w.hook_done("UserPromptSubmit", 1);
    assert_eq!(
        prompt["payload"]["prompt"],
        format!("[kiki message {id}] Start with the login page")
    );
    w.nothing_typed();
}

#[test]
fn a_restart_that_fails_gives_up_loudly_and_kk_status_shows_it() {
    let w = world("claude-code");
    w.start(json!([]));
    w.prompt("Start with the login page");
    w.home.rex_fault(
        "new-window",
        json!({"method": "session.new_window", "action": "fail"}),
    );
    w.home.rex_fault(
        "create",
        json!({"method": "session.create", "action": "fail"}),
    );
    w.wakes();
    let wake = w.wake();
    assert_eq!(wake["state"], "gave_up");
    let failed = w.home.events_of("delivery_failed");
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0]["level"], "loud");
    let status = w.home.kk_in(&w.repo, &["status", "login", "--json"]).json();
    let kinds: Vec<&str> = status["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event["kind"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"delivery_failed"), "{status}");
    // The message still waits, for the next start of the agent.
    assert_eq!(status["messages_waiting"], 1, "{status}");
    w.nothing_typed();
}

/// A repo `app` with `auth` on trunk, which finished A1, and its child
/// `tests` on A1, whose agent finished a turn and waits. Then `auth`
/// finishes A2, which changes the same line of `a1.txt` as `tests`, so
/// the next update of `tests` leaves a conflict.
fn conflicted(mode: &str) -> (Home, Thread) {
    let home = Home::new();
    let repo = std::fs::canonicalize(home.repo("app")).unwrap();
    let repo_id = home.register(&repo);
    let auth = home.add_thread(&repo, &repo_id, "auth");
    let a1 = home.finish(&auth, "a1.txt", "A1");
    let tests = home.add_child(&repo, &repo_id, "tests", &auth, &a1);
    home.write_db(|tx| {
        tx.execute(
            "UPDATE threads SET mode = ?1 WHERE thread_id = ?2",
            [mode, tests.id.as_str()],
        )
        .unwrap();
    });
    home.write_config("[update]\nquiet_period = \"0s\"\n");
    std::fs::write(tests.workspace.join("a1.txt"), "tests' line\n").unwrap();
    home.jj(&tests.workspace, &["commit", "-m", "B1"]);
    home.harness_script(
        &tests.id,
        json!({"steps": [
            {"do": "prompt", "text": "Write the tests"},
            {"do": "stop", "message": "Wrote the tests"},
        ], "then": "idle"}),
    );
    home.drive(&["start", &tests.id]).expect_ok();
    wait_for("the first turn to end", SOON, || {
        home.harness_log()
            .into_iter()
            .find(|entry| entry["kind"] == "hook" && entry["event"] == "Stop")
    });
    std::fs::write(auth.workspace.join("a1.txt"), "auth's line\n").unwrap();
    home.jj(&auth.workspace, &["commit", "-m", "A2"]);
    (home, tests)
}

/// One pass of the watcher: a catch-up, which notices the new base, then
/// its steps for updates at an idle moment and for wakes.
fn watcher_pass(home: &Home) {
    home.kk(&["ls"]).expect_ok();
    for step in ["due-all", "wakes"] {
        let run = home.drive(&[step]);
        run.expect_ok();
        assert_eq!(run.json()["warnings"], json!([]), "{}", run.stdout);
    }
}

#[test]
fn an_idle_update_with_conflicts_wakes_an_autonomous_agent_once() {
    let (home, tests) = conflicted("autonomous");
    let session_id = home.rows("SELECT session_id FROM sessions")[0]["session_id"]
        .as_str()
        .unwrap()
        .to_string();
    wait_for("the waiting hook", SOON, || {
        home.meta(&format!("wait.{session_id}")).map(|_| ())
    });
    watcher_pass(&home);
    watcher_pass(&home);

    let wakes = home.rows("SELECT * FROM wakes");
    assert_eq!(wakes.len(), 1, "{wakes:?}");
    let woken = wait_for("the woken turn", SOON, || {
        home.harness_log()
            .into_iter()
            .find(|entry| entry["kind"] == "woken")
    });
    let text = woken["text"].as_str().unwrap();
    assert!(text.contains("Conflicts: a1.txt."), "{text}");
    let notes = home.rows(&format!(
        "SELECT kind, wake_id FROM notes WHERE thread_id = '{}'",
        tests.id
    ));
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0]["wake_id"], wakes[0]["wake_id"]);
    assert_eq!(home.events_of("conflicted").len(), 1);
}

#[test]
fn an_idle_update_with_conflicts_leaves_a_guarded_agent_asleep_and_tells_the_owner() {
    let (home, _tests) = conflicted("guarded");
    watcher_pass(&home);
    watcher_pass(&home);
    assert!(home.rows("SELECT * FROM wakes").is_empty());
    let conflicted = home.events_of("conflicted");
    assert_eq!(conflicted.len(), 1);
    assert_eq!(conflicted[0]["level"], "loud");
    assert!(
        !home
            .harness_log()
            .iter()
            .any(|entry| entry["kind"] == "woken")
    );
}
