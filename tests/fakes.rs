//! Tests of the test kit's fakes. Each fake must be able to show the hard
//! cases in `docs/reference/book/14-testing.md#fakes`, and must follow the
//! book's shapes so the real adapters can read it. These tests drive each
//! fake through kiki's real adapter for it, so they also cover the
//! adapters' command lines and parsing.

use crate::support;

use std::path::Path;
use std::time::Duration;

use kiki::outside::harness::{HookKind, LaunchSpec, Permissions, WakeRoute, hook_definition};
use kiki::outside::processes::{Lookup, Signal, Signalled};
use kiki::outside::rex::ServerSpec;
use kiki::outside::{
    ClaudeCode, Codex, CommandNotifier, GhCli, GitHub, Harness, Liveness, Notification, Notifier,
    NotifyLevel, OsProcesses, ProcessId, Processes, ProgramCall, Rex, RexCli, RexError,
    run_program,
};
use serde_json::{Value, json};
use support::{Home, wait_for};

const SOON: Duration = Duration::from_secs(5);

#[test]
fn scratch_repos_have_a_real_trunk_and_jj_gives_the_same_ids_every_run() {
    let homes = [Home::new(), Home::new()];
    let mut seen = Vec::new();
    for home in &homes {
        let repo = home.repo("app");
        // Trunk is a real commit on main@origin, not the root.
        let trunk = home.jj(
            &repo,
            &["log", "--no-graph", "-r", "trunk()", "-T", "description"],
        );
        assert_eq!(trunk.trim(), "T0: start the app");
        assert_eq!(
            std::fs::read_to_string(repo.join("src/app.txt")).unwrap(),
            "one\ntwo\nthree\n"
        );

        // Commit times follow the fake clock.
        home.set_clock(1_800_000_000_000);
        std::fs::write(repo.join("b.txt"), "b\n").unwrap();
        home.jj(&repo, &["commit", "-m", "A1: add b"]);
        let log = home.jj(
            &repo,
            &[
                "log",
                "--no-graph",
                "-r",
                "@-",
                "-T",
                r#"change_id ++ " " ++ commit_id ++ " " ++ committer.timestamp().utc().format("%s")"#,
            ],
        );
        assert!(log.trim().ends_with("1800000000"), "{log}");
        seen.push(log);
    }
    // Two homes that ran the same commands have the same ids.
    assert_eq!(seen[0], seen[1]);
}

#[test]
fn the_jj_shim_breaks_one_call_on_demand() {
    let home = Home::new();
    let repo = home.repo("app");
    home.jj_fault(
        "a",
        json!({"match": ["describe"], "action": "fail", "exit_code": 3, "stderr": "lost"}),
    );
    home.jj_fault(
        "b",
        json!({"match": ["new"], "action": "flip_byte", "path": repo.join("src/app.txt")}),
    );

    let mut command = home.command(home.layout().program("jj"));
    command.args(["describe", "-m", "x"]).current_dir(&repo);
    let failed = support::Run::of(command);
    assert_eq!(failed.code, Some(3));
    assert!(failed.stderr.contains("lost"));
    // The fault was used once; the same call now works.
    home.jj(&repo, &["describe", "-m", "x"]);

    home.jj(&repo, &["new"]);
    assert_eq!(
        std::fs::read_to_string(repo.join("src/app.txt")).unwrap(),
        "nne\ntwo\nthree\n",
        "one byte changed after jj ended"
    );
    let calls = home.jj_calls();
    assert!(
        calls
            .iter()
            .any(|call| call["code"] == 3 && call["fault"]["action"] == "fail")
    );
}

