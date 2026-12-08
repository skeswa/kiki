//! Helpers that agents make, `kk wait`, and `kk prompt`: Stage 3, step 2
//! of `docs/reference/book/15-build-sequencing.md`. The rules are in
//! `docs/reference/book/04-authority.md#what-an-agent-may-do`,
//! `docs/reference/book/09-commands.md#kk-wait`, and `#kk-prompt`.
//!
//! Each test runs the real `kk` with real jj in a scratch repo. An agent
//! is either the scripted harness, started by `kk new`, or a stand-in
//! whose hooks the test sends ([`Home::live_agent`]). A `kk` run "as an
//! agent" gets `KIKI_THREAD`, as `kk launch` sets it. Time limits use the
//! fake clock, so no test sleeps.

use crate::support;

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};
use support::{Home, LiveAgent, Run};

/// A registered repo `app` in a fresh home.
struct World {
    home: Home,
    repo: PathBuf,
    repo_id: String,
}

fn world() -> World {
    let home = Home::new();
    let repo = std::fs::canonicalize(home.repo("app")).unwrap();
    let repo_id = home.register(&repo);
    World {
        home,
        repo,
        repo_id,
    }
}

impl World {
    fn kk(&self, args: &[&str]) -> Run {
        self.home.kk_in(&self.repo, args)
    }

    /// Runs `kk` in `dir` as the agent of `thread_id`.
    fn kk_as(&self, thread_id: &str, dir: &Path, args: &[&str]) -> Run {
        self.home.kk_env(dir, args, &[("KIKI_THREAD", thread_id)])
    }

    fn row(&self, slug: &str) -> Value {
        self.home
            .rows(&format!(
                "SELECT * FROM threads WHERE slug = '{slug}' ORDER BY created_at DESC"
            ))
            .into_iter()
            .next()
            .unwrap_or_else(|| panic!("no thread {slug}"))
    }

    fn id(&self, slug: &str) -> String {
        self.row(slug)["thread_id"].as_str().unwrap().to_string()
    }

    fn folder(&self, slug: &str) -> PathBuf {
        PathBuf::from(self.row(slug)["workspace_path"].as_str().unwrap())
    }

    fn trunk(&self) -> String {
        self.home
            .jj(
                &self.repo,
                &["log", "--no-graph", "-r", "main", "-T", "commit_id"],
            )
            .trim()
            .to_string()
    }

    fn set(&self, sql: &str) {
        self.home.write_db(|tx| tx.execute_batch(sql).unwrap());
    }

    /// Sends a prompt, then ends the turn, as a harness does.
    fn turn(&self, agent: &LiveAgent, message: &str) {
        self.home
            .agent_hook(agent, "UserPromptSubmit", json!({"prompt": "go"}))
            .expect_ok();
        self.home
            .agent_hook(
                agent,
                "Stop",
                json!({
                    "stop_hook_active": false,
                    "last_assistant_message": message,
                    "background_tasks": [],
                }),
            )
            .expect_ok();
    }

    /// Starts `kk wait` with `args` in the background, as `agent` if one
    /// is named, and returns once it waits on the fake clock.
    fn wait_in_background(&self, agent: Option<&str>, args: &[&str]) -> (support::Background, i64) {
        let mut words = vec!["wait"];
        words.extend_from_slice(args);
        let extra: Vec<(&str, &str)> = agent.map(|id| ("KIKI_THREAD", id)).into_iter().collect();
        let mut waiting = self.home.spawn_kk_env(&self.repo, &words, &extra);
        let pid = waiting.id();
        let until = waiting.wait_for("kk wait to start waiting", || {
            self.home
                .waits()
                .into_iter()
                .find(|wait| wait["pid"] == pid && wait["why"] == "kk_wait")
                .and_then(|wait| wait["until"].as_i64())
        });
        (waiting, until)
    }
}

fn reason(run: &Run) -> Value {
    run.json()["error"]["reason"].clone()
}

// Helpers made by agents.

