//! `kk resume` of a stopped or crashed agent. See `docs/reference/book/03-threads.md#restarting-an-agent`.

use serde_json::json;

use super::support::wait_for;
use super::{SOON, World, world};

/// A thread `slug` whose harness crashed, as catch-up has seen.
fn crashed(w: &World, slug: &str) {
    w.home.harness_script(
        &format!("app-kiki-{slug}"),
        json!({ "steps": [{ "do": "crash" }] }),
    );
    w.new_thread(slug);
    wait_for("catch-up to see the crash", SOON, || {
        w.kk(&["ls"]).expect_ok();
        w.live_sessions(slug).is_empty().then_some(())
    });
    std::fs::remove_file(
        w.home
            .path()
            .join(format!("fakes/harness/scripts/app-kiki-{slug}.json")),
    )
    .unwrap();
}

fn conversation(w: &World, slug: &str) -> serde_json::Value {
    w.home.rows(&format!(
        "SELECT harness_session_id FROM sessions WHERE thread_id = '{}' ORDER BY attempt LIMIT 1",
        w.id(slug)
    ))[0]["harness_session_id"]
        .clone()
}

#[test]
fn a_crashed_harness_restarts_on_the_same_conversation_with_one_harness() {
    let w = world();
    crashed(&w, "login");
    // The old command is gone (D-0038).
    w.kk(&["restart", "login"]).expect_code(2);
    let run = w.kk(&["resume", "login", "--json"]);
    run.expect_ok();
    assert_eq!(run.json()["resumed"], "restarted");
    let live = w.live_sessions("login");
    assert_eq!(live.len(), 1);
    assert_eq!(live[0]["harness_session_id"], conversation(&w, "login"));
    assert_eq!(live[0]["reason"], "restart");
    assert_eq!(w.home.harness_starts().last().unwrap()["resumed"], true);
    assert_eq!(w.home.events_of("agent_restarted").len(), 1);
}

#[test]
fn several_threads_resume_in_one_command_and_a_refusal_does_not_stop_the_rest() {
    let w = world();
    crashed(&w, "login");
    crashed(&w, "api");
    // `blocked` is the state word for a crashed agent, so it names both.
    let run = w.kk(&["resume", "blocked", "--json"]);
    run.expect_ok();
    let threads = run.json()["threads"].as_array().unwrap().clone();
    let names: Vec<&str> = threads
        .iter()
        .map(|thread| thread["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["login", "api"]);
    assert!(
        threads
            .iter()
            .all(|thread| thread["resumed"] == "restarted")
    );
    assert_eq!(w.live_sessions("login").len(), 1);
    assert_eq!(w.live_sessions("api").len(), 1);

    // A closed thread keeps its account, so --account refuses it. The
    // open one is still moved.
    w.new_thread("docs");
    w.kk(&["close", "docs"]).expect_ok();
    let run = w.kk(&["resume", "docs", "login", "--account", "default"]);
    run.expect_code(2);
    assert!(run.stderr.contains("refused   docs"), "{}", run.stderr);
    assert!(run.stderr.contains("restarted login"), "{}", run.stderr);
}

#[test]
fn an_idle_agent_is_ended_first_and_only_its_terminal_closes() {
    let w = world();
    w.new_thread("login");
    let old = w.live_sessions("login")[0]["pid"].clone();
    w.kk(&["resume", "login"]).expect_ok();
    let live = w.live_sessions("login");
    assert_eq!(live.len(), 1);
    assert_ne!(live[0]["pid"], old);
    assert_eq!(w.rex_calls("block.close"), 1);
    assert_eq!(w.rex_calls("session.destroy"), 0);
}

#[test]
fn restart_is_refused_while_the_agent_works_or_with_nothing_to_resume() {
    let w = world();
    w.home.harness_script(
        "default",
        json!({ "steps": [{ "do": "prompt" }, { "do": "wait_file", "path": "never" }] }),
    );
    w.new_thread("login");
    let session = w.live_sessions("login")[0]["harness_session_id"]
        .as_str()
        .unwrap()
        .to_string();
    w.home.send_prompt(&session, "work on it");
    wait_for("the turn to start", SOON, || {
        (w.live_sessions("login")[0]["turn"] == "working").then_some(())
    });
    let run = w.kk(&["resume", "login", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "agent_working");

    // A thread that never ran has no conversation to resume.
    w.home.add_thread(&w.repo, &w.repo_id, "quiet");
    let run = w.kk(&["resume", "quiet", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "nothing_to_resume");
}

#[test]
fn restart_all_starts_agents_up_to_the_cap_and_lists_the_rest() {
    let w = world();
    w.home.write_config("[limits]\nlive_agents = 1\n");
    crashed(&w, "one");
    crashed(&w, "two");
    let me = w.id("one");
    w.home
        .kk_env(&w.repo, &["resume", "--all"], &[("KIKI_THREAD", &me)])
        .expect_code(3);

    let run = w.kk(&["resume", "--all", "--json"]);
    run.expect_code(4);
    let error = &run.json()["error"];
    assert_eq!(error["reason"], "agent_cap");
    assert!(
        error["message"].as_str().unwrap().contains("restarted one"),
        "{error}"
    );
    assert!(
        error["message"].as_str().unwrap().contains("two"),
        "{error}"
    );
    assert_eq!(w.live_sessions("one").len(), 1);
    assert!(w.live_sessions("two").is_empty());

    w.kk(&["resume", "--all", "--over-limit"]).expect_ok();
    assert_eq!(w.live_sessions("two").len(), 1);
}

#[test]
fn restart_with_an_account_moves_the_thread_and_resumes_the_same_conversation() {
    let w = world();
    w.home
        .write_config("[harness.claude-code]\naccounts = [\"default\", \"second\"]\n");
    // Signed in, as `kk account login` would leave it.
    std::fs::create_dir_all(w.home.state_dir().join("accounts/claude-code/second")).unwrap();
    w.new_thread("login");
    assert_eq!(w.thread("login")["account"], "default");
    let run = w.kk(&["resume", "login", "--account", "second", "--json"]);
    run.expect_ok();
    assert_eq!(run.json()["account"], "second");
    assert_eq!(w.thread("login")["account"], "second");
    let live = w.live_sessions("login");
    assert_eq!(live[0]["account"], "second");
    assert_eq!(live[0]["harness_session_id"], conversation(&w, "login"));
}