#[test]
fn real_process_facts_name_a_process_by_number_and_start_time() {
    let processes = OsProcesses;
    let dir = Home::new();
    let mut child = std::process::Command::new("/bin/sleep")
        .arg("30")
        .current_dir(dir.path())
        .spawn()
        .unwrap();
    let pid = child.id() as i32;

    let Lookup::Found(info) = processes.lookup(pid) else {
        panic!("a running child can be read");
    };
    assert_eq!(info.parent, std::process::id() as i32);
    assert!(info.id.start_time > 0);
    assert_eq!(processes.liveness(info.id), Liveness::Running);
    assert_eq!(
        processes.cwd(pid).map(|cwd| cwd.canonicalize().unwrap()),
        Some(dir.path().canonicalize().unwrap())
    );
    assert_eq!(
        processes.args(pid).unwrap(),
        vec!["/bin/sleep".to_string(), "30".to_string()]
    );
    assert!(
        processes
            .children(std::process::id() as i32)
            .contains(&info.id)
    );
    assert!(processes.boot_time().unwrap() < info.id.start_time);

    // The same number with another start time is another process: kiki
    // calls it gone and sends it nothing.
    let reused = ProcessId {
        pid,
        start_time: info.id.start_time - 1,
    };
    assert_eq!(processes.liveness(reused), Liveness::Gone);
    assert_eq!(
        processes.signal(reused, Signal::Kill),
        Signalled::AlreadyGone
    );
    assert_eq!(processes.liveness(info.id), Liveness::Running);

    assert_eq!(
        processes.signal(info.id, Signal::Terminate),
        Signalled::Sent
    );
    // Dead but not yet cleared away by this test: a zombie counts as gone.
    wait_for("the child to end", SOON, || {
        (processes.liveness(info.id) == Liveness::Gone).then_some(())
    });
    child.wait().unwrap();
    assert_eq!(processes.lookup(pid), Lookup::Missing);

    // A detached program leads its own session.
    let detached = processes
        .spawn_detached(&ProgramCall::new("/bin/sleep").arg("30"), None)
        .unwrap();
    let Lookup::Found(info) = processes.lookup(detached.pid) else {
        panic!("the detached program can be read");
    };
    assert_eq!(info.session, Some(detached.pid));
    assert_eq!(processes.signal(detached, Signal::Kill), Signalled::Sent);
}

fn server_spec(home: &Home) -> ServerSpec {
    // A short folder, because a socket path may hold at most 104 bytes.
    let dir = home.path().join("r");
    std::fs::create_dir_all(&dir).unwrap();
    ServerSpec {
        socket: dir.join("s.sock"),
        state_dir: dir.join("state"),
        config: dir.join("init.lua"),
        env: home
            .env()
            .into_iter()
            .map(|(key, value)| (key, value.to_string_lossy().into_owned()))
            .collect(),
        log: Some(dir.join("server.log")),
    }
}