#[test]
fn an_agent_reaches_the_helpers_of_its_helpers_but_never_up_across_or_onto_trunk() {
    let w = world();
    w.kk(&["new", "auth"]).expect_ok();
    w.kk(&["new", "billing"]).expect_ok();
    let auth = w.id("auth");
    let at_auth = w.folder("auth");

    // The agent's new thread sits on its own thread by default, and
    // names its maker.
    let made = w.kk_as(&auth, &at_auth, &["new", "auth-tests", "--json"]);
    made.expect_ok();
    assert_eq!(made.json()["created_by"], json!(auth));
    assert_eq!(made.json()["parent"], json!(auth));
    let tests = w.id("auth-tests");
    let at_tests = w.folder("auth-tests");
    let made = w.kk_as(&tests, &at_tests, &["new", "auth-fixtures", "--json"]);
    made.expect_ok();
    assert_eq!(made.json()["created_by"], json!(tests));
    // The owner's threads say so.
    let listed = w.kk(&["ls", "--json"]);
    let threads = listed.json()["repos"][0]["threads"].clone();
    let by_name = |name: &str| {
        threads
            .as_array()
            .unwrap()
            .iter()
            .find(|thread| thread["name"] == name)
            .unwrap()
            .clone()
    };
    assert_eq!(by_name("auth")["created_by"], "owner");
    assert_eq!(by_name("auth-fixtures")["created_by"], json!(tests));

    // `auth` reaches both levels below it; `auth-tests` only its own.
    for (who, at, target) in [
        (&auth, &at_auth, "auth-tests"),
        (&auth, &at_auth, "auth-fixtures"),
        (&tests, &at_tests, "auth-fixtures"),
    ] {
        w.kk_as(who, at, &["prompt", target, "-m", "Keep going"])
            .expect_ok();
    }
    let fixtures = w.id("auth-fixtures");
    let at_fixtures = w.folder("auth-fixtures");
    for (who, at, target, why) in [
        (&tests, &at_tests, "auth", "not_in_reach"),
        (&tests, &at_tests, "auth-tests", "own_thread"),
        (&fixtures, &at_fixtures, "auth-tests", "not_in_reach"),
        (&auth, &at_auth, "billing", "not_in_reach"),
    ] {
        let run = w.kk_as(who, at, &["prompt", target, "-m", "Stop", "--json"]);
        run.expect_code(3);
        assert_eq!(reason(&run), why, "{target}");
    }

    // A new thread must sit inside the agent's reach: never on trunk, and
    // never on a thread that the owner made.
    for base in ["trunk", "billing"] {
        let run = w.kk_as(&auth, &at_auth, &["new", "stray", "--base", base, "--json"]);
        run.expect_code(3);
        assert_eq!(reason(&run), "not_in_reach", "{base}");
    }
    // On a helper of its helper, it may.
    w.kk_as(&auth, &at_auth, &["new", "deep", "--base", "auth-fixtures"])
        .expect_ok();
    assert_eq!(w.row("deep")["parent_id"], json!(fixtures));
    assert_eq!(w.row("deep")["created_by"], json!(auth));
}

#[test]
fn an_agent_at_the_cap_must_wait_and_cannot_go_over_it() {
    let w = world();
    w.home.write_config("[limits]\nlive_agents = 1\n");
    w.kk(&["new", "auth"]).expect_ok();
    let auth = w.id("auth");
    let at_auth = w.folder("auth");

    let run = w.kk_as(&auth, &at_auth, &["new", "helper", "--json"]);
    run.expect_code(4);
    assert_eq!(reason(&run), "agent_cap");
    let run = w.kk_as(
        &auth,
        &at_auth,
        &["new", "helper", "--over-limit", "--json"],
    );
    run.expect_code(3);
    assert_eq!(reason(&run), "owner_only");
    assert!(
        w.home
            .rows("SELECT * FROM threads WHERE slug = 'helper'")
            .is_empty()
    );
}

// `kk prompt`.

