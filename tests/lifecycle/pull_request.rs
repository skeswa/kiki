//! Pull requests to trunk: `kk close --pr`, and `approval = "pr"`. The
//! rows are in the "Cleanup and reopening" table of
//! `docs/reference/book/14-testing.md`, and the rules are in
//! `docs/reference/book/07-publishing.md#pull-requests`.
//!
//! The pushes are real: jj pushes to the test's own bare `origin`. GitHub
//! is the fake `gh`, which keeps the pull requests it opened in a file. A
//! test plays a reviewer by editing that file. Every test also checks
//! that kiki never asked `gh` to merge, comment, or edit
//! (`02-invariants.md#your-words-are-yours`).

use serde_json::{Value, json};

use super::support::{Thread, wait_for};
use super::{SOON, World, detail, world};

/// Pull requests on, with no quiet period, so updates run at once.
const PRS_ON: &str = "[update]\nquiet_period = \"0s\"\n[github]\nprs = true\n";

/// A world with `login`, a root thread with its bookmark and one finished
/// revision, and pull requests set by `config`. Returns the tip.
fn login(config: &str) -> (World, Thread, String) {
    let w = world();
    w.home.write_config(config);
    let login = w.home.add_thread(&w.repo, &w.repo_id, "login");
    w.home.add_bookmark(&w.repo, &login);
    std::fs::write(login.workspace.join("login.txt"), "a login page\n").unwrap();
    w.home.jj(
        &login.workspace,
        &[
            "commit",
            "-m",
            "Add a login page\n\nPeople can sign in with a password.",
        ],
    );
    let tip = w.home.commit(&login.workspace, "@-");
    (w, login, tip)
}

/// Each `gh` call, as its arguments.
fn gh_calls(w: &World) -> Vec<Vec<String>> {
    let calls: Vec<Vec<String>> = w
        .home
        .gh_calls()
        .iter()
        .map(|call| {
            call["args"]
                .as_array()
                .unwrap()
                .iter()
                .map(|arg| arg.as_str().unwrap().to_string())
                .collect()
        })
        .collect();
    // Kiki only lists and opens pull requests: it never merges, comments,
    // edits, or closes one.
    for args in &calls {
        let verb = (args[0].as_str(), args[1].as_str());
        assert!(
            verb == ("pr", "list") || verb == ("pr", "create"),
            "kiki asked gh to {args:?}"
        );
    }
    calls
}

/// The `gh pr create` calls.
fn creates(w: &World) -> Vec<Vec<String>> {
    gh_calls(w)
        .into_iter()
        .filter(|args| args[1] == "create")
        .collect()
}

/// The value after `flag` in a call.
fn flag<'a>(args: &'a [String], flag: &str) -> &'a str {
    let at = args.iter().position(|arg| arg == flag).unwrap();
    &args[at + 1]
}

