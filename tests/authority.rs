//! Who may do what: the owner or an agent, modes, permission settings,
//! the agent cap, and `kk set`. See `docs/reference/book/04-authority.md`,
//! `docs/reference/book/09-commands.md#kk-set`, and the "Authority" table
//! in `docs/reference/book/14-testing.md`.
//!
//! Each test runs the real `kk` with real jj in a scratch repo. Where a
//! thread needs a running agent, it gets the scripted harness through
//! `kk new`, or a stand-in process when only the process matters.

mod support;

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};
use support::{Home, Run, Thread, wait_for};

const SOON: Duration = Duration::from_secs(10);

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

    /// Runs `kk` in `dir` as the agent of `thread_id`, which has
    /// `KIKI_THREAD` as `kk launch` sets it.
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

    /// Records that the agent of `maker` created `thread`, as `kk new`
    /// run by that agent would.
    fn made_by(&self, thread: &Thread, maker: &Thread) {
        self.home.write_db(|tx| {
            tx.execute(
                "UPDATE threads SET created_by = ?1 WHERE thread_id = ?2",
                [&maker.id, &thread.id],
            )
            .unwrap();
        });
    }

    /// The trunk commit, for a child made by hand on it.
    fn trunk(&self) -> String {
        self.home
            .jj(
                &self.repo,
                &["log", "--no-graph", "-r", "main", "-T", "commit_id"],
            )
            .trim()
            .to_string()
    }

    /// The actors of a thread's events of `kind`.
    fn actors(&self, thread_id: &str, kind: &str) -> Vec<Value> {
        self.home
            .events_of(kind)
            .into_iter()
            .filter(|event| event["thread_id"] == thread_id)
            .map(|event| event["actor"].clone())
            .collect()
    }
}

fn reason(run: &Run) -> Value {
    run.json()["error"]["reason"].clone()
}

#[test]
fn a_program_below_a_harness_is_an_agent_even_without_kiki_thread() {
    let w = world();
    let auth = w.home.add_thread(&w.repo, &w.repo_id, "auth");

    // An owner-only command is refused.
    let run = w.home.kk_below_harness(
        &auth.id,
        &auth.workspace,
        &["set", "auth", "--mode", "guarded", "--json"],
    );
    run.expect_code(3);
    assert_eq!(reason(&run), "owner_only");
    assert_eq!(w.row("auth")["mode"], "autonomous");

    // Kiki knows which agent it is: `auth` may sync its own thread, but
    // may not finish another one.
    w.home.add_thread(&w.repo, &w.repo_id, "other");
    let run = w.home.kk_below_harness(
        &auth.id,
        &auth.workspace,
        &["done", "other", "-m", "Not mine", "--json"],
    );
    run.expect_code(3);
    assert_eq!(reason(&run), "own_thread_only");
    w.home
        .kk_below_harness(&auth.id, &auth.workspace, &["sync", "auth"])
        .expect_ok();

    // The owner's own shell has neither sign.
    w.kk(&["set", "auth", "--mode", "guarded"]).expect_ok();
    assert_eq!(w.row("auth")["mode"], "guarded");
}

#[test]
fn kiki_thread_alone_marks_an_agent_for_every_owner_command() {
    let w = world();
    let auth = w.home.add_thread(&w.repo, &w.repo_id, "auth");
    for args in [
        vec!["set", "auth", "--pin", "--json"],
        vec!["set", "auth", "--base", "trunk", "--json"],
        vec!["trash", "empty", "--json"],
        vec!["config", "path", "--json"],
        vec!["repo", "unregister", "--json"],
        vec!["switch", "auth", "--json"],
        vec!["watch", "--stop", "--json"],
    ] {
        let run = w.kk_as(&auth.id, &w.repo, &args);
        run.expect_code(3);
        assert_eq!(reason(&run), "owner_only", "{args:?}");
    }
    assert_eq!(w.row("auth")["pinned"], 0);
}