#[test]
fn two_messages_for_an_idle_agent_join_one_wake_each_with_its_own_id() {
    let w = world();
    w.kk(&["new", "auth"]).expect_ok();
    let auth = w.id("auth");

    let first = w.kk(&["prompt", "auth", "-m", "go"]);
    first.expect_ok();
    assert_eq!(first.stdout.trim(), "message m-1 saved for auth");
    let second = w.kk(&["prompt", "auth", "-m", "go", "--json"]);
    second.expect_ok();
    assert_eq!(second.json()["message_id"], "m-2");
    assert_eq!(second.json()["agent"], "idle");

    // Two equal texts are two messages, in one waiting wake.
    let notes = w.home.rows(&format!(
        "SELECT note_id, text, wake_id FROM notes WHERE thread_id = '{auth}' AND kind = 'prompt'
         ORDER BY note_id"
    ));
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[0]["text"], "go");
    assert_eq!(notes[0]["wake_id"], notes[1]["wake_id"]);
    let wakes = w
        .home
        .rows(&format!("SELECT * FROM wakes WHERE thread_id = '{auth}'"));
    assert_eq!(wakes.len(), 1);
    assert_eq!(wakes[0]["state"], "waiting");
    assert_eq!(json!(wakes[0]["wake_id"]), notes[0]["wake_id"]);

    let saved = w.home.events_of("message_saved");
    assert_eq!(saved.len(), 2);
    assert!(saved.iter().all(|event| event["actor"] == "owner"));

    // A message that comes while a wake is on its way waits for a new
    // one, as `schema.md#wakes` says.
    w.set("UPDATE wakes SET state = 'sent'");
    let third = w.kk(&["prompt", "auth", "-m", "and more", "--json"]);
    third.expect_ok();
    assert_eq!(third.json()["wake_id"], Value::Null);

    // Kiki never typed into a terminal.
    w.home.assert_nothing_typed();
}

/// One selector names several threads for every command that takes
/// them: `auth::`, `children`, or a state word (D-0038,
/// `09-commands.md#naming-several-threads`).
#[test]
fn a_selector_names_a_family_the_children_or_every_thread_in_a_state() {
    let w = world();
    w.kk(&["new", "auth"]).expect_ok();
    w.kk(&["new", "tests", "--base", "auth"]).expect_ok();
    w.kk(&["new", "docs", "--base", "tests"]).expect_ok();
    w.kk(&["new", "other"]).expect_ok();
    let names = |value: &Value, list: &str| -> Vec<String> {
        value[list]
            .as_array()
            .unwrap_or_else(|| panic!("no {list} in {value:#}"))
            .iter()
            .map(|thread| thread["name"].as_str().unwrap().to_string())
            .collect()
    };

    // A state word: no agent has had a turn, so all four are `idle`.
    let run = w.kk(&["wait", "idle", "--for", "idle", "--json"]);
    run.expect_ok();
    assert_eq!(
        names(&run.json(), "threads"),
        ["auth", "tests", "docs", "other"]
    );
    // A state that no thread is in names nobody, which is refused.
    let run = w.kk(&["prompt", "conflicted", "-m", "go", "--json"]);
    run.expect_code(4);
    assert_eq!(reason(&run), "no_match");
    // A word that is neither a thread nor a state is a mistake.
    let run = w.kk(&["prompt", "nobody::", "-m", "go", "--json"]);
    run.expect_code(2);
    assert_eq!(reason(&run), "no_thread");

    // `auth::` is auth and every thread below it, parents first.
    let run = w.kk(&["prompt", "auth::", "-m", "wrap up", "--json"]);
    run.expect_ok();
    assert_eq!(names(&run.json(), "messages"), ["auth", "tests", "docs"]);
    // `children` is the current thread's own children, one level down.
    let run = w.home.kk_in(
        &w.folder("auth"),
        &["prompt", "children", "-m", "and you", "--json"],
    );
    run.expect_ok();
    assert_eq!(names(&run.json(), "messages"), ["tests"]);

    // `kk events` takes the same words in place of a flag.
    let family = w.kk(&["events", "tests::", "--json"]);
    family.expect_ok();
    let mut threads: Vec<String> = family
        .stdout
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .map(|event| event["thread_id"].as_str().unwrap().to_string())
        .collect();
    threads.sort();
    threads.dedup();
    let mut wanted = vec![w.id("tests"), w.id("docs")];
    wanted.sort();
    assert_eq!(threads, wanted);

    // A word that names several threads cannot name one.
    for name in ["children", "stopped", "arrived"] {
        let run = w.kk(&["new", name, "--json"]);
        run.expect_code(2);
        assert_eq!(reason(&run), "reserved_name", "{name}");
    }
}