#[test]
fn the_fake_rex_server_runs_terminals_and_misbehaves_on_demand() {
    let home = Home::new();
    let rex = RexCli::new(home.layout().program("rex"));
    let spec = server_spec(&home);
    let pid = rex.start_server(&spec).unwrap();
    let mut control = wait_for("the server's socket", SOON, || {
        rex.connect(&spec.socket, SOON).ok()
    });
    assert_eq!(control.peer_pid(), Some(pid));
    assert_eq!(control.welcome()["api_revision"], 24);
    let status = control.call("server.status", json!({})).unwrap();
    assert_eq!(status["pid"], pid);
    let instance = status["instance_id"].as_str().unwrap().to_string();
    // The server was started with exactly the arguments kiki builds.
    let starts = support::read_lines(&home.layout().rex().join("starts.jsonl"));
    assert_eq!(
        starts[0]["args"].as_array().unwrap().len(),
        rex.server_command(&spec).len()
    );

    let work = home.path().join("w");
    std::fs::create_dir_all(&work).unwrap();
    let terminal = |cwd: &Path, command: &[&str]| {
        json!({"label": "app/login", "initial_windows": [{"window_label": "agent", "layout": {"block": {
            "flavor": "com.superlogical.terminal.shell", "label": "agent",
            "options": {"command": command, "cwd": cwd, "shell": "none", "login": false},
        }}}]})
    };
    let script = "pwd > out.txt; echo \"$REX_BLOCK\" >> out.txt; exec /bin/sleep 30";
    let created = control
        .call(
            "session.create",
            terminal(&work, &["/bin/sh", "-c", script]),
        )
        .unwrap();
    let session = created["session_id"].as_str().unwrap().to_string();
    let block = created["initial_windows"][0]["block_ids"][0]
        .as_str()
        .unwrap()
        .to_string();
    let out = wait_for("the terminal's program", SOON, || {
        std::fs::read_to_string(work.join("out.txt"))
            .ok()
            .filter(|text| text.lines().count() == 2)
    });
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        Path::new(lines[0]).canonicalize().unwrap(),
        work.canonicalize().unwrap()
    );
    assert_eq!(lines[1], block);
    let blocks = control
        .call("session.list_blocks", json!({"session_id": session}))
        .unwrap();
    assert_eq!(blocks["blocks"].as_array().unwrap().len(), 1);

    // Closing the block hangs up its program. The session stays, empty.
    control
        .call(
            "block.close",
            json!({"session_id": session, "block_id": block}),
        )
        .unwrap();
    let blocks = control
        .call("session.list_blocks", json!({"session_id": session}))
        .unwrap();
    assert_eq!(blocks["blocks"], json!([]));
    let sessions = control.call("session.list", json!({})).unwrap();
    assert_eq!(sessions["sessions"].as_array().unwrap().len(), 1);

    // A missing program fails the whole call and leaves no session.
    let missing = control.call("session.create", terminal(&work, &["/no/such/program"]));
    assert!(
        matches!(missing, Err(RexError::Refused { ref message, .. }) if message.contains("posix_spawn")),
        "{missing:?}"
    );
    // A missing folder starts the program in the home folder.
    control
        .call(
            "session.create",
            terminal(
                &home.path().join("gone"),
                &["/bin/sh", "-c", "pwd > where.txt"],
            ),
        )
        .unwrap();
    wait_for("the program in the home folder", SOON, || {
        home.path().join("where.txt").exists().then_some(())
    });

    // A lost reply after a successful create: the call times out, but the
    // session exists. Labels may repeat.
    home.rex_fault(
        "lost",
        json!({"method": "session.create", "action": "drop_reply"}),
    );
    let mut impatient = rex
        .connect(&spec.socket, Duration::from_millis(300))
        .unwrap();
    let lost = impatient.call("session.create", terminal(&work, &["/usr/bin/true"]));
    assert!(matches!(lost, Err(RexError::TimedOut { .. })), "{lost:?}");
    let sessions = control.call("session.list", json!({})).unwrap();
    let labels: Vec<&Value> = sessions["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|session| &session["label"])
        .collect();
    assert_eq!(labels.len(), 3);
    assert!(labels.iter().all(|label| *label == "app/login"));

    // Every request was recorded, and none typed into a terminal.
    let methods: Vec<String> = home
        .rex_requests()
        .iter()
        .map(|request| request["method"].as_str().unwrap().to_string())
        .collect();
    assert!(methods.iter().filter(|m| *m == "session.create").count() >= 4);
    assert!(
        !methods
            .iter()
            .any(|m| m == "block.event" || m.ends_with(".write"))
    );

    // Stopping removes the socket. A restarted server is a new instance.
    control.call("server.stop", json!({})).unwrap();
    wait_for("the old server to end", SOON, || {
        (!spec.socket.exists()).then_some(())
    });
    std::fs::write(home.layout().rex().join("reuse-ids"), "").unwrap();
    rex.start_server(&spec).unwrap();
    let mut control = wait_for("the new socket", SOON, || {
        rex.connect(&spec.socket, SOON).ok()
    });
    let status = control.call("server.status", json!({})).unwrap();
    assert_ne!(status["instance_id"], instance.as_str());
    assert_eq!(status["session_count"], 0);
    let created = control
        .call("session.create", json!({"label": "again"}))
        .unwrap();
    assert_eq!(
        created["session_id"], "session:1",
        "ids restart, as if reused"
    );
}

