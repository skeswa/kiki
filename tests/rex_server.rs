//! The dedicated Rex server: started once, checked through the operating
//! system, and recorded. See
//! `docs/reference/book/13-architecture/terminal-runtime.md#the-dedicated-server`.
//!
//! These tests use `kk-test drive server` and `kk-test drive start`. They
//! run the same library steps that `kk new` and `kk restart` run, without
//! the jj work around them, so each test stays short.

mod support;

use std::time::Duration;

use serde_json::{Value, json};
use support::{Home, process_exists, wait_for};

const SOON: Duration = Duration::from_secs(10);

fn kinds(home: &Home, kind: &str) -> Vec<Value> {
    home.events()
        .into_iter()
        .filter(|event| event["kind"] == kind)
        .collect()
}

fn socket(home: &Home) -> std::path::PathBuf {
    home.state_dir().join("rex/server.sock")
}

#[test]
fn the_server_starts_once_with_fixed_arguments_and_a_fixed_environment() {
    let home = Home::new();
    let first = home.drive(&["server"]);
    first.expect_ok();
    let first = first.json();
    // The fake's version is not one kiki has measured, so it warns once.
    assert_eq!(first["warnings"].as_array().unwrap().len(), 1, "{first}");

    let starts = home.rex_starts();
    assert_eq!(starts.len(), 1);
    assert_eq!(starts[0]["pid"], first["pid"]);
    assert_eq!(starts[0]["instance_id"], first["instance_id"]);
    let rex = home.state_dir().join("rex");
    assert_eq!(
        starts[0]["args"],
        json!([
            home.layout().program("rex"),
            "--autostart=false",
            "server",
            "run",
            "--listen",
            format!("unix://{}", socket(&home).display()),
            "--state-dir",
            rex.join("state"),
            "--config",
            rex.join("init.lua"),
            "--restore=false",
            "--max-sessions",
            "0",
            "--max-blocks",
            "0",
        ])
    );
    // Only the fixed list of variables reaches the server, and so every
    // terminal. The test's `JJ_*` variables stay out.
    let env = starts[0]["env"].as_object().unwrap();
    let mut keys: Vec<&str> = env.keys().map(String::as_str).collect();
    keys.sort();
    assert_eq!(keys, ["HOME", "PATH", "TMPDIR"]);
    let config = std::fs::read_to_string(rex.join("init.lua")).unwrap();
    assert!(
        config.lines().all(|line| line.starts_with("--")),
        "{config}"
    );

    let rows = home.rows("SELECT * FROM rex_server");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["state"], "running");
    assert_eq!(rows[0]["pid"], first["pid"]);
    assert_eq!(rows[0]["api"], 24);
    assert!(rows[0]["start_time"].is_i64());

    // The next command finds and checks the same server.
    let second = home.drive(&["server"]);
    second.expect_ok();
    let second = second.json();
    assert_eq!(second["instance_id"], first["instance_id"]);
    assert_eq!(second["warnings"], json!([]));
    assert_eq!(home.rex_starts().len(), 1);
    assert_eq!(home.rows("SELECT * FROM rex_server").len(), 1);
    assert_eq!(kinds(&home, "rex_server_started").len(), 1);
}

