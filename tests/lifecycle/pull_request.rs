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
    // `--pr` is owner only (`09-commands.md#kk-close`).
    run.expect_code(3);
    assert_eq!(run.json()["error"]["reason"], "owner_only");
    assert!(w.home.gh_calls().is_empty());
    assert_eq!(pushes(&w), 0);
}

/// A push that fails because the remote cannot be reached is no refusal:
/// the arrival stays `ready`, and the command says that an outside tool
/// failed, with exit code 5 (`09-commands.md#exit-codes`). The next
/// command that names the thread pushes again.
#[test]
fn a_push_that_cannot_reach_the_remote_keeps_the_wish_to_arrive() {
    let (w, _, tip) = login(PRS_ON);
    w.home.jj_fault(
        "offline",
        json!({
            "match": ["git", "push"],
            "action": "fail",
            "exit_code": 1,
            "stderr": "Error: failed to connect to github.com: Could not resolve host",
        }),
    );
    let run = w.kk(&["close", "login", "--pr", "--json"]);
    run.expect_code(5);
    assert_eq!(run.json()["error"]["reason"], "push_failed");
    let waiting = arrival(&w, "login");
    assert_eq!(waiting["state"], "ready");
    assert_eq!(waiting["pushed_tip"], Value::Null);
    assert_eq!(w.thread("login")["lifecycle"], "proposed");
    assert!(w.home.events_of("pr_refused").is_empty());
    assert_eq!(w.home.events_of("push_failed").len(), 1);
    assert_eq!(on_origin(&w), "");
    assert!(w.home.gh_calls().is_empty());

    w.kk(&["close", "login"]).expect_ok();
    assert_eq!(on_origin(&w), tip);
    assert_eq!(creates(&w).len(), 1);
    assert_eq!(arrival(&w, "login")["pushed_tip"], json!(tip));
}

