//! The handoff at a usage limit, end to end: the usage-limit rows of the
//! "Accounts" table in `docs/reference/book/14-testing.md`. When a turn
//! ends at a usage limit and `[accounts] handoff = "auto"`, kiki restarts
//! the agent under another signed-in account with no limit mark, on the
//! same conversation
//! (`docs/reference/book/13-architecture/harness-adapter.md#at-a-usage-limit`).
//!
//! The scripted harness ends its first turn with the usage-limit error.
//! `kk-test drive wakes` runs the watcher's wake step once.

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

/// A thread `login` on the account `second`, whose first turn ends at a
/// usage limit. Both listed accounts are signed in.
fn world(handoff: &str) -> World {
    let home = Home::new();
    home.write_config(&format!(
        "[harness.claude-code]\naccounts = [\"default\", \"second\"]\n\n\
         [accounts]\nhandoff = \"{handoff}\"\n\n[update]\nquiet_period = \"0s\"\n"
    ));
    let repo = std::fs::canonicalize(home.repo("app")).unwrap();
    let repo_id = home.register(&repo);
    std::fs::create_dir_all(home.state_dir().join("accounts/claude-code/second")).unwrap();
    let thread = home.add_thread(&repo, &repo_id, "login");
    World { home, repo, thread }
}

impl World {
    /// Starts the agent on `second`. Its turn ends at the usage limit, and
    /// then it idles. A later run of the harness only idles.
    fn start_and_hit_the_limit(&self) {
        self.home.harness_script(
            &self.thread.id,
            json!({"steps": [
                {"do": "prompt", "text": "Write the page"},
                {"do": "stop_failure", "error": "rate_limit", "message": "You have hit your limit"},
            ], "then": "idle"}),
        );
        self.home
            .drive(&["start", &self.thread.id, "new", "second"])
            .expect_ok();
        self.hook_done("StopFailure", 1);
        self.home
            .harness_script(&self.thread.id, json!({"steps": [], "then": "idle"}));
    }

    fn hook_done(&self, event: &str, count: usize) -> Value {
        wait_for(&format!("{event} hook number {count}"), SOON, || {
            self.home
                .harness_log()
                .into_iter()
                .filter(|entry| entry["kind"] == "hook" && entry["event"] == event)
                .nth(count - 1)
        })
    }

    fn wakes(&self) -> support::Run {
        self.home.drive(&["wakes"])
    }

    fn running(&self) -> Vec<Value> {
        self.home.rows(
            "SELECT account, harness_session_id, reason, state FROM sessions
             WHERE state IN ('planned', 'running') ORDER BY attempt",
        )
    }

    fn details(&self, kind: &str) -> Vec<Value> {
        self.home
            .events_of(kind)
            .iter()
            .map(|event| serde_json::from_str(event["detail"].as_str().unwrap()).unwrap())
            .collect()
    }

    fn marks(&self) -> Vec<String> {
        self.home
            .rows("SELECT account FROM account_limits ORDER BY account")
            .iter()
            .map(|row| row["account"].as_str().unwrap().to_string())
            .collect()
    }
}