fn launch_spec(home: &Home, kk: &Path, workspace: &Path) -> LaunchSpec {
    LaunchSpec {
        kk: kk.to_path_buf(),
        thread_id: "thread-1".to_string(),
        workspace: workspace.to_path_buf(),
        state_dir: home.state_dir(),
        permissions: Permissions::Reviewed,
        account: "default".to_string(),
        accounts_listed: 1,
        extra_args: Vec::new(),
    }
}

/// A stand-in for `kk` that records each hook. At the first `Stop` it
/// continues the turn; the first `kk hook wait` wakes the agent.
const RECORDER: &str = r#"#!/bin/sh
dir="$(dirname "$0")"
payload="$(cat)"
printf '%s\t%s\n' "$2" "$payload" >> "$dir/hooks.tsv"
if [ "$2" = "Stop" ] && [ ! -e "$dir/continued" ]; then
  : > "$dir/continued"
  printf '{"hookSpecificOutput":{"hookEventName":"Stop","additionalContext":"finish first"}}'
fi
if [ "$2" = "wait" ] && [ ! -e "$dir/woken" ]; then
  : > "$dir/woken"
  printf 'wake up: message m-1' >&2
  exit 2
fi
exit 0
"#;

fn recorder(home: &Home) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let dir = home.path().join("rec");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("kk");
    std::fs::write(&path, RECORDER).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// Each `(event, payload)` the recorder saw.
fn recorded(kk: &Path) -> Vec<(String, Value)> {
    std::fs::read_to_string(kk.with_file_name("hooks.tsv"))
        .unwrap_or_default()
        .lines()
        .map(|line| {
            let (event, payload) = line.split_once('\t').unwrap();
            (event.to_string(), serde_json::from_str(payload).unwrap())
        })
        .collect()
}