/// `gh` missing, then signed out (`14-testing.md#fakes`): the push went
/// through, so the pull request is still due, and each command says that
/// an outside tool failed, with exit code 5. With `gh` working again, the
/// next command opens it.
#[test]
fn without_a_working_gh_the_pull_request_stays_due() {
    let (w, _, tip) = login(PRS_ON);
    let gh = w.home.layout().program("gh");
    std::fs::remove_file(&gh).unwrap();
    let run = w.kk(&["close", "login", "--pr", "--json"]);
    run.expect_code(5);
    assert_eq!(run.json()["error"]["reason"], "gh_failed");
    let waiting = arrival(&w, "login");
    assert_eq!(waiting["state"], "ready");
    assert_eq!(waiting["pushed_tip"], json!(tip));
    assert_eq!(waiting["pr_url"], Value::Null);

    std::os::unix::fs::symlink(super::support::KK_TEST, &gh).unwrap();
    let signed_out = w.home.layout().gh().join("signed-out");
    std::fs::create_dir_all(signed_out.parent().unwrap()).unwrap();
    std::fs::write(&signed_out, "").unwrap();
    let run = w.kk(&["close", "login", "--json"]);
    run.expect_code(5);
    assert_eq!(run.json()["error"]["reason"], "gh_failed");
    assert_eq!(arrival(&w, "login")["pr_url"], Value::Null);
    assert!(w.home.events_of("pr_refused").is_empty());
    assert_eq!(pushes(&w), 1);

    std::fs::remove_file(&signed_out).unwrap();
    w.kk(&["close", "login"]).expect_ok();
    assert_eq!(creates(&w).len(), 1);
    assert_eq!(pushes(&w), 1);
    assert_eq!(
        arrival(&w, "login")["pr_url"],
        "https://github.com/kiki-test/app/pull/1"
    );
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

/// What a run of `kk close login` could change.
fn settled(w: &World) -> Value {
    json!({
        "arrivals": w.home.rows("SELECT * FROM arrivals ORDER BY arrival_id"),
        "threads": w.home.rows("SELECT thread_id, lifecycle, bookmark_commit FROM threads"),
        "operations": w.home.rows("SELECT operation_id, state FROM operations ORDER BY operation_id"),
        "events": w.home.events().len(),
        "gh": w.home.gh_calls().len(),
        "pushes": pushes(w),
        "origin": on_origin(w),
    })
}

/// The crash test steps (`14-testing.md#crash-tests`): kill `kk close
/// --pr` at `point`, then the next command that names the thread
/// finishes: one push of the tip, one pull request. Running that command
/// again changes nothing.
///
/// An undo point is reached only when a push fails, so for one the push
/// first fails once, as if offline.
fn crash_at(point: &str) {
    let (w, _, tip) = login(PRS_ON);
    if point.contains(".undo") || point.contains("undone") {
        w.home.jj_fault(
            "offline",
            json!({
                "match": ["git", "push"],
                "action": "fail",
                "exit_code": 1,
                "stderr": "Error: failed to connect to github.com",
            }),
        );
    }
    w.home.stop_at(point);
    let run = w.kk(&["close", "login", "--pr"]);
    assert_eq!(
        run.code, None,
        "it was not killed at {point}: {}",
        run.stderr
    );
    std::fs::remove_file(w.home.layout().stop_at()).ok();

    w.kk(&["close", "login"]).expect_ok();
    assert_eq!(on_origin(&w), tip, "{point}");
    assert_eq!(creates(&w).len(), 1, "{point}");
    let arrival = arrival(&w, "login");
    assert_eq!(arrival["pr_url"], "https://github.com/kiki-test/app/pull/1");
    assert_eq!(arrival["pushed_tip"], json!(tip));
    assert_eq!(arrival["state"], "ready", "{point}");
    assert_eq!(w.thread("login")["lifecycle"], "proposed");
    assert!(w.home.events_of("pr_refused").is_empty(), "{point}");

    let before = settled(&w);
    w.kk(&["close", "login"]).expect_ok();
    let after = settled(&w);
    // `kk close` of a thread whose pull request is open asks GitHub once
    // whether it was closed, and changes nothing else.
    assert_eq!(after["arrivals"], before["arrivals"], "{point}");
    assert_eq!(after["threads"], before["threads"], "{point}");
    assert_eq!(after["operations"], before["operations"], "{point}");
    assert_eq!(after["pushes"], before["pushes"], "{point}");
    assert_eq!(after["origin"], before["origin"], "{point}");
    assert_eq!(creates(&w).len(), 1, "{point}");
}

/// One test per stop point, so they run in parallel.
macro_rules! crash_tests {
    ($($name:ident => $point:literal,)*) => {
        const CRASH_POINTS: &[&str] = &[$($point),*];
        $(
            #[test]
            fn $name() {
                crash_at($point);
            }
        )*
    };
}

crash_tests! {
    killed_before_moving_the_bookmark => "arrive.move_bookmark:before",
    killed_after_moving_the_bookmark => "arrive.move_bookmark:after",
    killed_before_the_push_the_next_command_pushes => "arrive.push:before",
    killed_after_the_push_the_next_command_opens_the_pull_request => "arrive.push:after",
    killed_before_recording_the_push => "arrive.finish:before",
    killed_before_undoing_the_push => "arrive.push.undo:before",
    killed_after_undoing_the_push => "arrive.push.undo:after",
    killed_before_undoing_the_bookmark => "arrive.move_bookmark.undo:before",
    killed_after_undoing_the_bookmark => "arrive.move_bookmark.undo:after",
    killed_before_marking_the_push_undone => "arrive.undone:before",
    killed_before_gh_opened_it_the_next_command_opens_it => "pull_request.create:before",
}

/// The crash tests read kiki's own list of the push's stop points, so
/// none is left out (`14-testing.md#crash-tests`). Opening the pull
/// request is not in the journal; its two stop points are listed here.
#[test]
fn the_crash_tests_cover_every_stop_point() {
    use kiki::arrive::pull_request::PUSH_FOR_PR;
    let mut wanted = kiki::operations::forward_stop_points(&PUSH_FOR_PR);
    wanted.extend(kiki::operations::undo_stop_points(&PUSH_FOR_PR));
    wanted.extend([
        "pull_request.create:before".to_string(),
        "pull_request.create:after".to_string(),
    ]);
    let mut covered: Vec<String> = CRASH_POINTS.iter().map(|p| p.to_string()).collect();
    // Tested by its own test above, which also checks the event.
    covered.push("pull_request.create:after".to_string());
    wanted.sort();
    covered.sort();
    assert_eq!(covered, wanted);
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