#[test]
fn an_autonomous_agent_manages_the_helper_it_made_and_each_step_names_it() {
    let w = world();
    w.kk(&["new", "auth"]).expect_ok();
    let auth = w.id("auth");
    let at_auth = w.folder("auth");

    let made = w.kk_as(&auth, &at_auth, &["new", "helper", "--json"]);
    made.expect_ok();
    assert_eq!(made.json()["created_by"], json!(auth));
    assert_eq!(made.json()["parent"], json!(auth));
    let helper = w.id("helper");

    w.kk_as(
        &auth,
        &at_auth,
        &["prompt", "helper", "-m", "Add the tests"],
    )
    .expect_ok();
    w.kk_as(&auth, &at_auth, &["restart", "helper"]).expect_ok();

    // Someone deletes the helper's bookmark. Putting it back discards
    // nothing, so the agent may choose it.
    w.home.jj(&w.repo, &["bookmark", "delete", "helper"]);
    w.kk_as(
        &auth,
        &at_auth,
        &["repair", "helper", "--choose", "put-back"],
    )
    .expect_ok();

    w.kk_as(&auth, &at_auth, &["close", "helper"]).expect_ok();
    assert_eq!(w.row("helper")["lifecycle"], "closed");
    w.kk_as(&auth, &at_auth, &["reopen", "helper"]).expect_ok();
    assert_eq!(w.row("helper")["lifecycle"], "active");

    for kind in [
        "thread_created",
        "message_saved",
        "agent_restarted",
        "repair_applied",
        "thread_closed",
        "thread_reopened",
    ] {
        assert_eq!(w.actors(&helper, kind), [json!(auth)], "{kind}");
    }
    // The same in `kk events`, which prints the actor.
    let listed = w.kk(&["events", "--thread", "helper", "--json"]);
    listed.expect_ok();
    let restarted = listed
        .stdout
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|event| event["kind"] == "agent_restarted")
        .unwrap();
    assert_eq!(restarted["actor"], json!(auth));
}

#[test]
fn an_agent_never_closes_itself_its_parent_a_sibling_or_another_repos_thread() {
    let w = world();
    let trunk = w.trunk();
    let lead = w.home.add_thread(&w.repo, &w.repo_id, "lead");
    let auth = w.home.add_child(&w.repo, &w.repo_id, "auth", &lead, &trunk);
    let peer = w.home.add_child(&w.repo, &w.repo_id, "peer", &lead, &trunk);
    let elsewhere_repo = std::fs::canonicalize(w.home.repo("shop")).unwrap();
    let shop = w.home.register(&elsewhere_repo);
    let far = w.home.add_thread(&elsewhere_repo, &shop, "far");
    for (target, why) in [
        (auth.id.as_str(), "own_thread"),
        (lead.id.as_str(), "not_in_reach"),
        (peer.id.as_str(), "not_in_reach"),
        (far.id.as_str(), "not_in_reach"),
    ] {
        let run = w.kk_as(&auth.id, &auth.workspace, &["close", target, "--json"]);
        run.expect_code(3);
        assert_eq!(reason(&run), why);
    }
    for slug in ["lead", "auth", "peer"] {
        assert_eq!(w.row(slug)["lifecycle"], "active");
    }
}

#[test]
fn an_owner_thread_on_a_helper_keeps_both_from_the_agent_but_not_the_owner() {
    let w = world();
    let trunk = w.trunk();
    let auth = w.home.add_thread(&w.repo, &w.repo_id, "auth");
    let helper = w
        .home
        .add_child(&w.repo, &w.repo_id, "helper", &auth, &trunk);
    w.made_by(&helper, &auth);
    w.home
        .add_child(&w.repo, &w.repo_id, "mine", &helper, &trunk);

    let run = w.kk_as(&auth.id, &auth.workspace, &["close", "mine", "--json"]);
    run.expect_code(3);
    assert_eq!(reason(&run), "not_in_reach");
    let run = w.kk_as(&auth.id, &auth.workspace, &["close", "helper", "--json"]);
    run.expect_code(3);
    assert_eq!(reason(&run), "owner_thread_on_top");
    assert_eq!(w.row("helper")["lifecycle"], "active");

    w.kk(&["close", "mine"]).expect_ok();
    w.kk(&["close", "helper"]).expect_ok();
    assert_eq!(w.row("mine")["lifecycle"], "closed");
    assert_eq!(w.row("helper")["lifecycle"], "closed");
}