#[test]
fn the_scripted_harness_plays_claude_code_through_the_real_adapter() {
    let home = Home::new();
    let workspace = home.path().join("app-kiki-login");
    std::fs::create_dir_all(&workspace).unwrap();
    let kk = recorder(&home);
    let adapter = ClaudeCode::new(home.layout().program("claude"));
    let spec = launch_spec(&home, &kk, &workspace);
    adapter.settings(&spec).unwrap();
    home.harness_script(
        "app-kiki-login",
        json!({"steps": [
            {"do": "prompt"},
            {"do": "write", "path": "a.txt", "text": "hi\n"},
            {"do": "tool_batch", "calls": [{"tool_name": "Bash", "tool_input": {"run_in_background": true}}]},
            {"do": "background_start", "id": "server"},
            {"do": "tool_batch", "calls": [], "agent_id": "sub-1"},
            {"do": "stop", "message": "Wrote a.txt"},
            {"do": "background_end", "id": "server"},
            {"do": "prompt"},
            {"do": "stop_failure", "error": "rate_limit"},
            {"do": "notification", "notification_type": "permission_prompt"},
            {"do": "exit"},
        ]}),
    );

    let mut call = adapter.launch(&spec, Some("add a.txt"));
    call.clear_env = true;
    call.set_env.extend(
        home.env()
            .into_iter()
            .map(|(key, value)| (key, value.to_string_lossy().into_owned())),
    );
    let output = run_program(&call, None, Some(SOON)).unwrap();
    assert!(output.success(), "{}", output.stderr_text());
    assert_eq!(
        std::fs::read_to_string(workspace.join("a.txt")).unwrap(),
        "hi\n"
    );

    // The hooks ran in order, with payloads the real adapter reads.
    let hooks = recorded(&kk);
    let events: Vec<&str> = hooks.iter().map(|(event, _)| event.as_str()).collect();
    assert_eq!(
        events,
        [
            "SessionStart",
            "UserPromptSubmit",
            "PostToolBatch",
            "PostToolBatch",
            "Stop",
            "Stop",
            "wait",
            "StopFailure",
            "Notification",
            "SessionEnd"
        ]
    );
    let parsed: Vec<HookKind> = hooks
        .iter()
        .filter(|(event, _)| event != "wait")
        .map(|(event, payload)| {
            let parsed = adapter
                .parse_hook(event, payload.to_string().as_bytes())
                .unwrap();
            // The harness reports the folder with links resolved, as
            // `/private/tmp` for `/tmp` on macOS.
            assert_eq!(
                parsed.cwd.map(|cwd| cwd.canonicalize().unwrap()),
                Some(workspace.canonicalize().unwrap())
            );
            assert_eq!(parsed.permission_mode.as_deref(), Some("auto"));
            parsed.kind
        })
        .collect();
    assert_eq!(
        parsed[1],
        HookKind::PromptSubmitted {
            prompt: "add a.txt".to_string()
        }
    );
    assert_eq!(
        parsed[2],
        HookKind::ToolBatchEnded {
            background_calls: Some(1)
        }
    );
    assert_eq!(hooks[3].1["agent_id"], "sub-1");
    // The first Stop was continued; the second says so and lists the task.
    assert_eq!(
        parsed[4],
        HookKind::Stopped {
            last_message: Some("Wrote a.txt".to_string()),
            background_tasks: Some(1),
            continued: false
        }
    );
    assert!(matches!(
        parsed[5],
        HookKind::Stopped {
            continued: true,
            ..
        }
    ));
    assert_eq!(
        parsed[6],
        HookKind::StopFailed {
            error: Some("rate_limit".to_string())
        }
    );

    // The waiting hook's exit 2 started a turn with no prompt event.
    let log = home.harness_log();
    let start = log.iter().find(|entry| entry["kind"] == "start").unwrap();
    assert_eq!(start["env"]["KIKI_THREAD"], "thread-1");
    assert!(start["env"].get("CLAUDE_CONFIG_DIR").is_none());
    assert!(
        log.iter()
            .any(|entry| entry["kind"] == "woken" && entry["text"] == "wake up: message m-1")
    );
    assert!(log.iter().any(|entry| entry["kind"] == "continued"));
}

