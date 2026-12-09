//! Base updates at each safe moment, end to end: with no harness, while
//! the agent is idle, at `Stop`, at `PostToolBatch`, and at `kk sync`. See
//! `docs/reference/book/05-cascade.md#safe-moments` and the "Updates" table
//! in `docs/reference/book/14-testing.md`.
//!
//! The agent is a stand-in ([`Home::live_agent`]): a real process with a
//! `running` session row, whose hooks the test sends with the real
//! `kk hook`. Harness behavior comes from the book, which follows each
//! harness's documentation; none of it is proven against the real
//! programs yet. The watcher's step for one thread is reached with
//! `kk-test drive due`, and one test runs the real watcher.

use crate::support;

use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Value, json};
use support::{Home, LiveAgent, Thread, Watching, context, wait_for};

/// A repo `app` with `auth` on trunk, which finished A1, and its child
/// `tests` on A1, which finished B1.
struct World {
    home: Home,
    repo: PathBuf,
    repo_id: String,
    auth: Thread,
    tests: Thread,
    a1: String,
}

fn world() -> World {
    let (home, (repo, repo_id, auth, tests, a1)) = Home::prepared("moments", |home| {
        let repo = std::fs::canonicalize(home.repo("app")).unwrap();
        let repo_id = home.register(&repo);
        let auth = home.add_thread(&repo, &repo_id, "auth");
        let a1 = home.finish(&auth, "a1.txt", "A1");
        let tests = home.add_child(&repo, &repo_id, "tests", &auth, &a1);
        home.finish(&tests, "b1.txt", "B1");
        (repo, repo_id, auth, tests, a1)
    });
    World {
        home,
        repo,
        repo_id,
        auth,
        tests,
        a1,
    }
}

/// The same world, where a folder counts as quiet at once. Tests that are
/// not about the quiet period use it, so they need not move the clock.
fn quiet_world() -> World {
    let w = world();
    w.home.write_config("[update]\nquiet_period = \"0s\"\n");
    w
}

impl World {
    fn updates(&self) -> Vec<Value> {
        self.home.base_updates(&self.tests.id)
    }

    fn state(&self) -> String {
        self.updates()
            .last()
            .map(|row| row["state"].as_str().unwrap().to_string())
            .unwrap_or_default()
    }

    /// Whether `tests` sits on `commit`.
    fn tests_on(&self, commit: &str) -> bool {
        let found = self.home.jj(
            &self.repo,
            &[
                "--ignore-working-copy",
                "log",
                "--no-graph",
                "-r",
                &format!("{commit} & ::\"app-kiki-tests\"@"),
                "-T",
                "commit_id",
            ],
        );
        !found.trim().is_empty()
    }

    /// `kk-test drive due tests`: the watcher's step for `tests`.
    fn due(&self) -> Value {
        let run = self.home.drive(&["due", "tests"]);
        run.expect_ok();
        run.json()
    }
}

/// Sends a prompt, and returns the text that its hook added: the notes
/// that were not given yet, if any.
fn prompt(home: &Home, agent: &LiveAgent) -> Option<String> {
    context(&home.agent_hook(agent, "UserPromptSubmit", json!({"prompt": "go on"})))
}

fn batch(home: &Home, agent: &LiveAgent, calls: Value) -> support::Run {
    home.agent_hook(agent, "PostToolBatch", json!({ "tool_calls": calls }))
}

fn stop(home: &Home, agent: &LiveAgent, tasks: Value) -> support::Run {
    let mut fields = json!({"stop_hook_active": false, "last_assistant_message": "done"});
    if !tasks.is_null() {
        fields["background_tasks"] = tasks;
    }
    home.agent_hook(agent, "Stop", fields)
}

fn edit() -> Value {
    json!({"tool_name": "Edit", "tool_input": {"file_path": "x"}})
}

#[test]
fn a_batch_moves_once_after_all_its_tools_straight_to_the_newest_base_with_the_note() {
    let w = quiet_world();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    assert_eq!(prompt(&w.home, &agent), None);
    std::fs::write(w.tests.workspace.join("mine.txt"), "unfinished\n").unwrap();

    // While a tool of `tests` runs, `auth` finishes A2 and then A3.
    w.home.finish(&w.auth, "a2.txt", "A2");
    w.home.kk_in(&w.repo, &["ls"]).expect_ok();
    assert_eq!(w.state(), "waiting");
    let a3 = w.home.finish(&w.auth, "a3.txt", "A3");

    // Three tools ran in parallel. Their one batch hook moves `tests`
    // once, and no tool call was blocked: the hook ends with 0.
    let run = batch(
        &w.home,
        &agent,
        json!([edit(), {"tool_name": "Bash", "tool_input": {"command": "ls"}}, {"tool_name": "Read", "tool_input": {}}]),
    );
    let note = context(&run).expect("the note in the batch hook's answer");
    assert!(
        note.contains(&format!(
            "The base of this thread moved from auth {} to auth {}.",
            &w.a1[..8],
            &a3[..8]
        )),
        "{note}"
    );
    assert!(note.contains("a2.txt") && note.contains("a3.txt"), "{note}");
    assert!(note.contains("Conflicts: none."), "{note}");

    let rows = w.updates();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["state"], "done");
    assert_eq!(rows[0]["shape"], "move");
    assert_eq!(rows[0]["to_commit"], json!(a3));
    assert!(w.tests_on(&a3));
    for file in ["a2.txt", "a3.txt", "b1.txt"] {
        assert!(w.tests.workspace.join(file).is_file(), "{file}");
    }
    assert_eq!(
        std::fs::read_to_string(w.tests.workspace.join("mine.txt")).unwrap(),
        "unfinished\n"
    );
    let given = w
        .home
        .rows("SELECT given_session, attempts FROM notes WHERE kind = 'update'");
    assert_eq!(
        given,
        [json!({"given_session": agent.session_id, "attempts": 1})]
    );

    // The next batch has nothing new to say.
    assert_eq!(context(&batch(&w.home, &agent, json!([edit()]))), None);
}