#[test]
fn a_guarded_agent_reads_finishes_and_syncs_but_manages_nothing_until_widened() {
    let w = world();
    w.kk(&["new", "auth"]).expect_ok();
    let auth = w.id("auth");
    let at_auth = w.folder("auth");
    let trunk = w.trunk();
    let helper = w.home.add_child(
        &w.repo,
        &w.repo_id,
        "helper",
        &Thread {
            id: auth.clone(),
            slug: "auth".into(),
            workspace: at_auth.clone(),
        },
        &trunk,
    );
    w.home.write_db(|tx| {
        tx.execute(
            "UPDATE threads SET created_by = ?1 WHERE thread_id = ?2",
            [&auth, &helper.id],
        )
        .unwrap();
    });
    w.kk(&["set", "auth", "--mode", "guarded"]).expect_ok();
    // Narrowing `auth` narrowed the helper below it too.
    assert_eq!(w.row("helper")["mode"], "guarded");

    w.kk_as(&auth, &at_auth, &["ls"]).expect_ok();
    w.kk_as(&auth, &at_auth, &["status"]).expect_ok();
    std::fs::write(at_auth.join("login.txt"), "a login page\n").unwrap();
    w.kk_as(&auth, &at_auth, &["done", "-m", "Add a login page"])
        .expect_ok();
    w.kk_as(&auth, &at_auth, &["sync"]).expect_ok();
    for args in [
        vec!["new", "more", "--json"],
        vec!["close", "helper", "--json"],
        vec!["restart", "helper", "--json"],
        vec!["repair", "--json"],
    ] {
        let run = w.kk_as(&auth, &at_auth, &args);
        run.expect_code(3);
        assert_eq!(reason(&run), "guarded", "{args:?}");
    }

    // A new mode counts from the next command.
    w.kk(&["set", "auth", "--mode", "autonomous"]).expect_ok();
    let run = w.kk_as(&auth, &at_auth, &["new", "more", "--json"]);
    run.expect_ok();
    // A child of `auth` is never wider than it.
    assert_eq!(run.json()["mode"], "autonomous");
}

#[test]
fn kk_set_narrows_the_threads_below_and_refuses_to_widen_past_a_parent() {
    let w = world();
    let trunk = w.trunk();
    let lead = w.home.add_thread(&w.repo, &w.repo_id, "lead");
    let kid = w.home.add_child(&w.repo, &w.repo_id, "kid", &lead, &trunk);
    w.home
        .add_child(&w.repo, &w.repo_id, "grandkid", &kid, &trunk);

    let run = w.kk(&[
        "set",
        "lead",
        "--mode",
        "guarded",
        "--permissions",
        "ask",
        "--json",
    ]);
    run.expect_ok();
    let shown = run.json();
    assert_eq!(shown["mode"], "guarded");
    assert_eq!(shown["permissions"], "ask");
    assert_eq!(
        shown["changed"],
        json!({
            "mode": {"from": "autonomous", "to": "guarded"},
            "permissions": {"from": "reviewed", "to": "ask"},
        })
    );
    assert_eq!(shown["narrowed"], json!(["kid", "grandkid"]));
    for slug in ["kid", "grandkid"] {
        assert_eq!(w.row(slug)["mode"], "guarded");
        assert_eq!(w.row(slug)["permissions"], "ask");
    }
    let changed = w.home.events_of("settings_changed");
    assert_eq!(changed.len(), 3);
    assert!(changed.iter().all(|event| event["actor"] == "owner"));

    for args in [
        vec!["set", "kid", "--mode", "autonomous", "--json"],
        vec!["set", "grandkid", "--permissions", "reviewed", "--json"],
    ] {
        let run = w.kk(&args);
        run.expect_code(4);
        assert_eq!(reason(&run), "wider_than_parent");
    }
    // Widening goes from the top down, by the owner only.
    w.kk(&[
        "set",
        "lead",
        "--mode",
        "autonomous",
        "--permissions",
        "reviewed",
    ])
    .expect_ok();
    assert_eq!(w.row("kid")["mode"], "guarded");
    w.kk(&["set", "kid", "--mode", "autonomous"]).expect_ok();
    assert_eq!(w.row("kid")["mode"], "autonomous");

    // Pinning, and the mistakes.
    let text = w.kk(&["set", "lead", "--pin"]);
    text.expect_ok();
    assert!(text.stdout.contains("pinned       yes"), "{}", text.stdout);
    assert_eq!(w.row("lead")["pinned"], 1);
    w.kk(&["set", "lead", "--no-pin"]).expect_ok();
    assert_eq!(w.row("lead")["pinned"], 0);
    assert_eq!(reason(&w.kk(&["set", "lead", "--json"])), "nothing_to_set");
    assert_eq!(
        reason(&w.kk(&["set", "lead", "--mode", "wild", "--json"])),
        "bad_mode"
    );
    w.kk(&["set", "nobody", "--pin"]).expect_code(2);
    let same = w.kk(&["set", "lead", "--mode", "autonomous"]);
    same.expect_ok();
    assert!(same.stdout.contains("nothing changed"), "{}", same.stdout);
}