#[test]
fn the_scripted_harness_plays_codex_and_its_account_commands() {
    let home = Home::new();
    let workspace = home.path().join("app-kiki-cart");
    std::fs::create_dir_all(&workspace).unwrap();
    let kk = recorder(&home);
    let adapter = Codex::new(home.layout().program("codex"));
    let spec = launch_spec(&home, &kk, &workspace);
    adapter.settings(&spec).unwrap();
    home.harness_script(
        "app-kiki-cart",
        json!({"steps": [
            {"do": "prompt"},
            {"do": "tool_use", "tool_name": "shell"},
            {"do": "stop", "message": "first"},
            {"do": "prompt"},
            {"do": "stop", "message": "second"},
        ], "then": "exit"}),
    );
    let mut call = adapter.launch(&spec, None);
    call.clear_env = true;
    call.set_env.extend(
        home.env()
            .into_iter()
            .map(|(key, value)| (key, value.to_string_lossy().into_owned())),
    );
    // `default` is your own `~/.codex`, so `CODEX_HOME` is unset.
    assert!(adapter.account_folder(&spec.state_dir, "default").is_none());
    assert!(call.remove_env.contains(&"CODEX_HOME".to_string()));
    // The fake Codex runs the hooks only once the account trusts them.
    std::fs::create_dir_all(home.layout().harness()).unwrap();
    std::fs::write(
        home.layout().harness().join("codex-trust.json"),
        json!({"default": [hook_definition(&kk)]}).to_string(),
    )
    .unwrap();
    let mut harness = call.command();
    harness
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null());
    let mut harness = harness.spawn().unwrap();

    // Prompts arrive through the inbox; `codex queue` puts one there.
    let session = wait_for("the session to start", SOON, || {
        recorded(&kk)
            .first()
            .and_then(|(_, payload)| payload["session_id"].as_str().map(str::to_string))
    });
    home.send_prompt(&session, "do the cart");
    wait_for("the first stop", SOON, || {
        recorded(&kk)
            .iter()
            .any(|(event, _)| event == "Stop")
            .then_some(())
    });
    // A wake by Codex's own route, `codex queue`.
    assert_eq!(
        adapter.wake(None, &session, "and the tests").unwrap(),
        WakeRoute::Queued
    );
    assert!(harness.wait().unwrap().success());

    let hooks = recorded(&kk);
    let prompts: Vec<&Value> = hooks
        .iter()
        .filter(|(event, _)| event == "UserPromptSubmit")
        .map(|(_, payload)| &payload["prompt"])
        .collect();
    assert_eq!(prompts, ["do the cart", "and the tests"]);
    let stop = hooks.iter().find(|(event, _)| event == "Stop").unwrap();
    // Codex lists no background tasks at Stop.
    assert_eq!(
        adapter
            .parse_hook("Stop", stop.1.to_string().as_bytes())
            .unwrap()
            .kind,
        HookKind::Stopped {
            last_message: Some("first".to_string()),
            background_tasks: None,
            continued: false
        }
    );
    assert!(hooks.iter().any(|(event, _)| event == "PostToolUse"));

    // Signed in unless the test says otherwise.
    let claude = ClaudeCode::new(home.layout().program("claude"));
    let second = home.state_dir().join("accounts/claude-code/second");
    assert!(claude.signed_in(Some(&second)).unwrap());
    std::fs::write(
        home.layout().harness().join("auth.json"),
        json!({second.display().to_string(): false}).to_string(),
    )
    .unwrap();
    assert!(!claude.signed_in(Some(&second)).unwrap());
    assert!(claude.signed_in(None).unwrap());
}

#[test]
fn the_fake_gh_and_notifier_record_calls_and_fail_on_demand() {
    let home = Home::new();
    let repo = home.repo("app");
    let gh = GhCli::new(home.layout().program("gh"));

    assert_eq!(gh.find_pr(&repo, "login").unwrap(), None);
    let opened = gh
        .create_pr(&repo, "login", "main", "Add login", "Body")
        .unwrap();
    assert_eq!((opened.number, opened.state.as_str()), (1, "OPEN"));
    // A lost reply: asking again finds the same pull request.
    assert_eq!(gh.find_pr(&repo, "login").unwrap(), Some(opened));
    let calls = home.gh_calls();
    assert_eq!(calls[1]["args"][0], "pr");
    assert_eq!(calls[1]["args"][1], "create");

    // A test marks it merged by editing the fake's file.
    let prs = home.layout().gh().join("prs.json");
    let mut all: Value = serde_json::from_slice(&std::fs::read(&prs).unwrap()).unwrap();
    all[0]["state"] = "MERGED".into();
    all[0]["mergeCommit"] = json!({"oid": "abc123"});
    std::fs::write(&prs, all.to_string()).unwrap();
    let merged = gh.find_pr(&repo, "login").unwrap().unwrap();
    assert_eq!(merged.merge_commit.as_deref(), Some("abc123"));

    std::fs::write(home.layout().gh().join("offline"), "").unwrap();
    assert!(gh.find_pr(&repo, "login").is_err());

    let notifier = CommandNotifier::new(vec![
        home.layout().program("kiki-notify").display().to_string(),
    ]);
    let note = Notification {
        level: NotifyLevel::Loud,
        title: "login".to_string(),
        body: "The agent is blocked".to_string(),
        event: json!({"seq": 7, "kind": "agent_blocked"}),
    };
    notifier.notify(&note).unwrap();
    std::fs::write(home.layout().notify().join("fail"), "").unwrap();
    assert!(notifier.notify(&note).is_err());
    let sent = home.notifications();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0]["event"]["kind"], "agent_blocked");
    assert_eq!(sent[1]["failed"], true);
}