#[test]
fn background_work_holds_updates_back_until_a_stop_that_lists_none() {
    let w = quiet_world();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    assert_eq!(prompt(&w.home, &agent), None);
    let a2 = w.home.finish(&w.auth, "a2.txt", "A2");

    // A batch that started a background command marks the session.
    let started = batch(
        &w.home,
        &agent,
        json!([{"tool_name": "Bash", "tool_input": {"command": "npm run dev", "run_in_background": true}}]),
    );
    assert_eq!(context(&started), None);
    assert_eq!(w.state(), "waiting");
    // Later batches are passed over too.
    assert_eq!(context(&batch(&w.home, &agent, json!([edit()]))), None);
    assert_eq!(w.state(), "waiting");
    // A `Stop` that still lists the task keeps the mark.
    stop(&w.home, &agent, json!([{"id": "dev-server"}])).expect_ok();
    assert_eq!(w.state(), "waiting");

    // A `Stop` with no task listed is a safe moment. Text at `Stop` would
    // continue the turn, so the note waits for the next prompt.
    let run = stop(&w.home, &agent, json!([]));
    run.expect_ok();
    assert!(run.stdout.is_empty(), "{}", run.stdout);
    assert_eq!(w.state(), "done");
    assert!(w.tests_on(&a2));
    let notes = w
        .home
        .rows("SELECT given_at FROM notes WHERE kind = 'update'");
    assert_eq!(notes, [json!({"given_at": null})]);
    // The next prompt brings it, once.
    let held = prompt(&w.home, &agent).expect("the note");
    assert!(held.contains(&format!("to auth {}", &a2[..8])), "{held}");
    stop(&w.home, &agent, json!([])).expect_ok();
    assert_eq!(prompt(&w.home, &agent), None);
}

#[test]
fn subagents_and_their_batches_never_move_files() {
    let w = quiet_world();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    assert_eq!(prompt(&w.home, &agent), None);
    w.home.finish(&w.auth, "a2.txt", "A2");

    // A batch inside a subagent carries `agent_id`. While the subagent
    // runs, the main agent's batches are passed over too.
    w.home
        .agent_hook(
            &agent,
            "SubagentStart",
            json!({"agent_id": "search", "agent_type": "Explore"}),
        )
        .expect_ok();
    let inside = w.home.agent_hook(
        &agent,
        "PostToolBatch",
        json!({"agent_id": "search", "tool_calls": [edit()]}),
    );
    assert_eq!(context(&inside), None);
    assert_eq!(context(&batch(&w.home, &agent, json!([edit()]))), None);
    assert_eq!(w.state(), "waiting");
    // Once it stops, the main agent's next batch is safe again (issue #6:
    // subagents are counted with SubagentStart and SubagentStop).
    w.home
        .agent_hook(
            &agent,
            "SubagentStop",
            json!({"agent_id": "search", "agent_type": "Explore"}),
        )
        .expect_ok();
    assert!(context(&batch(&w.home, &agent, json!([edit()]))).is_some());
    assert_eq!(w.state(), "done");

    // A batch that starts a subagent with the `Agent` tool marks the
    // session until a `Stop` lists nothing.
    w.home.finish(&w.auth, "a3.txt", "A3");
    let starts = batch(
        &w.home,
        &agent,
        json!([{"tool_name": "Agent", "tool_input": {"prompt": "look around"}}]),
    );
    assert_eq!(context(&starts), None);
    assert_eq!(context(&batch(&w.home, &agent, json!([edit()]))), None);
    assert_eq!(w.state(), "waiting");
    stop(&w.home, &agent, json!([])).expect_ok();
    assert_eq!(w.state(), "done");
}

fn subagent(home: &Home, agent: &LiveAgent, event: &str, id: &str) {
    home.agent_hook(
        agent,
        event,
        json!({"agent_id": id, "agent_type": "Explore", "stop_hook_active": false}),
    )
    .expect_ok();
}

#[test]
fn a_subagent_silent_for_30_minutes_counts_as_gone_once_the_agent_is_at_stop() {
    let w = quiet_world();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    assert_eq!(prompt(&w.home, &agent), None);
    w.home.finish(&w.auth, "a2.txt", "A2");

    // The subagent starts, and its `SubagentStop` never comes. Its last
    // hook of its own comes 20 minutes later.
    subagent(&w.home, &agent, "SubagentStart", "search");
    w.home.advance_clock(Duration::from_secs(20 * 60));
    let inside = w.home.agent_hook(
        &agent,
        "PostToolBatch",
        json!({"agent_id": "search", "tool_calls": [edit()]}),
    );
    assert_eq!(context(&inside), None);
    stop(&w.home, &agent, json!([])).expect_ok();
    assert_eq!(w.state(), "waiting");

    // 29 minutes after that hook, it still counts.
    w.home.advance_clock(Duration::from_secs(29 * 60));
    let waits = w.due();
    assert!(
        waits["why"].as_str().unwrap().contains("1 background task"),
        "{waits}"
    );
    assert!(w.home.events_of("subagent_assumed_ended").is_empty());

    // At 30 minutes, the watcher's step takes it for gone, and the update
    // goes ahead.
    w.home.advance_clock(Duration::from_secs(60));
    assert_eq!(w.due()["state"], "done");
    assert_eq!(w.state(), "done");
    let assumed = w.home.events_of("subagent_assumed_ended");
    assert_eq!(assumed.len(), 1, "{assumed:?}");
    assert_eq!(assumed[0]["level"], "soft");
    let detail: Value = serde_json::from_str(assumed[0]["detail"].as_str().unwrap()).unwrap();
    assert_eq!(detail["agent_id"], "search");
    assert!(
        detail["why"]
            .as_str()
            .unwrap()
            .contains("assumed subagent search ended"),
        "{detail}"
    );
}

#[test]
fn a_stop_after_a_subagent_was_silent_for_30_minutes_is_a_safe_moment() {
    let w = quiet_world();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    assert_eq!(prompt(&w.home, &agent), None);
    subagent(&w.home, &agent, "SubagentStart", "search");
    w.home.advance_clock(Duration::from_secs(31 * 60));
    let a2 = w.home.finish(&w.auth, "a2.txt", "A2");
    stop(&w.home, &agent, json!([])).expect_ok();
    assert_eq!(w.state(), "done");
    assert!(w.tests_on(&a2));
    assert_eq!(w.home.events_of("subagent_assumed_ended").len(), 1);
}

#[test]
fn a_session_start_or_end_clears_the_subagent_count() {
    let w = quiet_world();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    assert_eq!(prompt(&w.home, &agent), None);
    w.home.finish(&w.auth, "a2.txt", "A2");

    // A compaction comes while kiki counts a subagent. No subagent
    // outlives its session, so the next `Stop` is a safe moment.
    subagent(&w.home, &agent, "SubagentStart", "search");
    w.home
        .agent_hook(&agent, "SessionStart", json!({"source": "compact"}))
        .expect_ok();
    stop(&w.home, &agent, json!([])).expect_ok();
    assert_eq!(w.state(), "done");
    assert_eq!(w.home.events_of("subagents_cleared").len(), 1);

    // The same after `SessionEnd`: the count is gone, so the idle
    // agent's next update goes ahead.
    assert_eq!(prompt(&w.home, &agent).map(|_| ()), Some(()));
    subagent(&w.home, &agent, "SubagentStart", "build");
    stop(&w.home, &agent, json!([])).expect_ok();
    w.home.finish(&w.auth, "a3.txt", "A3");
    assert!(
        w.due()["why"]
            .as_str()
            .unwrap()
            .contains("1 background task"),
    );
    w.home
        .agent_hook(&agent, "SessionEnd", json!({"reason": "other"}))
        .expect_ok();
    assert_eq!(w.home.events_of("subagents_cleared").len(), 2);
    let session = w.home.rows(&format!(
        "SELECT background FROM sessions WHERE session_id = '{}'",
        agent.session_id
    ));
    assert_eq!(session[0]["background"], 0);
}

