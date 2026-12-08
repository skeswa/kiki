//! The harness adapters, end to end: the real `kk launch` starts the
//! scripted harness in Claude Code's or Codex's shape, the harness runs the
//! real `kk hook`, and the tests check what kiki recorded. See
//! `docs/reference/book/13-architecture/harness-adapter.md` and the agent
//! rows of `docs/reference/book/14-testing.md`.
//!
//! The hook shapes come from each harness's documentation, not from runs
//! of the real programs, so the scripted harness follows the book.

mod support;

use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Value, json};
use support::{Home, Thread, wait_for};

const SOON: Duration = Duration::from_secs(10);

fn setup(harness: &str) -> (Home, Thread) {
    let home = Home::new();
    let repo = home.repo("app");
    let repo_id = home.register(&repo);
    let thread = home.add_thread(&repo, &repo_id, "login");
    set_harness(&home, &thread, harness);
    (home, thread)
}

fn set_harness(home: &Home, thread: &Thread, harness: &str) {
    home.write_db(|tx| {
        tx.execute(
            "UPDATE threads SET harness = ?1 WHERE thread_id = ?2",
            [harness, thread.id.as_str()],
        )
        .unwrap();
    });
}

/// Starts the thread's agent and waits for its session-start hook.
/// Returns the harness's session id.
fn start(home: &Home, thread: &Thread) -> String {
    home.drive(&["start", &thread.id]).expect_ok();
    let start = hook_done(home, thread, "SessionStart", 1);
    start["payload"]["session_id"].as_str().unwrap().to_string()
}

/// Waits until the thread's harness has run its `count`th hook for
/// `event`, and returns that log entry. The harness logs a hook after the
/// hook has ended, so kiki's records are written by then.
fn hook_done(home: &Home, thread: &Thread, event: &str, count: usize) -> Value {
    wait_for(&format!("{event} hook number {count}"), SOON, || {
        home.harness_log()
            .into_iter()
            .filter(|entry| {
                entry["kind"] == "hook" && entry["event"] == event && entry["thread"] == *thread.id
            })
            .nth(count - 1)
    })
}

/// The thread's newest session row.
fn session(home: &Home) -> Value {
    home.rows("SELECT * FROM sessions ORDER BY created_at DESC, attempt DESC")
        .remove(0)
}