#[test]
fn kk_prompt_refuses_a_thread_that_cannot_take_a_turn() {
    let w = world();
    let stopped = w.home.add_thread(&w.repo, &w.repo_id, "stopped");
    let closed = w.home.add_thread(&w.repo, &w.repo_id, "gone");
    w.set(&format!(
        "UPDATE threads SET lifecycle = 'closed' WHERE thread_id = '{}'",
        closed.id
    ));

    let run = w.kk(&["prompt", "stopped", "-m", "go", "--json"]);
    run.expect_code(4);
    assert_eq!(reason(&run), "agent_stopped");
    assert_eq!(run.json()["error"]["next"], json!(["kk resume stopped"]));
    let run = w.kk(&["prompt", "gone", "-m", "go", "--json"]);
    run.expect_code(4);
    assert_eq!(reason(&run), "not_active");

    let live = w.home.live_agent(&stopped, "claude-code");
    w.kk(&["prompt", "nobody", "-m", "go"]).expect_code(2);
    w.kk(&["prompt", "stopped", "-m", "  "]).expect_code(2);
    w.kk(&["prompt", "stopped"]).expect_code(2);
    // A guarded agent may not prompt, even a thread it made.
    let lead = w.home.add_thread(&w.repo, &w.repo_id, "lead");
    w.set(&format!(
        "UPDATE threads SET created_by = '{}' WHERE thread_id = '{}';
         UPDATE threads SET mode = 'guarded' WHERE thread_id = '{}'",
        lead.id, stopped.id, lead.id
    ));
    let run = w.kk_as(
        &lead.id,
        &lead.workspace,
        &["prompt", "stopped", "-m", "go", "--json"],
    );
    run.expect_code(3);
    assert_eq!(reason(&run), "guarded");
    assert!(w.home.rows("SELECT * FROM notes").is_empty());
    drop(live);
}

// `kk wait`.

#[test]
fn kk_wait_returns_once_the_agent_finishes_with_its_last_message() {
    let w = world();
    w.kk(&["new", "auth", "-m", "Add a login page"]).expect_ok();
    let run = w.kk(&["wait", "auth", "--for", "finished", "--json"]);
    run.expect_ok();
    let out = run.json();
    assert_eq!(out["reached"], true);
    assert_eq!(out["waited_for"], json!(["finished"]));
    assert_eq!(out["threads"][0]["name"], "auth");
    assert_eq!(out["threads"][0]["agent"], "finished");
    assert!(out["threads"][0]["last_message"].is_string(), "{out}");

    let text = w.kk(&["wait", "auth", "--for", "active"]);
    text.expect_ok();
    assert!(
        text.stdout
            .starts_with("auth  ✓ finished  0 finished revisions"),
        "{}",
        text.stdout
    );
}

#[test]
fn a_waiting_message_keeps_a_finished_agent_from_counting_as_finished() {
    let w = world();
    let auth = w.home.add_thread(&w.repo, &w.repo_id, "auth");
    let agent = w.home.live_agent(&auth, "claude-code");
    w.turn(&agent, "Wrote the page");
    w.kk(&["wait", "auth", "--for", "finished"]).expect_ok();

    w.kk(&["prompt", "auth", "-m", "Also add a test"])
        .expect_ok();
    let (waiting, until) =
        w.wait_in_background(None, &["auth", "--for", "finished", "--timeout", "90s"]);
    assert_eq!(until, w.home.now_ms() + 90_000);
    w.home.advance_clock(Duration::from_secs(90));
    let run = waiting.finish();
    run.expect_code(6);
    assert!(
        run.stdout.contains("time ran out after 90s"),
        "{}",
        run.stdout
    );

    // The message starts a turn. The wake step will mark the wake
    // delivered when that turn's first hook comes; this test does it by
    // hand. The turn ends, and so does the wait.
    let (waiting, _) = w.wait_in_background(None, &["auth", "--for", "finished", "--json"]);
    w.home
        .agent_hook(
            &agent,
            "UserPromptSubmit",
            json!({"prompt": "Also add a test"}),
        )
        .expect_ok();
    w.set("UPDATE wakes SET state = 'delivered'");
    w.turn(&agent, "Added the test");
    let run = waiting.finish();
    run.expect_ok();
    assert_eq!(run.json()["threads"][0]["last_message"], "Added the test");
}