#[test]
fn codex_updates_at_stop_or_at_its_own_sync_but_never_after_a_tool() {
    let w = quiet_world();
    let mut agent = w.home.live_agent(&w.tests, "codex");
    assert_eq!(prompt(&w.home, &agent), None);
    let a2 = w.home.finish(&w.auth, "a2.txt", "A2");
    let tool = json!({"tool_name": "shell", "tool_input": {"command": "ls"}, "tool_response": {}});
    w.home
        .agent_hook(&agent, "PostToolUse", tool.clone())
        .expect_ok();
    assert_eq!(w.state(), "waiting");

    // Codex lists no background tasks at `Stop`, so kiki looks for
    // programs that its harness started since the first prompt.
    let program = agent.start_program();
    stop(&w.home, &agent, Value::Null).expect_ok();
    assert_eq!(w.state(), "waiting");
    agent.end_program(program);
    stop(&w.home, &agent, Value::Null).expect_ok();
    assert_eq!(w.state(), "done");
    assert!(w.tests_on(&a2));

    // In the next turn, which starts with the held-back note, the agent
    // runs `kk sync` itself.
    let held = prompt(&w.home, &agent).expect("the note from the end of the last turn");
    assert!(held.contains(&format!("to auth {}", &a2[..8])), "{held}");
    let a3 = w.home.finish(&w.auth, "a3.txt", "A3");
    w.home.agent_hook(&agent, "PostToolUse", tool).expect_ok();
    assert_eq!(w.state(), "waiting");
    let sync = w.home.kk_env(
        &w.tests.workspace,
        &["sync"],
        &[("KIKI_THREAD", &w.tests.id)],
    );
    sync.expect_ok();
    assert!(
        sync.stdout.contains(&format!("to auth {}", &a3[..8]))
            && sync.stdout.contains("These files changed on disk: a3.txt."),
        "{}",
        sync.stdout
    );
    assert_eq!(w.state(), "done");
    assert!(w.tests_on(&a3));
}

/// The row "`docs` stale, agent in a turn | its agent runs kk sync |
/// Updated, and the output is the note", for the "Rewritten" shape: jj
/// rewrote the revision below the thread, so its folder is stale, and
/// the edits are only on disk.
#[test]
fn an_agent_in_a_turn_syncs_its_stale_folder_and_gets_the_note() {
    let w = quiet_world();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    assert_eq!(prompt(&w.home, &agent), None);
    std::fs::write(w.tests.workspace.join("mine.txt"), "unfinished\n").unwrap();
    std::fs::write(w.auth.workspace.join("a1b.txt"), "added to A1\n").unwrap();
    w.home.jj(&w.auth.workspace, &["squash"]);
    w.home.kk_in(&w.repo, &["ls"]).expect_ok();
    assert_eq!(w.updates().last().unwrap()["shape"], "rewritten");

    let sync = w.home.kk_env(
        &w.tests.workspace,
        &["sync"],
        &[("KIKI_THREAD", &w.tests.id)],
    );
    sync.expect_ok();
    assert!(sync.stdout.contains("[kiki note"), "{}", sync.stdout);
    assert!(sync.stdout.contains("a1b.txt"), "{}", sync.stdout);
    assert_eq!(w.state(), "done");
    assert_eq!(
        std::fs::read_to_string(w.tests.workspace.join("a1b.txt")).unwrap(),
        "added to A1\n"
    );
    assert_eq!(
        std::fs::read_to_string(w.tests.workspace.join("mine.txt")).unwrap(),
        "unfinished\n"
    );
    // The folder is no longer stale: jj can save it again.
    w.home.jj(&w.tests.workspace, &["status"]);
}

#[test]
fn an_agents_sync_waits_while_its_harness_runs_another_program() {
    let w = quiet_world();
    let mut agent = w.home.live_agent(&w.tests, "claude-code");
    assert_eq!(prompt(&w.home, &agent), None);
    w.home.finish(&w.auth, "a2.txt", "A2");
    let as_agent = [("KIKI_THREAD", w.tests.id.as_str())];

    // `npm test &` is on no list, but it runs below the harness.
    let program = agent.start_program();
    let refused = w
        .home
        .kk_env(&w.tests.workspace, &["sync", "--json"], &as_agent);
    refused.expect_code(4);
    let error = &refused.json()["error"];
    assert_eq!(error["reason"], "background_work");
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains(&format!("process {program}")),
        "{error}"
    );
    assert_eq!(w.state(), "waiting");

    agent.end_program(program);
    w.home
        .kk_env(&w.tests.workspace, &["sync"], &as_agent)
        .expect_ok();
    assert_eq!(w.state(), "done");
}

#[test]
fn an_idle_agent_is_updated_once_its_folder_has_been_quiet() {
    let w = world();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    assert_eq!(prompt(&w.home, &agent), None);
    stop(&w.home, &agent, json!([])).expect_ok();
    let a2 = w.home.finish(&w.auth, "a2.txt", "A2");

    // A file changed just now. The folder must stay the same for the
    // quiet period, 2 seconds, which the fake clock measures.
    std::fs::write(w.tests.workspace.join("draft.txt"), "draft\n").unwrap();
    assert_eq!(w.due()["state"], "waits");
    w.home.advance_clock(Duration::from_secs(1));
    let waits = w.due();
    assert_eq!(waits["state"], "waits");
    assert!(
        waits["why"].as_str().unwrap().contains("files changed"),
        "{waits}"
    );
    // Another change starts the period again.
    std::fs::write(w.tests.workspace.join("draft.txt"), "draft, longer\n").unwrap();
    w.home.advance_clock(Duration::from_secs(1));
    assert_eq!(w.due()["state"], "waits");
    w.home.advance_clock(Duration::from_secs(2));
    let done = w.due();
    assert_eq!(done["state"], "done", "{done}");
    assert!(w.tests_on(&a2));
    assert_eq!(
        std::fs::read_to_string(w.tests.workspace.join("draft.txt")).unwrap(),
        "draft, longer\n"
    );
    // The idle agent is not woken: its note waits for the next prompt.
    let notes = w
        .home
        .rows("SELECT given_at FROM notes WHERE kind = 'update'");
    assert_eq!(notes, [json!({"given_at": null})]);
    let pass = w.home.drive(&["wakes"]);
    pass.expect_ok();
    assert!(w.home.rows("SELECT * FROM wakes").is_empty());
    assert!(w.home.harness_starts().is_empty());
    let given = w
        .home
        .agent_hook(&agent, "UserPromptSubmit", json!({"prompt": "go on"}));
    given.expect_ok();
    assert!(given.stdout.contains("a2.txt"), "{}", given.stdout);
}