/// What kiki's hook printed for one harness hook.
fn kiki_output(entry: &Value) -> Value {
    let output = entry["outputs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|output| output["command"].as_str().unwrap().contains(" hook "))
        .unwrap();
    assert_eq!(output["exit_code"], 0, "{output}");
    let stdout = output["stdout"].as_str().unwrap();
    if stdout.is_empty() {
        Value::Null
    } else {
        serde_json::from_str(stdout).unwrap()
    }
}

/// Lets a scripted harness waiting at `{"do": "wait_file"}` go on.
fn go(home: &Home, name: &str) {
    std::fs::write(home.path().join(name), "").unwrap();
}

fn gate(home: &Home, name: &str) -> Value {
    json!({"do": "wait_file", "path": home.path().join(name)})
}

#[test]
fn claude_code_hooks_record_the_session_its_turns_and_its_background_work() {
    let (home, thread) = setup("claude-code");
    home.harness_script(
        &thread.id,
        json!({"steps": [
            {"do": "prompt"},
            {"do": "tool_batch", "calls": [
                {"tool_name": "Bash", "tool_input": {"command": "serve", "run_in_background": true}}
            ]},
            {"do": "background_start", "id": "server"},
            {"do": "stop", "message": "The server runs."},
            {"do": "prompt"},
            {"do": "background_end", "id": "server"},
            {"do": "stop", "message": "Stopped it."},
        ], "then": "exit"}),
    );

    // The session-start hook reports in: the run is `running`, and the
    // agent gets kiki's session-start text.
    let session_id = start(&home, &thread);
    let row = session(&home);
    assert_eq!(row["state"], "running");
    assert_eq!(row["harness_session_id"], session_id.as_str());
    assert_eq!(row["turn"], "idle");
    assert_eq!(row["background"], 0);
    assert_eq!(row["last_hook"], "SessionStart");
    assert_eq!(row["last_hook_at"], home.now_ms());
    let added = kiki_output(&hook_done(&home, &thread, "SessionStart", 1));
    assert_eq!(added["hookSpecificOutput"]["hookEventName"], "SessionStart");
    let text = added["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    for words in [
        "thread login",
        "kk done -m",
        "jj workspace update-stale",
        "kk sync",
        "End by stopping",
        "autonomous",
    ] {
        assert!(text.contains(words), "{words:?} is missing from:\n{text}");
    }
    assert!(text.contains(&thread.workspace.display().to_string()));

    // A prompt starts a turn, and a batch that asked for the background
    // counts as background work.
    home.send_prompt(&session_id, "start the server");
    hook_done(&home, &thread, "UserPromptSubmit", 1);
    assert_eq!(session(&home)["turn"], "working");
    hook_done(&home, &thread, "PostToolBatch", 1);
    let row = session(&home);
    assert_eq!(
        (row["turn"].clone(), row["background"].clone()),
        (json!("working"), json!(1))
    );

    // `Stop` lists the task that still runs, and kiki keeps the message.
    let stop = hook_done(&home, &thread, "Stop", 1);
    assert_eq!(kiki_output(&stop), Value::Null, "kiki added text at Stop");
    let row = session(&home);
    assert_eq!(row["turn"], "finished");
    assert_eq!(row["background"], 1);
    assert_eq!(row["last_hook"], "Stop");
    let result: Value = serde_json::from_str(
        home.rows("SELECT result FROM threads")[0]["result"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(result["last_message"], "The server runs.");
    assert_eq!(result["session_id"], row["session_id"]);

    // The next `Stop` lists nothing, so the count starts again at 0.
    home.send_prompt(&session_id, "stop the server");
    hook_done(&home, &thread, "Stop", 2);
    let row = session(&home);
    assert_eq!(
        (row["turn"].clone(), row["background"].clone()),
        (json!("finished"), json!(0))
    );

    // The harness said goodbye with `SessionEnd`, so once its process is
    // gone, catch-up counts a clean end and not a crash.
    hook_done(&home, &thread, "SessionEnd", 1);
    let row = wait_for("catch-up to end the run", SOON, || {
        home.kk(&["ls"]).expect_ok();
        Some(session(&home)).filter(|row| row["state"] == "ended")
    });
    assert_eq!(row["end_reason"], "ended");
    assert_eq!(row["last_hook"], "SessionEnd");
    assert_eq!(home.events_of("agent_ended").len(), 1);
    assert!(home.events_of("agent_crashed").is_empty());
}

#[test]
fn subagents_are_counted_from_their_start_and_stop() {
    // Provisional answer to issue #6: count subagents with `SubagentStart`
    // and `SubagentStop`.
    let (home, thread) = setup("claude-code");
    home.harness_script(
        &thread.id,
        json!({"steps": [
            {"do": "prompt", "text": "split the work"},
            {"do": "subagent_start", "agent_id": "a1"},
            {"do": "subagent_start", "agent_id": "a2"},
            {"do": "tool_batch", "agent_id": "a1", "calls": []},
            {"do": "subagent_stop", "agent_id": "a1"},
            {"do": "stop", "message": "Waiting for a2."},
            gate(&home, "go"),
            {"do": "subagent_stop", "agent_id": "a2"},
        ], "then": "idle"}),
    );
    start(&home, &thread);

    hook_done(&home, &thread, "SubagentStart", 2);
    assert_eq!(session(&home)["background"], 2);
    // A batch inside a subagent changes neither the count nor the main
    // agent's turn.
    hook_done(&home, &thread, "PostToolBatch", 1);
    let row = session(&home);
    assert_eq!(
        (row["turn"].clone(), row["background"].clone()),
        (json!("working"), json!(2))
    );
    hook_done(&home, &thread, "SubagentStop", 1);
    assert_eq!(session(&home)["background"], 1);

    // `Stop` lists no background task, but a2 still runs.
    hook_done(&home, &thread, "Stop", 1);
    let row = session(&home);
    assert_eq!(
        (row["turn"].clone(), row["background"].clone()),
        (json!("finished"), json!(1))
    );

    go(&home, "go");
    hook_done(&home, &thread, "SubagentStop", 2);
    assert_eq!(session(&home)["background"], 0);
    let started: Vec<Value> = home
        .events_of("subagent_started")
        .iter()
        .map(|event| {
            serde_json::from_str::<Value>(event["detail"].as_str().unwrap()).unwrap()["agent_id"]
                .clone()
        })
        .collect();
    assert_eq!(started, [json!("a1"), json!("a2")]);
    assert!(
        home.events_of("subagent_started")
            .iter()
            .all(|event| event["level"] == "silent")
    );
}

#[test]
fn a_permission_prompt_and_a_usage_limit_block_the_agent_until_its_next_turn() {
    let (home, thread) = setup("claude-code");
    home.write_config("[accounts]\nlimited_for = \"1h\"\n");
    home.harness_script(
        &thread.id,
        json!({"steps": [
            {"do": "prompt", "text": "go"},
            {"do": "notification", "notification_type": "permission_prompt"},
            {"do": "notification", "notification_type": "permission_prompt"},
            gate(&home, "answered"),
            {"do": "tool_batch", "calls": []},
            {"do": "stop_failure", "error": "rate_limit", "message": "You have hit your limit"},
            gate(&home, "reset"),
            {"do": "prompt", "text": "continue"},
            {"do": "stop", "message": "Done."},
            {"do": "notification", "notification_type": "idle_prompt"},
        ], "then": "idle"}),
    );
    start(&home, &thread);

    // Waiting on a permission prompt is `blocked`, with one loud event
    // however often the harness repeats it.
    hook_done(&home, &thread, "Notification", 2);
    assert_eq!(session(&home)["turn"], "blocked");
    let blocked = home.events_of("agent_blocked");
    assert_eq!(blocked.len(), 1);
    assert_eq!(blocked[0]["level"], "loud");
    assert_eq!(blocked[0]["thread_id"], thread.id.as_str());

    // A mistake in the settings file must not lose the usage limit: the
    // hook uses the good values and the defaults for the rest.
    home.write_config("[accounts]\nlimited_for = \"1h\"\nhandoff = 7\n");

    // The next hook of the turn clears it.
    go(&home, "answered");
    hook_done(&home, &thread, "PostToolBatch", 1);
    assert_eq!(session(&home)["turn"], "working");

    // A usage limit blocks the agent and marks the account for
    // `[accounts] limited_for`.
    hook_done(&home, &thread, "StopFailure", 1);
    home.write_config("[accounts]\nlimited_for = \"1h\"\n");
    let row = session(&home);
    assert_eq!(row["turn"], "blocked");
    assert_eq!(row["stop_error"], "rate_limit");
    let marks = home.rows("SELECT * FROM account_limits");
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0]["harness"], "claude-code");
    assert_eq!(marks[0]["account"], "default");
    assert_eq!(marks[0]["seen_at"], home.now_ms());
    assert_eq!(marks[0]["until"], home.now_ms() + 3_600_000);
    assert_eq!(marks[0]["session_id"], row["session_id"]);
    // It is one loud `usage_limit` event. Kiki moved nothing, and with one
    // account there is no other to move to.
    let limited = home.events_of("usage_limit");
    assert_eq!(limited.len(), 1);
    assert_eq!(limited[0]["level"], "loud");
    let detail: Value = serde_json::from_str(limited[0]["detail"].as_str().unwrap()).unwrap();
    assert_eq!(detail["moved"], false);
    assert_eq!(detail["next"], json!([]));
    assert_eq!(home.events_of("agent_blocked").len(), 1);

    // A new turn clears the error, and a turn that ends well lifts the
    // mark.
    go(&home, "reset");
    hook_done(&home, &thread, "UserPromptSubmit", 2);
    let row = session(&home);
    assert_eq!(
        (row["turn"].clone(), row["stop_error"].clone()),
        (json!("working"), Value::Null)
    );
    hook_done(&home, &thread, "Stop", 1);
    assert!(home.rows("SELECT * FROM account_limits").is_empty());

    // A notice that is not a permission prompt is not recorded, so `Stop`
    // stays the last hook, as the idle rules need.
    hook_done(&home, &thread, "Notification", 3);
    let row = session(&home);
    assert_eq!(
        (row["turn"].clone(), row["last_hook"].clone()),
        (json!("finished"), json!("Stop"))
    );
    assert_eq!(home.events_of("agent_blocked").len(), 1);
}

#[test]
fn a_crashed_harness_is_not_taken_for_one_that_ended() {
    let (home, thread) = setup("claude-code");
    home.harness_script(
        &thread.id,
        json!({"steps": [{"do": "prompt", "text": "go"}, {"do": "crash"}]}),
    );
    start(&home, &thread);
    hook_done(&home, &thread, "UserPromptSubmit", 1);
    let row = wait_for("catch-up to end the run", SOON, || {
        home.kk(&["ls"]).expect_ok();
        Some(session(&home)).filter(|row| row["state"] == "ended")
    });
    assert_eq!(row["end_reason"], "crashed");
    assert_eq!(home.events_of("agent_crashed").len(), 1);
}

#[test]
fn codex_hooks_come_from_its_account_home_and_record_the_same_way() {
    let (home, thread) = setup("codex");
    home.harness_script(
        &thread.id,
        json!({"steps": [
            {"do": "prompt", "text": "add the cart"},
            {"do": "tool_use", "tool_name": "shell"},
            {"do": "permission_request", "tool_name": "shell"},
            gate(&home, "approved"),
            {"do": "tool_use", "tool_name": "shell"},
            {"do": "stop", "message": "Added the cart."},
        ], "then": "exit"}),
    );
    let session_id = start(&home, &thread);

    // Provisional answer to issue #7: Codex runs under a generated
    // `CODEX_HOME` for its account, `default` included, which holds kiki's
    // hooks. `~/.codex` is never made or changed.
    let codex_home = home.state_dir().join("accounts/codex/default");
    let harness = &home.harness_starts()[0];
    assert_eq!(harness["env"]["CODEX_HOME"], json!(codex_home));
    assert!(
        harness["env"]
            .get("CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG")
            .is_none()
    );
    let hooks: Value =
        serde_json::from_slice(&std::fs::read(codex_home.join("hooks.json")).unwrap()).unwrap();
    let events: Vec<&String> = hooks["hooks"].as_object().unwrap().keys().collect();
    for event in [
        "SessionStart",
        "UserPromptSubmit",
        "PostToolUse",
        "PermissionRequest",
        "Stop",
        "SessionEnd",
    ] {
        assert!(
            events.iter().any(|name| *name == event),
            "{event} is not hooked"
        );
    }
    assert!(!home.path().join(".codex").exists());
    assert!(!thread.workspace.join(".codex").exists());

    let row = session(&home);
    assert_eq!(row["harness_session_id"], session_id.as_str());
    assert_eq!(row["state"], "running");
    let added = kiki_output(&hook_done(&home, &thread, "SessionStart", 1));
    assert!(
        added["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
            .contains("thread login")
    );

    hook_done(&home, &thread, "PostToolUse", 1);
    assert_eq!(session(&home)["turn"], "working");
    // Codex's `PermissionRequest` is only watched, and gets no answer.
    let request = hook_done(&home, &thread, "PermissionRequest", 1);
    assert_eq!(kiki_output(&request), Value::Null);
    assert_eq!(session(&home)["turn"], "blocked");
    let blocked = home.events_of("agent_blocked");
    assert_eq!(blocked.len(), 1);

    go(&home, "approved");
    hook_done(&home, &thread, "PostToolUse", 2);
    assert_eq!(session(&home)["turn"], "working");
    // Codex lists no background tasks at `Stop`, so the count is unknown.
    hook_done(&home, &thread, "Stop", 1);
    let row = session(&home);
    assert_eq!(
        (row["turn"].clone(), row["background"].clone()),
        (json!("finished"), Value::Null)
    );

    hook_done(&home, &thread, "SessionEnd", 1);
    let row = wait_for("catch-up to end the run", SOON, || {
        home.kk(&["ls"]).expect_ok();
        Some(session(&home)).filter(|row| row["state"] == "ended")
    });
    assert_eq!(row["end_reason"], "ended");
}

#[test]
fn codex_hooks_stay_byte_for_byte_the_same_so_one_trust_covers_every_thread() {
    // Codex runs a hook only after you trust its exact definition. A file
    // that changed would need trusting again.
    let (home, first) = setup("codex");
    home.harness_script("default", json!({"steps": [], "then": "idle"}));
    start(&home, &first);
    let hooks = home.state_dir().join("accounts/codex/default/hooks.json");
    let before = std::fs::read(&hooks).unwrap();
    let written = std::fs::metadata(&hooks).unwrap().modified().unwrap();

    let repo = home.path().join("app");
    let repo_id = home.rows("SELECT repo_id FROM repos")[0]["repo_id"]
        .as_str()
        .unwrap()
        .to_string();
    let second = home.add_thread(&repo, &repo_id, "cart");
    set_harness(&home, &second, "codex");
    start(&home, &second);
    assert_eq!(std::fs::read(&hooks).unwrap(), before);
    assert_eq!(
        std::fs::metadata(&hooks).unwrap().modified().unwrap(),
        written
    );
    // `kk hook` learns the thread from `KIKI_THREAD`, not from the file.
    let starts = home.harness_starts();
    assert_eq!(starts[1]["env"]["KIKI_THREAD"], second.id.as_str());
}

#[test]
fn claude_code_gets_its_hooks_from_a_settings_file_for_this_launch_only() {
    let (home, thread) = setup("claude-code");
    start(&home, &thread);
    let settings = home
        .state_dir()
        .join("threads")
        .join(&thread.id)
        .join("claude-settings.json");
    let harness = &home.harness_starts()[0];
    let args: Vec<&str> = harness["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|arg| arg.as_str().unwrap())
        .collect();
    let at = args.iter().position(|arg| *arg == "--settings").unwrap();
    assert_eq!(PathBuf::from(args[at + 1]), settings);
    // `reviewed` is Claude Code's `auto`, and kiki always passes the mode.
    let at = args
        .iter()
        .position(|arg| *arg == "--permission-mode")
        .unwrap();
    assert_eq!(args[at + 1], "auto");

    let file: Value = serde_json::from_slice(&std::fs::read(&settings).unwrap()).unwrap();
    let hooks = file["hooks"].as_object().unwrap();
    for event in [
        "SessionStart",
        "UserPromptSubmit",
        "PostToolBatch",
        "Stop",
        "StopFailure",
        "Notification",
        "SubagentStart",
        "SubagentStop",
        "SessionEnd",
    ] {
        assert!(hooks.contains_key(event), "{event} is not hooked");
    }
    // The prompt hook may wait for moving files, so it gets 120 seconds.
    assert_eq!(hooks["UserPromptSubmit"][0]["hooks"][0]["timeout"], 120);
    // No hook runs before a tool, so none can stop one.
    assert!(!hooks.contains_key("PreToolUse"));
    // Your own settings stay as they are.
    assert!(!home.path().join(".claude").exists());
    assert!(!thread.workspace.join(".claude").exists());
}

#[test]
fn a_harness_with_the_wrong_account_folder_is_recorded_and_left_running() {
    let (home, thread) = setup("claude-code");
    let session_id = start(&home, &thread);
    // The real start had the right folder: none, for `default`.
    assert!(home.events_of("wrong_account_folder").is_empty());

    // The same session starts again, as after a compaction, with a folder
    // that is not its account's.
    let payload = json!({
        "session_id": session_id,
        "hook_event_name": "SessionStart",
        "source": "compact",
        "cwd": thread.workspace,
    });
    let env = [
        ("KIKI_THREAD", thread.id.as_str()),
        ("CLAUDE_CONFIG_DIR", "/elsewhere/.claude"),
    ];
    for _ in 0..2 {
        let run = home.hook(&thread.workspace, "SessionStart", &payload, &env);
        run.expect_ok();
        assert!(run.stdout.contains("additionalContext"), "{}", run.stdout);
    }
    let wrong = home.events_of("wrong_account_folder");
    assert_eq!(wrong.len(), 1, "one event for each run");
    let detail: Value = serde_json::from_str(wrong[0]["detail"].as_str().unwrap()).unwrap();
    assert_eq!(detail["found"], "/elsewhere/.claude");
    assert_eq!(detail["account"], "default");
    assert_eq!(detail["wanted"], Value::Null);
    // Kiki ends nothing by itself.
    assert_eq!(session(&home)["state"], "running");
    let pid = session(&home)["pid"].as_i64().unwrap();
    assert!(support::process_exists(pid));
}

#[test]
fn a_hook_from_another_conversation_changes_nothing() {
    let (home, thread) = setup("claude-code");
    start(&home, &thread);
    let before = session(&home);

    let payload = json!({
        "session_id": "someone-else",
        "hook_event_name": "Stop",
        "last_assistant_message": "not this run",
        "background_tasks": [],
        "stop_hook_active": false,
    });
    let run = home.hook(
        &thread.workspace,
        "Stop",
        &payload,
        &[("KIKI_THREAD", &thread.id)],
    );
    run.expect_ok();
    assert!(run.stdout.is_empty() && run.stderr.is_empty());
    assert_eq!(session(&home), before);
    assert_eq!(
        home.rows("SELECT result FROM threads")[0]["result"],
        Value::Null
    );

    // Without `KIKI_THREAD` a hook is not one of kiki's agents at all.
    let run = home.hook(&thread.workspace, "Stop", &payload, &[]);
    run.expect_ok();
    assert_eq!(session(&home), before);
}

#[test]
fn a_hook_whose_input_stays_open_records_its_event_and_returns() {
    let (home, thread) = setup("claude-code");
    let session_id = start(&home, &thread);
    let payload = json!({
        "session_id": session_id,
        "hook_event_name": "UserPromptSubmit",
        "prompt": "go on",
    });
    // The details are written, but the input is never closed.
    let mut command = home.command(support::KK_TEST);
    command
        .args(["hook", "UserPromptSubmit"])
        .current_dir(&thread.workspace)
        .env("KIKI_THREAD", &thread.id)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = support::Stray(command.spawn().unwrap());
    let mut input = child.0.stdin.take().unwrap();
    use std::io::Write;
    input.write_all(payload.to_string().as_bytes()).unwrap();
    input.flush().unwrap();

    let status = wait_for("the hook to return", SOON, || child.0.try_wait().unwrap());
    assert!(status.success());
    assert_eq!(session(&home)["turn"], "working");
    drop(input);
}