/// How many `jj git push` runs the shim saw.
fn pushes(w: &World) -> usize {
    w.home
        .jj_calls()
        .iter()
        .filter(|call| {
            let args: Vec<&str> = call["args"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(Value::as_str)
                .collect();
            args.windows(2).any(|pair| pair == ["git", "push"])
        })
        .count()
}

/// Where `login` is on `origin`, or an empty string.
fn on_origin(w: &World) -> String {
    w.home
        .jj(
            &w.repo,
            &[
                "--ignore-working-copy",
                "log",
                "--no-graph",
                "-r",
                "present(login@origin)",
                "-T",
                "commit_id",
            ],
        )
        .trim()
        .to_string()
}

/// The thread's newest arrival.
fn arrival(w: &World, slug: &str) -> Value {
    w.home
        .rows(&format!(
            "SELECT * FROM arrivals WHERE thread_id = '{}' ORDER BY created_at DESC, rowid DESC",
            w.id(slug)
        ))
        .into_iter()
        .next()
        .expect("an arrival")
}

/// The fake `gh`'s pull requests, as a test edits them.
fn edit_prs(w: &World, change: impl FnOnce(&mut Value)) {
    let path = w.home.layout().gh().join("prs.json");
    let mut all: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    change(&mut all);
    std::fs::write(&path, all.to_string()).unwrap();
}

#[test]
fn with_pull_requests_off_close_pr_is_refused_and_gh_never_runs() {
    let (w, _, _) = login("");
    let run = w.kk(&["close", "login", "--pr", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "prs_off");
    assert_eq!(w.thread("login")["lifecycle"], "active");
    assert!(w.home.gh_calls().is_empty());
    assert_eq!(pushes(&w), 0);
}

#[test]
fn close_pr_pushes_once_and_opens_one_pull_request_from_the_description() {
    let (w, _, tip) = login(PRS_ON);
    let run = w.kk(&["close", "login", "--pr"]);
    run.expect_ok();
    assert!(
        run.stdout
            .contains("the pull request https://github.com/kiki-test/app/pull/1"),
        "{}",
        run.stdout
    );

    assert_eq!(on_origin(&w), tip);
    assert_eq!(pushes(&w), 1);
    let created = creates(&w);
    assert_eq!(created.len(), 1, "{created:?}");
    assert_eq!(flag(&created[0], "--head"), "login");
    assert_eq!(flag(&created[0], "--base"), "main");
    assert_eq!(flag(&created[0], "--title"), "Add a login page");
    assert_eq!(
        flag(&created[0], "--body"),
        "Add a login page\n\nPeople can sign in with a password."
    );

    // It stays proposed, with its pull request, until the landing.
    assert_eq!(w.thread("login")["lifecycle"], "proposed");
    let arrival = arrival(&w, "login");
    assert_eq!(arrival["approval"], "pr");
    assert_eq!(arrival["pushed_tip"], json!(tip));
    assert_eq!(arrival["pr_url"], "https://github.com/kiki-test/app/pull/1");
    assert_eq!(w.home.events_of("pushed").len(), 1);
    assert_eq!(w.home.events_of("pr_opened").len(), 1);

    let status = w.kk(&["status", "login"]);
    status.expect_ok();
    assert!(
        status.stdout.contains("pull request https://github.com/"),
        "{}",
        status.stdout
    );
}

#[test]
fn a_pr_approval_opens_a_pull_request_without_asking() {
    let (w, _, tip) = login(&format!("{PRS_ON}[arrive.trunk]\napproval = \"pr\"\n"));
    // No terminal, and no question: the setting is the answer.
    w.kk(&["close", "login"]).expect_ok();
    assert_eq!(on_origin(&w), tip);
    assert_eq!(creates(&w).len(), 1);
    assert_eq!(w.thread("login")["lifecycle"], "proposed");
}

#[test]
fn an_agent_may_not_ask_for_a_pull_request() {
    let (w, login, _) = login(PRS_ON);
    let run = w.home.kk_env(
        &login.workspace,
        &["close", "login", "--pr", "--json"],
        &[("KIKI_THREAD", &login.id)],
    );
    assert_ne!(run.code, Some(0), "{}", run.stdout);
    assert!(w.home.gh_calls().is_empty());
    assert_eq!(pushes(&w), 0);
}

#[test]
fn a_thread_whose_parent_has_not_landed_gets_no_pull_request() {
    let (w, login, tip) = login(PRS_ON);
    let tests = w.home.add_child(&w.repo, &w.repo_id, "tests", &login, &tip);
    w.home.finish(&tests, "tests.txt", "Add tests");
    let run = w.kk(&["close", "tests", "--pr", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "pr_needs_trunk");
    assert!(w.home.gh_calls().is_empty());
    assert_eq!(pushes(&w), 0);
}

#[test]
fn human_approval_comes_before_anything_is_pushed() {
    let (w, _, tip) = login(&format!("{PRS_ON}[arrive.trunk]\napproval = \"human\"\n"));
    w.kk(&["close", "login", "--pr"]).expect_ok();
    assert_eq!(arrival(&w, "login")["state"], "waiting_approval");
    assert_eq!(on_origin(&w), "");
    assert!(w.home.gh_calls().is_empty());

    w.kk(&["approve", "login"]).expect_ok();
    // The next command that names the thread pushes.
    w.kk(&["close", "login"]).expect_ok();
    assert_eq!(on_origin(&w), tip);
    assert_eq!(creates(&w).len(), 1);
}

#[test]
fn a_revision_with_no_description_is_named_and_nothing_is_pushed() {
    let (w, login, _) = login(PRS_ON);
    // An empty revision with no description, below a described one. Kiki
    // skips it when it finds the finished tip, but jj will not push it.
    w.home.jj(&login.workspace, &["new"]);
    std::fs::write(login.workspace.join("more.txt"), "more\n").unwrap();
    w.home
        .jj(&login.workspace, &["commit", "-m", "Add more to the page"]);
    let undescribed = w.home.commit(&login.workspace, "@--");

    let run = w.kk(&["close", "login", "--pr", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "no_description");
    let message = run.json()["error"]["message"].as_str().unwrap().to_string();
    assert!(message.contains(&undescribed[..8]), "{message}");
    assert_eq!(w.thread("login")["lifecycle"], "active");
    assert!(w.home.gh_calls().is_empty());
    assert_eq!(pushes(&w), 0);
}

#[test]
fn a_bookmark_that_somebody_else_moved_is_not_pushed() {
    let (w, _, _) = login(PRS_ON);
    w.home.jj(
        &w.repo,
        &[
            "bookmark",
            "set",
            "login",
            "-r",
            "root()",
            "--allow-backwards",
        ],
    );
    let run = w.kk(&["close", "login", "--pr", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "bookmark_moved");
    assert!(w.home.gh_calls().is_empty());
    assert_eq!(pushes(&w), 0);
}

#[test]
fn when_the_branch_on_github_moved_jj_refuses_and_the_thread_is_active() {
    let (w, _, _) = login(PRS_ON);
    // `login` was pushed once, at trunk. Then someone else moved it on
    // GitHub, and this Mac has not fetched since.
    let trunk = w.home.commit(&w.repo, "main");
    w.home.jj(&w.repo, &["git", "push", "--bookmark", "login"]);
    w.home.jj(
        &w.repo,
        &["new", "main", "--no-edit", "-m", "Someone else's work"],
    );
    let other = w
        .home
        .commit(&w.repo, "description(exact:\"Someone else's work\n\")");
    w.home.jj(&w.repo, &["git", "push", "--change", &other]);
    let origin = w.home.path().join("app-origin.git");
    let moved = w
        .home
        .command("/usr/bin/git")
        .args(["--git-dir", origin.to_str().unwrap(), "update-ref"])
        .args(["refs/heads/login", &other, &trunk])
        .output()
        .unwrap();
    assert!(moved.status.success(), "{moved:?}");

    let run = w.kk(&["close", "login", "--pr", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "pr_refused");
    assert_eq!(w.thread("login")["lifecycle"], "active");
    assert_eq!(arrival(&w, "login")["state"], "returned");
    assert!(creates(&w).is_empty());
    assert_eq!(w.home.events_of("pr_refused").len(), 1);
}

#[test]
fn killed_after_gh_opened_it_the_pull_request_is_found_and_not_opened_twice() {
    let (w, _, tip) = login(PRS_ON);
    w.home.stop_at("pull_request.create:after");
    let run = w.kk(&["close", "login", "--pr"]);
    assert_eq!(run.code, None, "it was killed: {}", run.stderr);
    assert_eq!(creates(&w).len(), 1);
    assert_eq!(arrival(&w, "login")["pr_url"], Value::Null);

    // The next command that names the thread goes on.
    w.kk(&["close", "login"]).expect_ok();
    assert_eq!(creates(&w).len(), 1);
    let arrival = arrival(&w, "login");
    assert_eq!(arrival["pr_url"], "https://github.com/kiki-test/app/pull/1");
    assert_eq!(arrival["pushed_tip"], json!(tip));
    assert_eq!(w.home.events_of("pr_reused").len(), 1);
}

#[test]
fn while_its_pull_request_is_open_the_thread_does_not_follow_trunk() {
    let (w, _, tip) = login(PRS_ON);
    w.kk(&["close", "login", "--pr"]).expect_ok();
    let base = w.thread("login")["synced_base"].clone();
    w.home.move_trunk(&w.repo, "news.txt");
    w.home.jj(&w.repo, &["git", "fetch"]);
    w.kk(&["ls"]).expect_ok();

    assert!(w.home.base_updates(&w.id("login")).is_empty());
    let row = w.thread("login");
    assert_eq!(row["synced_base"], base);
    assert_eq!(row["tip_commit"], json!(tip));
    assert_eq!(row["lifecycle"], "proposed");
}

#[test]
fn a_squash_merge_on_github_is_noticed_and_kiki_never_merges() {
    let (w, _, _) = login(PRS_ON);
    w.kk(&["close", "login", "--pr"]).expect_ok();
    // The reviewer squashes it on GitHub, and a fetch brings it.
    w.home.land(
        &w.repo,
        &[(
            "Add a login page (#1)",
            &[("login.txt", Some("a login page\n"))],
        )],
    );
    w.kk(&["ls"]).expect_ok();

    let row = w.thread("login");
    assert_eq!(row["lifecycle"], "arrived");
    assert_eq!(row["arrived_how"], "landed");
    assert_eq!(arrival(&w, "login")["state"], "arrived");
    assert_eq!(creates(&w).len(), 1);
}

#[test]
fn a_pull_request_closed_without_merging_makes_the_thread_active_with_the_reason() {
    let (w, _, _) = login(PRS_ON);
    w.kk(&["close", "login", "--pr"]).expect_ok();
    edit_prs(&w, |all| all[0]["state"] = "CLOSED".into());

    w.kk(&["close", "login"]).expect_ok();
    assert_eq!(w.thread("login")["lifecycle"], "active");
    let arrival = arrival(&w, "login");
    assert_eq!(arrival["state"], "returned");
    assert!(
        arrival["reason"]
            .as_str()
            .unwrap()
            .contains("closed without merging"),
        "{arrival}"
    );
}

#[test]
fn a_new_tip_goes_to_the_same_pull_request_after_a_new_close_and_its_words_stay() {
    let (w, login, _) = login(PRS_ON);
    w.kk(&["close", "login", "--pr"]).expect_ok();

    // The agent finishes more after the push: the thread is active again.
    let newer = w.home.finish(&login, "remember.txt", "Remember the user");
    w.kk(&["ls"]).expect_ok();
    assert_eq!(w.thread("login")["lifecycle"], "active");
    let returned = arrival(&w, "login");
    assert_eq!(returned["state"], "returned");
    assert_eq!(pushes(&w), 1);

    // A new close pushes the new tip to the same pull request.
    w.kk(&["close", "login", "--pr"]).expect_ok();
    assert_eq!(on_origin(&w), newer);
    assert_eq!(pushes(&w), 2);
    assert_eq!(creates(&w).len(), 1);
    let again = arrival(&w, "login");
    assert_eq!(again["pr_url"], "https://github.com/kiki-test/app/pull/1");
    let reused = w.home.events_of("pr_reused");
    assert_eq!(reused.len(), 1);
    assert_eq!(detail(&reused[0])["number"], 1);
}

#[test]
fn the_watcher_asks_about_an_open_pull_request_only_when_trunk_moves() {
    let (w, _, _) = login(PRS_ON);
    w.kk(&["close", "login", "--pr"]).expect_ok();
    let asked = gh_calls(&w).len();
    edit_prs(&w, |all| all[0]["state"] = "CLOSED".into());

    // Trunk has not moved, so a watcher pass does not ask GitHub.
    let watcher = w.home.start_watcher();
    assert_eq!(gh_calls(&w).len(), asked);
    assert_eq!(w.thread("login")["lifecycle"], "proposed");
    drop(watcher);

    // A fetch moves trunk; the next pass asks once and learns it.
    w.home.move_trunk(&w.repo, "news.txt");
    w.home.jj(&w.repo, &["git", "fetch"]);
    let _watcher = w.home.start_watcher();
    wait_for("the thread to be active again", SOON, || {
        (w.thread("login")["lifecycle"] == "active").then_some(())
    });
    let reason = arrival(&w, "login")["reason"].clone();
    assert!(
        reason.as_str().unwrap().contains("closed without merging"),
        "{reason}"
    );
}

/// Kills `kk close --pr` at `point`, then checks that the next command
/// that names the thread finishes: one pull request, at the tip.
fn crash_at(point: &str) {
    let (w, _, tip) = login(PRS_ON);
    w.home.stop_at(point);
    let run = w.kk(&["close", "login", "--pr"]);
    assert_eq!(
        run.code, None,
        "it was not killed at {point}: {}",
        run.stderr
    );

    w.kk(&["close", "login"]).expect_ok();
    assert_eq!(on_origin(&w), tip, "{point}");
    assert_eq!(creates(&w).len(), 1, "{point}");
    let arrival = arrival(&w, "login");
    assert_eq!(arrival["pr_url"], "https://github.com/kiki-test/app/pull/1");
    assert_eq!(arrival["pushed_tip"], json!(tip));
    assert_eq!(w.thread("login")["lifecycle"], "proposed");
}

#[test]
fn killed_before_the_push_the_next_command_pushes() {
    crash_at("pull_request.push:before");
}

#[test]
fn killed_after_the_push_the_next_command_opens_the_pull_request() {
    crash_at("pull_request.push:after");
}

#[test]
fn killed_before_gh_opened_it_the_next_command_opens_it() {
    crash_at("pull_request.create:before");
}

#[test]
fn checks_run_first_and_a_tip_finished_meanwhile_is_the_one_pushed() {
    let (w, login, _) = login(&format!("{PRS_ON}[arrive.trunk]\nchecks = [\"true\"]\n"));
    w.kk(&["close", "login", "--pr"]).expect_ok();
    assert!(w.home.gh_calls().is_empty());
    // Before the push, a new tip only runs the gates again.
    let newer = w.home.finish(&login, "remember.txt", "Remember the user");
    wait_for("the pull request", SOON, || {
        w.kk(&["close", "login"]).expect_ok();
        arrival(&w, "login")["pr_url"].as_str().map(str::to_string)
    });
    assert_eq!(arrival(&w, "login")["pushed_tip"], json!(newer));
    assert_eq!(on_origin(&w), newer);
    assert_eq!(creates(&w).len(), 1);
}