#[test]
fn an_agent_that_just_started_counts_as_idle() {
    let w = quiet_world();
    let _agent = w.home.live_agent(&w.tests, "claude-code");
    w.home.finish(&w.auth, "a2.txt", "A2");
    assert_eq!(w.due()["state"], "done");
}

#[test]
fn an_agent_in_a_turn_or_at_a_permission_prompt_is_not_idle() {
    let w = quiet_world();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    assert_eq!(prompt(&w.home, &agent), None);
    w.home.finish(&w.auth, "a2.txt", "A2");
    let waits = w.due();
    assert_eq!(waits["state"], "waits");
    assert!(
        waits["why"].as_str().unwrap().contains("in a turn"),
        "{waits}"
    );
    // `kk status` says why the update waits.
    let shown = w.home.kk_in(&w.repo, &["status", "tests"]);
    assert!(
        shown.stdout.contains("waiting: its agent is in a turn"),
        "{}",
        shown.stdout
    );

    w.home
        .agent_hook(
            &agent,
            "Notification",
            json!({"notification_type": "permission_prompt", "message": "Allow Bash?"}),
        )
        .expect_ok();
    assert_eq!(w.due()["state"], "waits");
    assert_eq!(w.state(), "waiting");
}

#[test]
fn background_work_that_is_known_or_may_exist_keeps_an_idle_agent_waiting() {
    let w = quiet_world();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    assert_eq!(prompt(&w.home, &agent), None);
    w.home.finish(&w.auth, "a2.txt", "A2");

    // A `Stop` that leaves the list out counts as unknown.
    stop(&w.home, &agent, Value::Null).expect_ok();
    assert_eq!(w.state(), "waiting");
    let unknown = w.due();
    assert!(
        unknown["why"].as_str().unwrap().contains("cannot tell"),
        "{unknown}"
    );
    // A `Stop` that lists a task.
    stop(&w.home, &agent, json!([{"id": "watcher"}])).expect_ok();
    let known = w.due();
    assert!(
        known["why"].as_str().unwrap().contains("1 background task"),
        "{known}"
    );
    assert_eq!(w.state(), "waiting");
}

#[test]
fn a_turn_that_another_stop_hook_continued_is_never_taken_for_idle() {
    let w = quiet_world();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    assert_eq!(prompt(&w.home, &agent), None);
    stop(&w.home, &agent, json!([])).expect_ok();
    // Another program's `Stop` hook continued the turn, which ends again.
    w.home
        .agent_hook(
            &agent,
            "Stop",
            json!({"stop_hook_active": true, "last_assistant_message": "again", "background_tasks": []}),
        )
        .expect_ok();
    assert_eq!(w.home.events_of("turn_continued_elsewhere").len(), 1);

    w.home.finish(&w.auth, "a2.txt", "A2");
    let waits = w.due();
    assert!(
        waits["why"]
            .as_str()
            .unwrap()
            .contains("another program continued"),
        "{waits}"
    );
    // A `Stop` is still a safe moment.
    stop(&w.home, &agent, json!([])).expect_ok();
    assert_eq!(w.state(), "done");
}

#[test]
fn an_idle_agent_whose_harness_runs_a_new_program_waits_until_it_ends() {
    let w = quiet_world();
    let mut agent = w.home.live_agent(&w.tests, "claude-code");
    assert_eq!(prompt(&w.home, &agent), None);
    stop(&w.home, &agent, json!([])).expect_ok();
    let program = agent.start_program();
    w.home.finish(&w.auth, "a2.txt", "A2");
    let waits = w.due();
    assert!(
        waits["why"]
            .as_str()
            .unwrap()
            .contains(&format!("process {program}")),
        "{waits}"
    );
    agent.end_program(program);
    assert_eq!(w.due()["state"], "done");
}

#[test]
fn with_no_harness_a_quiet_folder_is_updated_unless_a_launch_is_under_way() {
    let w = world();
    let a2 = w.home.finish(&w.auth, "a2.txt", "A2");
    // The first look starts the quiet period.
    assert_eq!(w.due()["state"], "waits");
    w.home.advance_clock(Duration::from_secs(2));

    // A restart has planned an attempt: `kk launch` claims it under the
    // thread lock, so the update waits.
    let now = w.home.now_ms();
    w.home.write_db(|tx| {
        tx.execute(
            "INSERT INTO sessions (session_id, thread_id, attempt, reason, state, deadline,
               created_at)
             VALUES ('planned-1', ?1, 1, 'restart', 'planned', ?2, ?3)",
            rusqlite::params![w.tests.id, now + 60_000, now],
        )
        .unwrap();
    });
    let waits = w.due();
    assert!(waits["why"].as_str().unwrap().contains("launch"), "{waits}");
    w.home.write_db(|tx| {
        tx.execute(
            "UPDATE sessions SET state = 'failed', end_reason = 'failed', ended_at = ?1",
            [now],
        )
        .unwrap();
    });
    let done = w.due();
    assert_eq!(done["state"], "done", "{done}");
    assert!(w.tests_on(&a2));
    // A command that only reads starts no update.
    let a3 = w.home.finish(&w.auth, "a3.txt", "A3");
    w.home.advance_clock(Duration::from_secs(5));
    w.home.kk_in(&w.repo, &["ls"]).expect_ok();
    w.home.kk_in(&w.repo, &["ls"]).expect_ok();
    assert_eq!(w.state(), "waiting");
    assert!(!w.tests_on(&a3));
}