#[test]
fn a_killed_server_leaves_its_agents_stopped_and_a_new_one_trusts_no_old_id() {
    let home = Home::new();
    let repo = home.repo("app");
    let repo_id = home.register(&repo);
    let thread = home.add_thread(&repo, &repo_id, "login");
    home.drive(&["start", &thread.id]).expect_ok();
    let session = &home.rows("SELECT * FROM sessions")[0];
    let agent = session["pid"].as_i64().unwrap();
    let server = home.rex_starts()[0]["pid"].as_i64().unwrap();

    // Kill the server. The fake does not hang up its terminals when it is
    // killed, so the test ends the agent as the real server would.
    // SAFETY: these only send signals to this test's programs.
    unsafe {
        libc::kill(server as i32, libc::SIGKILL);
        libc::kill(-(agent as i32), libc::SIGHUP);
    }
    wait_for("the server and the agent to end", SOON, || {
        (!process_exists(server) && !process_exists(agent)).then_some(())
    });
    assert!(socket(&home).exists(), "a killed server leaves its socket");

    home.kk(&["ls"]).expect_ok();
    let session = &home.rows("SELECT * FROM sessions")[0];
    assert_eq!(session["state"], "ended");
    assert_eq!(session["end_reason"], "server_restart");
    assert_eq!(
        home.rows("SELECT * FROM threads")[0]["rex_session"],
        Value::Null
    );
    assert_eq!(
        home.rows("SELECT state FROM rex_server")[0]["state"],
        "ended"
    );
    let restarted = kinds(&home, "rex_restarted");
    assert_eq!(restarted.len(), 1);
    let detail: Value = serde_json::from_str(restarted[0]["detail"].as_str().unwrap()).unwrap();
    assert_eq!(detail["stopped"], json!([thread.id]));
    assert!(
        kinds(&home, "agent_crashed").is_empty(),
        "stopped, not crashed"
    );

    // A new server that reuses ids gets a new terminal, never the old
    // session's id.
    std::fs::write(home.layout().rex().join("reuse-ids"), "").unwrap();
    home.drive(&["start", &thread.id]).expect_ok();
    assert_eq!(home.rex_starts().len(), 2);
    let methods: Vec<Value> = home
        .rex_requests()
        .into_iter()
        .map(|request| request["method"].clone())
        .collect();
    assert!(!methods.contains(&json!("session.new_window")));
    let servers = home.rows("SELECT state FROM rex_server ORDER BY created_at, state");
    assert_eq!(servers.len(), 2);
    assert_eq!(home.rows("SELECT * FROM sessions").len(), 2);
}

#[test]
fn a_server_that_kiki_did_not_start_is_neither_used_nor_stopped() {
    let home = Home::new();
    std::fs::create_dir_all(home.state_dir().join("rex")).unwrap();
    // A server started by hand at kiki's socket, which would restore old
    // terminals.
    let mut command = home.command(home.layout().program("rex"));
    command
        .args(["--autostart=false", "server", "run", "--listen"])
        .arg(format!("unix://{}", socket(&home).display()))
        .arg("--restore=true")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let mut other = support::Stray(command.spawn().unwrap());
    wait_for("the other server's socket", SOON, || {
        socket(&home).exists().then_some(())
    });

    for _ in 0..2 {
        let run = home.drive(&["server"]);
        run.expect_code(5);
        assert!(run.stderr.contains("kiki's arguments"), "{}", run.stderr);
    }
    assert!(other.0.try_wait().unwrap().is_none(), "kiki stopped it");
    assert_eq!(kinds(&home, "rex_server_bad").len(), 1);
    assert!(home.rows("SELECT * FROM rex_server").is_empty());
    assert_eq!(home.rex_starts().len(), 1);

    // kk repair lists the problem, which belongs to no thread, with what
    // to do.
    let repair = home.kk(&["repair", "--json"]);
    repair.expect_ok();
    let problem = &repair.json()["problems"][0];
    assert_eq!(problem["kind"], "rex_server_bad", "{problem}");
    assert_eq!(problem["thread"], Value::Null);
    assert!(
        problem["what"]
            .as_str()
            .unwrap()
            .contains("kiki's arguments")
    );
    assert_eq!(problem["advice"].as_array().unwrap().len(), 3);

    // You end that program; the next start is kiki's own, and the problem
    // is gone.
    drop(other);
    home.drive(&["server"]).expect_ok();
    assert_eq!(home.kk(&["repair", "--json"]).json()["problems"], json!([]));
}

#[test]
fn a_recorded_server_that_stops_answering_is_not_replaced() {
    let home = Home::new();
    home.drive(&["server"]).expect_ok();
    std::fs::remove_file(socket(&home)).unwrap();

    let run = home.drive(&["server"]);
    run.expect_code(5);
    assert!(run.stderr.contains("does not answer"), "{}", run.stderr);
    assert_eq!(home.rex_starts().len(), 1);
    assert_eq!(
        home.rows("SELECT state FROM rex_server")[0]["state"],
        "running"
    );
    let problems = home.kk(&["repair", "--json"]).json()["problems"].clone();
    assert_eq!(problems[0]["kind"], "rex_server_bad", "{problems}");
    assert!(
        problems[0]["what"]
            .as_str()
            .unwrap()
            .contains("does not answer")
    );
}