#[test]
fn a_new_permission_setting_counts_from_the_next_start_of_the_harness() {
    let w = world();
    w.kk(&["new", "auth"]).expect_ok();
    let mode_of_last_start = |w: &World| {
        let start = w.home.harness_starts().pop().unwrap();
        let args: Vec<String> = serde_json::from_value(start["args"].clone()).unwrap();
        let at = args
            .iter()
            .position(|arg| arg == "--permission-mode")
            .unwrap();
        args[at + 1].clone()
    };
    assert_eq!(mode_of_last_start(&w), "auto");

    let run = w.kk(&["set", "auth", "--permissions", "ask"]);
    run.expect_ok();
    assert!(run.stdout.contains("kk restart auth"), "{}", run.stdout);
    // The running harness keeps its mode: kiki never changes it.
    assert_eq!(w.home.harness_starts().len(), 1);

    w.kk(&["restart", "auth"]).expect_ok();
    assert_eq!(mode_of_last_start(&w), "default");
}

#[test]
fn only_the_owner_names_unchecked_and_it_is_never_passed_on() {
    let w = world();
    let run = w.kk(&["new", "wild", "--permissions", "unchecked", "--json"]);
    run.expect_ok();
    assert_eq!(run.json()["permissions"], "unchecked");
    assert_eq!(w.row("wild")["permissions"], "unchecked");
    let created = w.home.events_of("thread_created");
    assert_eq!(event_detail(&created[0])["permissions"], "unchecked");
    let start = w.home.harness_starts().pop().unwrap();
    assert!(
        start["args"]
            .as_array()
            .unwrap()
            .contains(&json!("bypassPermissions")),
        "{start}"
    );

    // Its agent may start a helper, but not name `unchecked`, and the
    // helper does not get it by default.
    let wild = w.id("wild");
    let at_wild = w.folder("wild");
    let refused = w.kk_as(
        &wild,
        &at_wild,
        &["new", "tame", "--permissions", "unchecked", "--json"],
    );
    refused.expect_code(3);
    assert_eq!(reason(&refused), "owner_only");
    let helper = w.kk_as(&wild, &at_wild, &["new", "tame", "--json"]);
    helper.expect_ok();
    assert_eq!(helper.json()["permissions"], "reviewed");

    // `kk set` names it for one thread too.
    w.kk(&["set", "tame", "--permissions", "unchecked"])
        .expect_ok();
    assert_eq!(w.row("tame")["permissions"], "unchecked");
}

/// An event's detail, which the kit stores as text.
fn event_detail(event: &Value) -> Value {
    match &event["detail"] {
        Value::String(text) => serde_json::from_str(text).unwrap(),
        other => other.clone(),
    }
}