#[test]
fn a_trunk_update_waits_for_the_end_of_the_turn_unless_set_to_boundary() {
    let w = quiet_world();
    let agent = w.home.live_agent(&w.auth, "claude-code");
    assert_eq!(prompt(&w.home, &agent), None);
    let auth_state = || -> String {
        w.home.base_updates(&w.auth.id).last().unwrap()["state"]
            .as_str()
            .unwrap()
            .to_string()
    };

    // A fetch moves trunk while `auth` is in a turn. The batch hook's
    // catch-up notices it, but a trunk update waits for the end of the
    // turn (`05-cascade.md#trunk`).
    let t1 = w.home.move_trunk(&w.repo, "t1.txt");
    assert_eq!(context(&batch(&w.home, &agent, json!([edit()]))), None);
    assert_eq!(
        w.home.base_updates(&w.auth.id),
        [json!({"shape": "move", "from_commit": w.home.rows(&format!(
            "SELECT synced_base FROM threads WHERE thread_id = '{}'", w.auth.id
        ))[0]["synced_base"], "to_commit": t1, "state": "waiting"})]
    );
    stop(&w.home, &agent, json!([])).expect_ok();
    assert_eq!(auth_state(), "done");
    assert!(w.auth.workspace.join("t1.txt").is_file());
    assert_eq!(
        w.home.rows(&format!(
            "SELECT synced_base FROM threads WHERE thread_id = '{}'",
            w.auth.id
        ))[0]["synced_base"],
        json!(t1)
    );

    // With `trunk = "boundary"`, a batch is enough.
    w.home
        .write_config("[update]\nquiet_period = \"0s\"\ntrunk = \"boundary\"\n");
    // The note held back at `Stop` comes with the next prompt.
    let held = prompt(&w.home, &agent).expect("the note from the end of the last turn");
    assert!(held.contains(&format!("to trunk {}", &t1[..8])), "{held}");
    let t2 = w.home.move_trunk(&w.repo, "t2.txt");
    let note = context(&batch(&w.home, &agent, json!([edit()]))).expect("the note");
    assert!(note.contains(&format!("to trunk {}", &t2[..8])), "{note}");
    assert_eq!(auth_state(), "done");

    // A pinned thread gets no trunk updates: not even a waiting one.
    w.home.write_db(|tx| {
        tx.execute(
            "UPDATE threads SET pinned = 1 WHERE thread_id = ?1",
            [&w.auth.id],
        )
        .unwrap();
    });
    w.home.move_trunk(&w.repo, "t3.txt");
    stop(&w.home, &agent, json!([])).expect_ok();
    assert_eq!(auth_state(), "done");
    assert_eq!(w.home.base_updates(&w.auth.id).len(), 2);
    assert!(!w.auth.workspace.join("t3.txt").exists());
}

#[test]
fn only_the_root_follows_trunk_and_its_child_takes_the_new_files_after_it() {
    let w = quiet_world();
    let t1 = w.home.move_trunk(&w.repo, "t1.txt");
    w.home.kk_in(&w.repo, &["ls"]).expect_ok();
    // `tests` does not follow trunk itself: it sits on `auth`.
    assert_eq!(w.updates(), Vec::<Value>::new());
    assert_eq!(w.home.base_updates(&w.auth.id)[0]["to_commit"], json!(t1));

    // With no harness, the watcher's step moves `auth` first. jj then
    // rebuilds `tests` on the moved A1, so its folder is stale and it waits
    // for the Rewritten shape.
    let moved = w.home.drive(&["due", "auth"]);
    moved.expect_ok();
    assert_eq!(moved.json()["state"], "done");
    w.home.kk_in(&w.repo, &["ls"]).expect_ok();
    assert_eq!(w.state(), "waiting");
    assert_eq!(w.updates()[0]["shape"], "rewritten");
    assert_eq!(w.due()["state"], "done");
    for file in ["t1.txt", "a1.txt", "b1.txt"] {
        assert!(w.tests.workspace.join(file).is_file(), "{file}");
    }
}

#[test]
fn a_conflict_from_a_move_holds_the_grandchild_back_until_it_is_fixed() {
    let w = quiet_world();
    // `tests` changes the line that `auth` will change next, and `docs`
    // sits on `tests`.
    std::fs::write(w.tests.workspace.join("a1.txt"), "tests' line\n").unwrap();
    w.home.jj(&w.tests.workspace, &["commit", "-m", "B2"]);
    let b2 = w.home.commit(&w.tests.workspace, "@-");
    let docs = w.home.add_child(&w.repo, &w.repo_id, "docs", &w.tests, &b2);
    w.home.finish(&docs, "c1.txt", "C1");
    let docs_before = w.home.commit(&docs.workspace, "@-");

    std::fs::write(w.auth.workspace.join("a1.txt"), "auth's line\n").unwrap();
    w.home.jj(&w.auth.workspace, &["commit", "-m", "A2"]);
    let a2 = w.home.commit(&w.auth.workspace, "@-");
    let done = w.due();
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(done["conflicts"], json!(["a1.txt"]));
    let note = done["note"]["text"].as_str().unwrap();
    assert!(note.contains("Conflicts: a1.txt."), "{note}");
    assert!(note.contains("jj squash --into"), "{note}");
    assert!(w.tests_on(&a2));
    let shown = w.home.kk_in(&w.repo, &["status", "tests", "--json"]);
    assert!(
        shown.json()["conditions"]
            .as_array()
            .unwrap()
            .contains(&json!("conflicted")),
        "{}",
        shown.stdout
    );

    // `docs` is given nothing new while the conflict stays. It shows as
    // behind, waiting for `tests`, and is not diverged
    // (`05-cascade.md#a-conflict-in-the-middle`).
    let docs_due = w.home.drive(&["due", "docs"]);
    docs_due.expect_ok();
    assert_eq!(docs_due.json()["state"], "waits", "{}", docs_due.stdout);
    let docs_status = w.home.kk_in(&w.repo, &["status", "docs", "--json"]);
    let docs_shown = docs_status.json();
    assert_eq!(docs_shown["conditions"], json!(["behind"]), "{docs_shown}");
    assert_eq!(
        docs_shown["update"]["reason"],
        "it waits for tests to fix its conflict"
    );
    assert!(w.home.events_of("diverged").is_empty());
    let docs_sync = w.home.kk_in(&docs.workspace, &["sync", "--json"]);
    docs_sync.expect_code(4);
    assert!(
        docs_sync.json()["error"]["message"]
            .as_str()
            .unwrap()
            .contains("waits for tests to fix its conflict"),
        "{}",
        docs_sync.stdout
    );
    assert!(
        w.home
            .base_updates(&docs.id)
            .iter()
            .all(|row| row["state"] != "done")
    );
    assert!(!docs.workspace.join("a2.txt").exists());
    assert_eq!(
        std::fs::read_to_string(docs.workspace.join("a1.txt")).unwrap(),
        "tests' line\n"
    );

    // The agent fixes the file and moves the fix into B2.
    let conflicted = w
        .home
        .jj(
            &w.tests.workspace,
            &[
                "log",
                "--no-graph",
                "-r",
                "conflicts() & ::@ ~ @",
                "-T",
                "commit_id",
            ],
        )
        .trim()
        .to_string();
    assert!(note.contains(&conflicted[..8]), "{note}");
    std::fs::write(w.tests.workspace.join("a1.txt"), "both lines\n").unwrap();
    w.home
        .jj(&w.tests.workspace, &["squash", "--into", &conflicted]);
    let docs_done = w.home.drive(&["due", "docs"]);
    docs_done.expect_ok();
    assert_eq!(docs_done.json()["state"], "done", "{}", docs_done.stdout);
    assert_eq!(
        std::fs::read_to_string(docs.workspace.join("a1.txt")).unwrap(),
        "both lines\n"
    );
    assert_ne!(w.home.commit(&docs.workspace, "@-"), docs_before);
}