#[test]
fn a_command_inside_an_agent_does_not_start_the_server() {
    let home = Home::new();
    let mut command = home.command(support::KK_TEST);
    command.args(["drive", "server"]).env("KIKI_THREAD", "t-1");
    let run = support::Run::of(command);
    run.expect_code(5);
    assert!(run.stderr.contains("inside an agent"), "{}", run.stderr);
    assert!(home.rex_starts().is_empty());
}

#[test]
fn a_server_that_cannot_speak_api_revision_24_is_refused() {
    let home = Home::new();
    std::fs::create_dir_all(home.layout().rex()).unwrap();
    std::fs::write(home.layout().rex().join("api-revision"), "23").unwrap();
    let run = home.drive(&["server"]);
    run.expect_code(5);
    assert!(run.stderr.contains("revision 24"), "{}", run.stderr);
}

#[test]
fn a_socket_path_over_the_macos_limit_is_refused_before_starting() {
    let home = Home::new();
    let long = home.path().join("h".repeat(80));
    std::fs::create_dir_all(&long).unwrap();
    let mut command = home.command(support::KK_TEST);
    command.args(["drive", "server"]).env("HOME", &long);
    let run = support::Run::of(command);
    run.expect_code(5);
    assert!(run.stderr.contains("104"), "{}", run.stderr);
    assert!(home.rex_starts().is_empty());
}

#[test]
fn an_agent_that_outlived_its_server_is_listed_and_only_the_owner_ends_it() {
    let home = Home::new();
    let repo = home.repo("app");
    let repo_id = home.register(&repo);
    let thread = home.add_thread(&repo, &repo_id, "login");
    home.drive(&["start", &thread.id]).expect_ok();
    let agent = wait_for("the agent to report in", SOON, || {
        home.rows("SELECT pid FROM sessions WHERE state = 'running'")
            .first()
            .and_then(|row| row["pid"].as_i64())
    });
    let server = home.rex_starts()[0]["pid"].as_i64().unwrap();

    // The server dies, and the agent keeps running: the fake does not hang
    // up its terminals, as a server killed with SIGKILL might not.
    // SAFETY: this only sends a signal to this test's fake server.
    unsafe {
        libc::kill(server as i32, libc::SIGKILL);
    }
    wait_for("the server to end", SOON, || {
        (!process_exists(server)).then_some(())
    });
    home.drive(&["server"]).expect_ok();
    assert!(process_exists(agent));

    let listed = home.kk(&["repair", "--json"]);
    listed.expect_ok();
    let problem = listed.json()["problems"]
        .as_array()
        .unwrap()
        .iter()
        .find(|problem| problem["kind"] == "agent_outlived_server")
        .cloned()
        .unwrap_or_else(|| panic!("{}", listed.stdout));
    assert_eq!(problem["choices"][0]["name"], "end");

    // An agent may not end it; the owner may.
    let other = home.add_thread(&repo, &repo_id, "other");
    home.kk_env(
        &repo,
        &["repair", "login", "--choose", "end"],
        &[("KIKI_THREAD", &other.id)],
    )
    .expect_code(3);
    assert!(process_exists(agent));
    // Its old terminal cannot be closed, so kiki waits on its clock and
    // then signals the process.
    let ending = home.spawn_kk(&repo, &["repair", "login", "--choose", "end"]);
    let until = home.waiting_until(ending.id(), "end_wait");
    home.set_clock(until);
    ending.finish().expect_ok();
    wait_for("the agent to end", SOON, || {
        (!process_exists(agent)).then_some(())
    });
    let left = home.kk(&["repair", "--json"]).json()["problems"].clone();
    assert!(
        !left
            .as_array()
            .unwrap()
            .iter()
            .any(|problem| problem["kind"] == "agent_outlived_server"),
        "{left}"
    );
}