#[test]
fn kk_wait_for_children_times_out_with_code_6_when_none_stops() {
    let w = world();
    let trunk = w.trunk();
    let lead = w.home.add_thread(&w.repo, &w.repo_id, "lead");
    let one = w.home.add_child(&w.repo, &w.repo_id, "one", &lead, &trunk);
    let two = w.home.add_child(&w.repo, &w.repo_id, "two", &lead, &trunk);
    let first = w.home.live_agent(&one, "claude-code");
    let second = w.home.live_agent(&two, "claude-code");
    for agent in [&first, &second] {
        w.home
            .agent_hook(agent, "UserPromptSubmit", json!({"prompt": "go"}))
            .expect_ok();
    }

    let (waiting, until) = w.wait_in_background(
        Some(&lead.id),
        &["children", "--for", "finished", "--timeout", "5s", "--json"],
    );
    // Moving the clock short of the limit ends nothing.
    w.home.advance_clock(Duration::from_millis(4_999));
    w.home.advance_clock(Duration::from_millis(1));
    assert_eq!(w.home.now_ms(), until);
    let run = waiting.finish();
    run.expect_code(6);
    let out = run.json();
    assert_eq!(out["reached"], false);
    let names: Vec<&Value> = out["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|thread| &thread["name"])
        .collect();
    assert_eq!(names, ["one", "two"]);
    assert!(
        out["threads"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["agent"] == "working")
    );
}

#[test]
fn kk_wait_for_children_with_no_state_returns_when_each_turn_has_ended() {
    let w = world();
    let trunk = w.trunk();
    let lead = w.home.add_thread(&w.repo, &w.repo_id, "lead");
    let busy = w.home.add_child(&w.repo, &w.repo_id, "busy", &lead, &trunk);
    // `idle` has no agent at all, so it shows `stopped`.
    w.home.add_child(&w.repo, &w.repo_id, "idle", &lead, &trunk);
    let agent = w.home.live_agent(&busy, "claude-code");
    w.home
        .agent_hook(&agent, "UserPromptSubmit", json!({"prompt": "go"}))
        .expect_ok();

    // In the parent's folder, the children are that thread's.
    let mut words = vec!["wait", "children"];
    let mut waiting = w.home.spawn_kk(&lead.workspace, &words);
    let pid = waiting.id();
    waiting.wait_for("kk wait to start waiting", || {
        w.home
            .waits()
            .into_iter()
            .find(|wait| wait["pid"] == pid && wait["until"] == i64::MAX)
    });
    w.home
        .agent_hook(
            &agent,
            "Stop",
            json!({"stop_hook_active": false, "last_assistant_message": "done",
                   "background_tasks": []}),
        )
        .expect_ok();
    let run = waiting.finish();
    run.expect_ok();
    let lines: Vec<&str> = run.stdout.lines().collect();
    assert_eq!(
        lines,
        [
            "busy  ✓ finished  0 finished revisions",
            "idle  · stopped   0 finished revisions",
        ]
    );

    words.push("--json");
    let run = w.home.kk_in(&lead.workspace, &words);
    run.expect_ok();
    assert_eq!(
        run.json()["waited_for"],
        json!(["finished", "blocked", "stopped"])
    );
}

#[test]
fn kk_wait_waits_for_every_thread_and_ends_with_1_when_one_never_can() {
    let w = world();
    let one = w.home.add_thread(&w.repo, &w.repo_id, "one");
    let two = w.home.add_thread(&w.repo, &w.repo_id, "two");
    let first = w.home.live_agent(&one, "claude-code");
    let second = w.home.live_agent(&two, "claude-code");
    w.turn(&first, "one is done");

    let (waiting, _) = w.wait_in_background(None, &["one", "two", "--for", "finished"]);
    // One of two is not enough; the second one ends the wait.
    w.turn(&second, "two is done");
    waiting.finish().expect_ok();

    // A failed thread never finishes, and a closed one never arrives.
    w.set(&format!(
        "UPDATE threads SET lifecycle = 'failed' WHERE thread_id = '{}'",
        one.id
    ));
    let run = w.kk(&["wait", "one", "--for", "proposed", "--json"]);
    run.expect_code(1);
    assert_eq!(reason(&run), "unreachable");
    assert_eq!(
        run.json()["error"]["message"],
        "one is failed and can no longer become proposed"
    );
    w.set(&format!(
        "UPDATE threads SET lifecycle = 'closed' WHERE thread_id = '{}'",
        two.id
    ));
    w.kk(&["wait", "two", "--for", "arrived"]).expect_code(1);
    // A closed thread that arrived counts as arrived, and as folded.
    w.set(&format!(
        "UPDATE threads SET arrived_how = 'folded' WHERE thread_id = '{}'",
        two.id
    ));
    w.kk(&["wait", "two", "--for", "arrived"]).expect_ok();
    w.kk(&["wait", "two", "--for", "folded"]).expect_ok();
    w.kk(&["wait", "two", "--for", "landed"]).expect_code(1);
}

#[test]
fn kk_wait_needs_a_known_state_and_a_time_with_a_unit() {
    let w = world();
    w.home.add_thread(&w.repo, &w.repo_id, "cart");
    for (args, why) in [
        (vec!["wait", "cart", "--json"], "no_state"),
        (
            vec!["wait", "cart", "--for", "sleepy", "--json"],
            "bad_state",
        ),
        (
            vec![
                "wait",
                "cart",
                "--for",
                "finished",
                "--timeout",
                "10",
                "--json",
            ],
            "bad_timeout",
        ),
        (
            vec!["wait", "nobody", "--for", "finished", "--json"],
            "no_thread",
        ),
        (vec!["wait", "cart", "--children", "--json"], "usage"),
    ] {
        let run = w.kk(&args);
        run.expect_code(2);
        assert_eq!(reason(&run), why, "{args:?}");
    }
    // A limit of no time at all looks once, then gives up.
    let run = w.kk(&[
        "wait",
        "cart",
        "--for",
        "finished",
        "--timeout",
        "0s",
        "--json",
    ]);
    run.expect_code(6);
    assert_eq!(run.json()["reached"], false);
}

#[test]
fn an_agent_waits_for_its_proposed_helper_to_be_ready_but_never_for_its_fold() {
    let w = world();
    let trunk = w.trunk();
    let auth = w.home.add_thread(&w.repo, &w.repo_id, "auth");
    let helper = w
        .home
        .add_child(&w.repo, &w.repo_id, "helper", &auth, &trunk);
    w.set(&format!(
        "UPDATE threads SET created_by = '{auth}', lifecycle = 'proposed' WHERE thread_id = '{helper}';
         INSERT INTO arrivals (arrival_id, thread_id, target_id, tip, base, state, approval,
             created_at)
           VALUES ('a-1', '{helper}', '{auth}', '{trunk}', '{trunk}', 'waiting_approval', 'human', 0);",
        auth = auth.id,
        helper = helper.id
    ));

    // The fold waits for the agent's own safe moment, which its waiting
    // tool call would hold off.
    for word in ["arrived", "folded", "closed"] {
        let run = w.kk_as(
            &auth.id,
            &auth.workspace,
            &["wait", "helper", "--for", word, "--json"],
        );
        run.expect_code(4);
        assert_eq!(reason(&run), "own_safe_moment", "{word}");
        assert_eq!(
            run.json()["error"]["next"],
            json!(["kk wait helper --for ready", "kk sync"])
        );
    }
    // The owner holds no such moment, so may wait for the fold.
    w.kk(&["wait", "helper", "--for", "arrived", "--timeout", "0s"])
        .expect_code(6);

    // `ready` returns once the gates pass.
    let (waiting, _) = w.wait_in_background(Some(&auth.id), &["helper", "--for", "ready"]);
    w.set("UPDATE arrivals SET state = 'ready'");
    waiting.finish().expect_ok();

    // The gates' last failure ends a wait for `ready` with code 1.
    w.set(
        "UPDATE arrivals SET state = 'wanted', check_tries = 2;
         UPDATE threads SET lifecycle = 'active' WHERE slug = 'helper'",
    );
    let run = w.kk_as(
        &auth.id,
        &auth.workspace,
        &["wait", "helper", "--for", "ready", "--json"],
    );
    run.expect_code(1);
    assert_eq!(reason(&run), "unreachable");
}

#[test]
fn a_guarded_agent_may_wait_and_reads_its_childrens_results() {
    let w = world();
    let trunk = w.trunk();
    let lead = w.home.add_thread(&w.repo, &w.repo_id, "lead");
    let kid = w.home.add_child(&w.repo, &w.repo_id, "kid", &lead, &trunk);
    w.set(&format!(
        "UPDATE threads SET mode = 'guarded' WHERE thread_id IN ('{}', '{}')",
        lead.id, kid.id
    ));
    let agent = w.home.live_agent(&kid, "claude-code");
    w.turn(&agent, "All 12 tests pass.");
    let run = w.kk_as(
        &lead.id,
        &lead.workspace,
        &["wait", "children", "--for", "finished", "--json"],
    );
    run.expect_ok();
    let kid_out = &run.json()["threads"][0];
    assert_eq!(kid_out["last_message"], "All 12 tests pass.");
    assert_eq!(kid_out["outcome"], "done");
}