#[test]
fn a_cut_short_update_waits_for_a_safe_moment_and_then_finishes() {
    let w = quiet_world();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    assert_eq!(prompt(&w.home, &agent), None);
    std::fs::write(w.tests.workspace.join("mine.txt"), "unfinished\n").unwrap();
    let a2 = w.home.finish(&w.auth, "a2.txt", "A2");

    // The batch hook dies halfway through swapping the moved files in.
    w.home.stop_at("update.swap:half");
    let killed = batch(&w.home, &agent, json!([edit()]));
    assert_eq!(killed.signal, Some(libc::SIGKILL), "{killed:?}");
    std::fs::remove_file(w.home.layout().stop_at()).ok();

    // The agent is in a turn, so a command's catch-up does not touch the
    // files. The thread shows `updating`.
    let shown = w.home.kk_in(&w.repo, &["status", "tests", "--json"]);
    assert!(
        shown.json()["conditions"]
            .as_array()
            .unwrap()
            .contains(&json!("updating")),
        "{}",
        shown.stdout
    );
    assert_eq!(w.state(), "updating");

    // The next batch is a safe moment: it finishes the move and gives the
    // note.
    let note = context(&batch(&w.home, &agent, json!([edit()]))).expect("the note");
    assert!(note.contains(&format!("to auth {}", &a2[..8])), "{note}");
    assert_eq!(w.state(), "done");
    assert!(w.tests_on(&a2));
    assert!(w.tests.workspace.join("a2.txt").is_file());
    assert_eq!(
        std::fs::read_to_string(w.tests.workspace.join("mine.txt")).unwrap(),
        "unfinished\n"
    );
}

#[test]
fn an_update_with_no_file_moved_gives_way_to_a_prompt_that_waited_3_seconds() {
    let w = quiet_world();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    let a2 = w.home.finish(&w.auth, "a2.txt", "A2");
    w.home.kk_in(&w.repo, &["ls"]).expect_ok();

    // The update holds the lock and is still saving: jj's snapshot waits.
    let go = w.home.path().join("go-save");
    w.home.jj_fault(
        "save",
        json!({"match": ["status"], "action": "wait", "until": go}),
    );
    let update = w.home.drive_in_background(&["update", "tests", &a2]);
    wait_for("the save to start", Duration::from_secs(10), || {
        go.with_extension("waiting").exists().then_some(())
    });

    // A prompt arrives and waits for the lock.
    let mut hook =
        w.home
            .agent_hook_in_background(&agent, "UserPromptSubmit", json!({"prompt": "hi"}));
    hook.wait_for("the prompt to mark itself", || {
        w.home
            .rows("SELECT prompt_waiting FROM sessions")
            .first()
            .and_then(|row| row["prompt_waiting"].as_i64())
    });
    w.home.advance_clock(Duration::from_secs(3));
    std::fs::write(&go, "").unwrap();

    // The update gave way before moving anything, and waits again.
    let gave_way = support::finish(update);
    gave_way.expect_code(4);
    assert!(gave_way.stderr.contains("gave way"), "{}", gave_way.stderr);
    let prompt = hook.finish();
    prompt.expect_ok();
    assert!(prompt.stdout.is_empty(), "{}", prompt.stdout);
    assert_eq!(w.state(), "waiting");
    assert!(!w.tests.workspace.join("a2.txt").exists());
    let session = &w.home.rows("SELECT turn, prompt_waiting FROM sessions")[0];
    assert_eq!(session["turn"], "working");
    assert_eq!(session["prompt_waiting"], Value::Null);
}

#[test]
fn a_prompt_held_back_by_a_slow_save_goes_in_near_its_time_limit() {
    let w = quiet_world();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    let a2 = w.home.finish(&w.auth, "a2.txt", "A2");
    w.home.kk_in(&w.repo, &["ls"]).expect_ok();

    // The update holds the lock, and its save hangs, so no file moves.
    let go = w.home.path().join("go-save");
    w.home.jj_fault(
        "save",
        json!({"match": ["status"], "action": "wait", "until": go}),
    );
    let update = w.home.drive_in_background(&["update", "tests", &a2]);
    wait_for("the save to start", Duration::from_secs(10), || {
        go.with_extension("waiting").exists().then_some(())
    });

    // Near its 120-second limit, the prompt goes in and is recorded, even
    // though the lock is still held. A killed hook would record nothing.
    let mut hook =
        w.home
            .agent_hook_in_background(&agent, "UserPromptSubmit", json!({"prompt": "hi"}));
    hook.wait_for("the prompt to mark itself", || {
        w.home.rows("SELECT prompt_waiting FROM sessions")[0]["prompt_waiting"].as_i64()
    });
    w.home.advance_clock(Duration::from_secs(110));
    hook.wait_for("the prompt to go in", || {
        (w.home.rows("SELECT turn FROM sessions")[0]["turn"] == "working").then_some(())
    });
    let prompt = hook.finish();
    prompt.expect_ok();
    assert!(prompt.stdout.is_empty(), "{}", prompt.stdout);

    // The turn has begun, so the update gives way before it moves files.
    std::fs::write(&go, "").unwrap();
    let gave_way = support::finish(update);
    gave_way.expect_code(4);
    assert!(gave_way.stderr.contains("gave way"), "{}", gave_way.stderr);
    assert_eq!(w.state(), "waiting");
    assert!(!w.tests.workspace.join("a2.txt").exists());
}