#[test]
fn proposed_work_frees_a_place_and_a_thread_sent_back_may_go_over_the_cap() {
    let w = world();
    w.home.write_config(
        "[limits]\nlive_agents = 2\n[update]\nquiet_period = \"0s\"\n\
         [arrive.parent]\nchecks = [\"exit 3\"]\n",
    );
    let lead = w.home.add_thread(&w.repo, &w.repo_id, "lead");
    let one = w
        .home
        .add_child(&w.repo, &w.repo_id, "one", &lead, &w.trunk());
    w.home.finish(&one, "one.txt", "Add one");
    let two = w.home.add_thread(&w.repo, &w.repo_id, "two");
    let first = w.home.live_agent(&one, "claude-code");
    let second = w.home.live_agent(&two, "claude-code");

    let run = w.kk(&["new", "three", "--json"]);
    run.expect_code(4);
    assert_eq!(
        run.json()["error"]["message"],
        "2 of 2 agents are live in app"
    );

    // The owner folds `one` into `lead`. It waits for its check, so its
    // agent takes no place.
    let run = w.kk(&["close", "one", "--fold", "--json"]);
    run.expect_ok();
    assert_eq!(run.json()["lifecycle"], "proposed");
    w.kk(&["new", "three"]).expect_ok();

    // The check fails and sends `one` back. It goes on, over the cap.
    wait_for("the check to fail", SOON, || {
        w.kk(&["status", "one"]).expect_ok();
        let row = &w.home.rows(&format!(
            "SELECT lifecycle FROM threads WHERE thread_id = '{}'",
            one.id
        ))[0];
        (row["lifecycle"] == "active").then_some(())
    });
    let run = w.kk(&["new", "four", "--json"]);
    run.expect_code(4);
    assert_eq!(
        run.json()["error"]["message"],
        "3 of 2 agents are live in app"
    );
    let live = w
        .home
        .rows("SELECT * FROM sessions WHERE state = 'running'")
        .len();
    assert_eq!(live, 3);

    // One agent ends: 2 of 2 is still at the cap.
    drop(second);
    wait_for("the ended agent to be seen", SOON, || {
        let run = w.kk(&["new", "four", "--json"]);
        (run.code == Some(4) && run.json()["error"]["message"] == "2 of 2 agents are live in app")
            .then_some(())
    });
    // Another ends, and the repo is under the cap again.
    drop(first);
    wait_for("the repo to be under the cap", SOON, || {
        let run = w.kk(&["new", "four"]);
        (run.code == Some(0)).then_some(())
    });
}

#[test]
fn the_cap_is_counted_again_when_the_planned_session_is_written() {
    let w = world();
    w.home.write_config("[limits]\nlive_agents = 1\n");
    let busy = w.home.add_thread(&w.repo, &w.repo_id, "busy");
    let _live = w.home.live_agent(&busy, "claude-code");
    let late = w.home.add_thread(&w.repo, &w.repo_id, "late");

    // `drive start` goes straight to the launch, as a command does after
    // its first count, so only the second count can refuse it.
    let run = w.home.drive(&["start", &late.id, "new"]);
    run.expect_code(4);
    assert!(
        run.stderr.contains("1 of 1 agents are live in app"),
        "{}",
        run.stderr
    );
    assert!(
        w.home
            .rows(&format!(
                "SELECT * FROM sessions WHERE thread_id = '{}'",
                late.id
            ))
            .is_empty()
    );
}

/// 12-observability.md#events: refusals are events, so the owner can ask
/// "did an agent try to open a pull request?". A missing terminal is not a
/// refusal of the caller, so it leaves no event.
#[test]
fn a_refused_command_is_an_event_naming_the_agent_and_the_thread() {
    let w = world();
    let trunk = w.trunk();
    let lead = w.home.add_thread(&w.repo, &w.repo_id, "lead");
    let auth = w.home.add_child(&w.repo, &w.repo_id, "auth", &lead, &trunk);

    w.kk_as(
        &auth.id,
        &auth.workspace,
        &["close", "lead", "--pr", "--json"],
    )
    .expect_code(3);
    w.kk_as(
        &auth.id,
        &auth.workspace,
        &["close", "auth", "--landed", "--json"],
    )
    .expect_code(3);

    let refused = w.home.events_of("refused");
    assert_eq!(refused.len(), 2, "{refused:#?}");
    assert_eq!(refused[0]["actor"], auth.id.as_str());
    assert_eq!(refused[0]["thread_id"], lead.id.as_str());
    assert_eq!(refused[0]["repo_id"], w.repo_id.as_str());
    let detail = event_detail(&refused[0]);
    assert_eq!(detail["reason"], "owner_only");
    assert_eq!(detail["command"], "close lead --pr --json");
    assert_eq!(event_detail(&refused[1])["reason"], "owner_only");
    assert_eq!(refused[1]["thread_id"], auth.id.as_str());

    // `kk events` in the repo shows them, with the agent as the actor.
    let shown = w.kk(&["events"]);
    shown.expect_ok();
    assert_eq!(
        shown.stdout.matches("refused").count(),
        2,
        "{}",
        shown.stdout
    );

    // The owner asked to confirm with no terminal: exit 3, but no refusal.
    let shop = std::fs::canonicalize(w.home.repo("shop")).unwrap();
    w.home.register(&shop);
    let run = w.home.kk_in(&shop, &["repo", "unregister", "--json"]);
    run.expect_code(3);
    assert_eq!(reason(&run), "needs_terminal");
    assert_eq!(w.home.events_of("refused").len(), 2);
}