#[test]
fn a_usage_limit_hands_the_thread_to_another_account_on_the_same_conversation() {
    let w = world("auto");
    w.start_and_hit_the_limit();
    let conversation = w.running()[0]["harness_session_id"].clone();
    assert_eq!(w.marks(), ["second"]);
    let row = w.home.rows("SELECT turn, stop_error FROM sessions");
    assert_eq!(
        (row[0]["turn"].clone(), row[0]["stop_error"].clone()),
        (json!("blocked"), json!("rate_limit"))
    );
    // Kiki moves the thread, so the limit is not loud news.
    assert!(w.home.events_of("usage_limit").is_empty());
    let wake = w.home.rows("SELECT * FROM wakes");
    assert_eq!(wake.len(), 1);
    assert_eq!(
        (wake[0]["account"].clone(), wake[0]["route"].clone()),
        (json!("default"), json!("restart"))
    );

    w.wakes().expect_ok();
    let prompt = w.hook_done("UserPromptSubmit", 2);
    assert!(
        prompt["payload"]["prompt"]
            .as_str()
            .unwrap()
            .contains("now runs under the account default"),
        "{prompt}"
    );
    let running = w.running();
    assert_eq!(running.len(), 1, "{running:?}");
    assert_eq!(running[0]["account"], "default");
    assert_eq!(running[0]["reason"], "handoff");
    assert_eq!(running[0]["harness_session_id"], conversation);
    let thread = w
        .home
        .rows("SELECT account FROM threads WHERE slug = 'login'");
    assert_eq!(thread[0]["account"], "default");
    let handed = w.details("handed_off");
    assert_eq!(handed.len(), 1);
    assert_eq!(
        (handed[0]["from"].clone(), handed[0]["to"].clone()),
        (json!("second"), json!("default"))
    );
    assert_eq!(w.home.events_of("handed_off")[0]["level"], "soft");
    wait_for("the wake to be delivered", SOON, || {
        let rows = w.home.rows("SELECT state FROM wakes");
        (rows[0]["state"] == "delivered").then_some(())
    });
    // The new harness runs under its own account's folder.
    // `default` is Claude Code's own folder, so the variable is gone.
    let starts = w.home.harness_starts();
    assert_eq!(starts.len(), 2);
    let second = w.home.state_dir().join("accounts/claude-code/second");
    assert_eq!(
        starts[0]["env"]["CLAUDE_CONFIG_DIR"],
        second.to_str().unwrap()
    );
    assert_eq!(starts[1]["env"]["CLAUDE_CONFIG_DIR"], Value::Null);

    // Nothing more happens on the next pass.
    w.wakes().expect_ok();
    assert_eq!(w.home.harness_starts().len(), 2);
}

#[test]
fn with_handoff_offer_nothing_is_ended_and_the_event_names_the_restart() {
    let w = world("offer");
    w.start_and_hit_the_limit();
    w.wakes().expect_ok();
    assert_eq!(w.home.harness_starts().len(), 1);
    assert!(w.home.rows("SELECT * FROM wakes").is_empty());
    let limited = w.details("usage_limit");
    assert_eq!(limited.len(), 1);
    assert_eq!(limited[0]["moved"], false);
    let next = limited[0]["next"].to_string();
    assert!(
        next.contains("kk restart login --account default"),
        "{next}"
    );
    assert_eq!(w.running().len(), 1);
}

#[test]
fn with_every_account_marked_nothing_is_ended_and_the_event_comes_once() {
    let w = world("auto");
    let now = w.home.now_ms();
    w.home.write_db(|tx| {
        tx.execute(
            "INSERT INTO account_limits (harness, account, seen_at, until)
             VALUES ('claude-code', 'default', ?1, ?2)",
            rusqlite::params![now, now + 3_600_000],
        )
        .unwrap();
    });
    w.start_and_hit_the_limit();
    w.wakes().expect_ok();
    assert_eq!(w.home.harness_starts().len(), 1);
    assert!(w.home.rows("SELECT * FROM wakes").is_empty());
    assert_eq!(w.home.events_of("usage_limit").len(), 1);
    assert_eq!(w.marks(), ["default", "second"]);
    // A second report of the same cut-off turn changes nothing.
    w.home.kk_in(&w.repo, &["ls"]).expect_ok();
    assert_eq!(w.home.events_of("usage_limit").len(), 1);
}

#[test]
fn a_crash_between_ending_the_old_harness_and_starting_the_new_one_leaves_one_on_the_new_account() {
    let w = world("auto");
    w.start_and_hit_the_limit();
    let conversation = w.running()[0]["harness_session_id"].clone();
    w.home.stop_at("restart.end_old_agent:after");
    let killed = w.wakes();
    assert_eq!(killed.signal, Some(libc::SIGKILL), "{killed:?}");
    std::fs::remove_file(w.home.layout().stop_at()).ok();
    assert!(w.running().is_empty(), "{:?}", w.running());

    // Once the restart's 60 seconds pass, catch-up undoes it and the old
    // harness stays ended. The wake waits again, and the watcher's next
    // pass starts the handoff once more.
    w.home.advance_clock(Duration::from_secs(61));
    w.home.kk_in(&w.repo, &["ls"]).expect_ok();
    assert_eq!(
        w.home.rows("SELECT state FROM wakes")[0]["state"],
        "waiting"
    );
    w.wakes().expect_ok();
    w.hook_done("SessionStart", 2);
    let running = w.running();
    assert_eq!(running.len(), 1, "{running:?}");
    assert_eq!(running[0]["account"], "default");
    assert_eq!(running[0]["harness_session_id"], conversation);
    assert_eq!(w.home.harness_starts().len(), 2);
}