#[test]
fn a_prompt_waits_while_files_move_and_is_refused_near_its_time_limit() {
    let w = quiet_world();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    let a2 = w.home.finish(&w.auth, "a2.txt", "A2");
    w.home.kk_in(&w.repo, &["ls"]).expect_ok();

    // jj is moving the revisions, past the point where kiki only goes
    // forward, and it hangs.
    let go = w.home.path().join("go-rebase");
    w.home.jj_fault(
        "rebase",
        json!({"match": ["rebase"], "action": "wait", "until": go}),
    );
    let update = w.home.drive_in_background(&["update", "tests", &a2]);
    wait_for("the move to start", Duration::from_secs(10), || {
        go.with_extension("waiting").exists().then_some(())
    });

    // The first prompt waits; 3 seconds change nothing, since files move.
    let mut first =
        w.home
            .agent_hook_in_background(&agent, "UserPromptSubmit", json!({"prompt": "one"}));
    first.wait_for("the prompt to mark itself", || {
        w.home.rows("SELECT prompt_waiting FROM sessions")[0]["prompt_waiting"].as_i64()
    });
    w.home.advance_clock(Duration::from_secs(3));
    // Near its 120-second limit, the hook refuses this one prompt.
    w.home.advance_clock(Duration::from_secs(107));
    let refused = first.finish();
    refused.expect_ok();
    let answer: Value = serde_json::from_str(&refused.stdout).unwrap();
    assert_eq!(answer["decision"], "block");
    assert_eq!(answer["reason"], "kiki is moving files, send it again");
    assert_eq!(w.home.rows("SELECT turn FROM sessions")[0]["turn"], "idle");

    // A second prompt waits until the jj call ends, then goes in with the
    // note.
    let mut second =
        w.home
            .agent_hook_in_background(&agent, "UserPromptSubmit", json!({"prompt": "two"}));
    second.wait_for("the prompt to mark itself", || {
        w.home.rows("SELECT prompt_waiting FROM sessions")[0]["prompt_waiting"].as_i64()
    });
    std::fs::write(&go, "").unwrap();
    let moved = support::finish(update);
    moved.expect_ok();
    let entered = second.finish();
    let note = context(&entered).expect("the note with the prompt");
    assert!(note.contains(&format!("to auth {}", &a2[..8])), "{note}");
    assert_eq!(w.state(), "done");
    assert_eq!(
        w.home.rows("SELECT turn FROM sessions")[0]["turn"],
        "working"
    );
}

#[test]
fn a_base_that_moves_during_an_update_gets_a_second_update_after_it() {
    let w = quiet_world();
    let a2 = w.home.finish(&w.auth, "a2.txt", "A2");
    w.home.kk_in(&w.repo, &["ls"]).expect_ok();
    let go = w.home.path().join("go-rebase");
    w.home.jj_fault(
        "rebase",
        json!({"match": ["rebase"], "action": "wait", "until": go}),
    );
    let update = w.home.drive_in_background(&["due", "tests"]);
    wait_for("the move to start", Duration::from_secs(10), || {
        go.with_extension("waiting").exists().then_some(())
    });

    // `auth` finishes A3 while `tests` moves to A2.
    let a3 = w.home.finish(&w.auth, "a3.txt", "A3");
    std::fs::write(&go, "").unwrap();
    let first = support::finish(update);
    first.expect_ok();
    assert_eq!(first.json()["state"], "done", "{}", first.stdout);
    assert!(w.tests_on(&a2) && !w.tests_on(&a3));

    // The next look writes a second update, which goes to A3.
    let second = w.due();
    assert_eq!(second["state"], "done", "{second}");
    let targets: Vec<_> = w
        .updates()
        .iter()
        .map(|row| row["to_commit"].clone())
        .collect();
    assert_eq!(targets, [json!(a2), json!(a3)]);
    assert!(w.tests.workspace.join("a3.txt").is_file());
}

#[test]
fn the_watcher_moves_a_stack_from_the_bottom_up() {
    let w = world();
    w.home.allow_watcher();
    let b1 = w.home.commit(&w.tests.workspace, "@-");
    let docs = w.home.add_child(&w.repo, &w.repo_id, "docs", &w.tests, &b1);
    w.home.finish(&docs, "c1.txt", "C1");
    std::fs::write(docs.workspace.join("draft.txt"), "docs draft\n").unwrap();
    let watcher = w.home.start_watcher();

    // `auth` finishes A2. Only `tests` is behind at first.
    let a2 = w.home.finish(&w.auth, "a2.txt", "A2");
    run_watcher_until(&w.home, &watcher, "tests to move", || {
        (w.state() == "done").then_some(())
    });
    assert!(w.tests_on(&a2));
    assert_eq!(w.updates()[0]["shape"], "move");

    // jj rebuilt `docs` on the moved `tests`, so its folder is stale. The
    // watcher brings its files up to date in the rewritten shape.
    run_watcher_until(&w.home, &watcher, "docs to update", || {
        w.home
            .base_updates(&docs.id)
            .iter()
            .any(|row| row["state"] == "done")
            .then_some(())
    });
    let docs_rows = w.home.base_updates(&docs.id);
    assert_eq!(docs_rows.last().unwrap()["shape"], "rewritten");
    assert!(docs.workspace.join("a2.txt").is_file());
    assert_eq!(
        std::fs::read_to_string(docs.workspace.join("draft.txt")).unwrap(),
        "docs draft\n"
    );
    let status = w.home.jj(&docs.workspace, &["status"]);
    assert!(!status.contains("stale"), "{status}");
}

/// Waits for `found`, moving the fake clock to the end of each wait of
/// the watcher, so its bursts and quiet periods pass at once.
fn run_watcher_until<T>(
    home: &Home,
    watcher: &Watching,
    what: &str,
    mut found: impl FnMut() -> Option<T>,
) -> T {
    wait_for(what, Duration::from_secs(20), || {
        if let Some(value) = found() {
            return Some(value);
        }
        let pid = watcher.id();
        if let Some(until) = home
            .waits()
            .into_iter()
            .find(|wait| wait["pid"] == pid)
            .and_then(|wait| wait["until"].as_i64())
            && until > home.now_ms()
        {
            home.set_clock(until);
        }
        None
    })
}

#[test]
fn the_owners_sync_waits_while_the_agent_works_and_runs_once_it_is_idle() {
    let w = quiet_world();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    assert_eq!(prompt(&w.home, &agent), None);
    // The batch starts a background command, so no batch is safe.
    batch(
        &w.home,
        &agent,
        json!([{"tool_name": "Bash", "tool_input": {"command": "npm test", "run_in_background": true}}]),
    )
    .expect_ok();
    w.home.finish(&w.auth, "a2.txt", "A2");

    // The owner runs `kk sync tests` from a terminal. That is not moment
    // 5, and the agent is in a turn, so nothing moves.
    let refused = w.home.kk_in(&w.repo, &["sync", "tests", "--json"]);
    refused.expect_code(4);
    let error = &refused.json()["error"];
    assert_eq!(error["reason"], "agent_busy", "{error}");
    assert!(
        error["message"].as_str().unwrap().contains("in a turn"),
        "{error}"
    );
    assert_eq!(w.state(), "waiting");
    assert!(!w.tests.workspace.join("a2.txt").exists());

    // The turn ends with the task still listed: the `Stop` is no safe
    // moment, and the agent is not idle either.
    stop(&w.home, &agent, json!([{"id": "tests"}])).expect_ok();
    w.home.kk_in(&w.repo, &["sync", "tests"]).expect_code(4);
    // Once a `Stop` lists nothing, the agent is idle, and that `Stop`
    // already ran the update.
    stop(&w.home, &agent, json!([])).expect_ok();
    assert_eq!(w.state(), "done");
}

#[test]
fn the_owners_sync_of_an_idle_agent_needs_no_quiet_period() {
    let w = world();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    assert_eq!(prompt(&w.home, &agent), None);
    stop(&w.home, &agent, json!([])).expect_ok();
    let a2 = w.home.finish(&w.auth, "a2.txt", "A2");
    // A file changed just now, but the owner asked.
    std::fs::write(w.tests.workspace.join("draft.txt"), "draft\n").unwrap();
    w.home.kk_in(&w.repo, &["sync", "tests"]).expect_ok();
    assert_eq!(w.state(), "done");
    assert!(w.tests_on(&a2));
}

#[test]
fn an_agents_sync_waits_when_background_work_is_unknown() {
    let w = quiet_world();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    assert_eq!(prompt(&w.home, &agent), None);
    // A `Stop` that leaves the list out makes the count unknown, and the
    // next turn does not make it known again.
    stop(&w.home, &agent, Value::Null).expect_ok();
    assert_eq!(prompt(&w.home, &agent), None);
    w.home.finish(&w.auth, "a2.txt", "A2");
    let refused = w.home.kk_env(
        &w.tests.workspace,
        &["sync", "--json"],
        &[("KIKI_THREAD", &w.tests.id)],
    );
    refused.expect_code(4);
    let error = &refused.json()["error"];
    assert_eq!(error["reason"], "background_work");
    assert!(
        error["message"].as_str().unwrap().contains("cannot tell"),
        "{error}"
    );
    assert_eq!(w.state(), "waiting");
}

#[test]
fn without_its_first_prompts_list_of_programs_codex_is_never_taken_as_quiet() {
    let w = quiet_world();
    let agent = w.home.live_agent(&w.tests, "codex");
    assert_eq!(prompt(&w.home, &agent), None);
    // The prompt hook's list of programs below the harness is gone, as if
    // that hook had failed before it wrote one.
    w.home.write_db(|tx| {
        tx.execute(
            "DELETE FROM meta WHERE key = ?1",
            [format!("tools.{}", agent.session_id)],
        )
        .unwrap();
    });
    w.home.finish(&w.auth, "a2.txt", "A2");
    stop(&w.home, &agent, Value::Null).expect_ok();
    assert_eq!(w.state(), "waiting");
    let waits = w.due();
    assert!(
        waits["why"].as_str().unwrap().contains("cannot tell"),
        "{waits}"
    );
    let refused = w.home.kk_env(
        &w.tests.workspace,
        &["sync", "--json"],
        &[("KIKI_THREAD", &w.tests.id)],
    );
    refused.expect_code(4);
    assert_eq!(w.state(), "waiting");
}

#[test]
fn a_batch_whose_call_list_kiki_cannot_read_counts_as_background_work() {
    let w = quiet_world();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    assert_eq!(prompt(&w.home, &agent), None);
    w.home.finish(&w.auth, "a2.txt", "A2");
    // A payload that names its list differently, or drops it, may hide a
    // `run_in_background` call. Kiki cannot tell, so nothing moves.
    let unread = w
        .home
        .agent_hook(&agent, "PostToolBatch", json!({"calls": [edit()]}));
    assert_eq!(context(&unread), None);
    assert_eq!(w.state(), "waiting");
    assert_eq!(context(&batch(&w.home, &agent, json!([edit()]))), None);
    assert_eq!(w.state(), "waiting");
    let session = w.home.rows(&format!(
        "SELECT background FROM sessions WHERE session_id = '{}'",
        agent.session_id
    ));
    assert_eq!(session[0]["background"], Value::Null);
    // A `Stop` that lists nothing makes it known again.
    stop(&w.home, &agent, json!([])).expect_ok();
    assert_eq!(w.state(), "done");
}

/// 14-testing.md, "Catch-up and the watcher": two commands catch up
/// together, and each would start the same update. A second `kk sync`
/// runs in the middle of the first one's look at jj, so the race happens
/// the same way every time. The update and its note happen once.
#[test]
fn two_commands_that_catch_up_together_make_one_update_and_one_note() {
    let w = quiet_world();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    assert_eq!(prompt(&w.home, &agent), None);
    stop(&w.home, &agent, json!([])).expect_ok();
    let a2 = w.home.finish(&w.auth, "a2.txt", "A2");

    // The first read of the first look: the graph of revisions, which
    // also names trunk.
    w.home.jj_fault(
        "race",
        json!({
            "match": ["log", "--no-graph", "--ignore-working-copy"],
            "action": "run",
            "argv": [support::KK_TEST, "sync", "tests"],
        }),
    );
    w.home.kk_in(&w.repo, &["sync", "tests"]).expect_ok();
    let raced = w
        .home
        .jj_calls()
        .into_iter()
        .filter(|call| !call["fault"].is_null())
        .count();
    assert_eq!(raced, 1, "the second kk ran inside the first");

    let rows = w.updates();
    assert_eq!(rows.len(), 1, "{rows:#?}");
    assert_eq!(rows[0]["state"], "done");
    assert!(w.tests_on(&a2));
    let notes = w
        .home
        .rows("SELECT note_id FROM notes WHERE kind = 'update'");
    assert_eq!(notes.len(), 1, "{notes:#?}");
    assert_eq!(w.home.events_of("update_done").len(), 1);
}

/// 14-testing.md, "Catch-up and the watcher": updates are due in `tests`
/// and `docs`. A hook of `tests` starts only its own, `kk ls` starts
/// none, and the watcher starts the rest.
#[test]
fn a_hook_starts_only_its_own_update_and_the_watcher_starts_the_rest() {
    let w = quiet_world();
    let docs = w
        .home
        .add_child(&w.repo, &w.repo_id, "docs", &w.auth, &w.a1);
    let agent = w.home.live_agent(&w.tests, "claude-code");
    assert_eq!(prompt(&w.home, &agent), None);
    let a2 = w.home.finish(&w.auth, "a2.txt", "A2");

    // The turn of `tests` ends: a safe moment for it alone.
    stop(&w.home, &agent, json!([])).expect_ok();
    assert_eq!(w.state(), "done");
    assert!(w.tests_on(&a2));
    let docs_state = |home: &Home| {
        home.base_updates(&docs.id)
            .last()
            .map(|row| row["state"].as_str().unwrap().to_string())
    };
    assert_eq!(docs_state(&w.home).as_deref(), Some("waiting"));

    // A command that only reads starts none.
    w.home.kk_in(&w.repo, &["ls"]).expect_ok();
    assert_eq!(docs_state(&w.home).as_deref(), Some("waiting"));
    assert!(!docs.workspace.join("a2.txt").exists());

    // The watcher's step for `docs` starts the rest.
    let run = w.home.drive(&["due", "docs"]);
    run.expect_ok();
    assert_eq!(run.json()["state"], "done", "{}", run.stdout);
    assert_eq!(docs_state(&w.home).as_deref(), Some("done"));
    assert!(docs.workspace.join("a2.txt").is_file());
}
