//! Closing finished work: proposing it, its checks and approval, and
//! folding a helper into its parent. The rows are in the "Closing and
//! arriving" table of `docs/reference/book/14-testing.md`, and the rules
//! in `docs/reference/book/07-publishing.md`.
//!
//! A family here is a thread `auth` with a helper `helper` that its agent
//! made, both without a harness, so they are fast. A test that needs an
//! agent gives one with [`support::Home::live_agent`] and sends its hooks.
//! Checks run as real detached `kk run-check` processes, so the tests wait
//! for their results with a time limit; nothing sleeps.

use std::path::PathBuf;

use kiki::arrive::fold::FOLD;
use kiki::operations::{forward_stop_points, undo_stop_points};
use serde_json::{Value, json};

use super::support::{Thread, wait_for};
use super::{SOON, World, read, world};

/// A thread `auth` and its helper `helper`, which `auth`'s agent made.
/// Both have bookmarks where kiki put them. The helper has one finished
/// revision, `tip`. `auth` has unfinished work in `wip.txt`.
struct Family {
    w: World,
    auth: Thread,
    helper: Thread,
    trunk: String,
    tip: String,
}

/// The settings every family uses, plus `more`: no quiet period, so an
/// idle parent's moment comes at once.
fn family(more: &str) -> Family {
    let w = world();
    w.home
        .write_config(&format!("[update]\nquiet_period = \"0s\"\n{more}"));
    let trunk = w.home.commit(&w.repo, "main");
    let auth = w.home.add_thread(&w.repo, &w.repo_id, "auth");
    w.home.add_bookmark(&w.repo, &auth);
    let helper = w
        .home
        .add_child(&w.repo, &w.repo_id, "helper", &auth, &trunk);
    w.home.write_db(|tx| {
        tx.execute(
            "UPDATE threads SET created_by = ?1 WHERE thread_id = ?2",
            [&auth.id, &helper.id],
        )
        .unwrap();
    });
    w.home.add_bookmark(&w.repo, &helper);
    std::fs::write(auth.workspace.join("wip.txt"), "half done\n").unwrap();
    let tip = w.home.finish(&helper, "helper.txt", "Add the helper");
    Family {
        w,
        auth,
        helper,
        trunk,
        tip,
    }
}

impl Family {
    /// Runs `kk` as `auth`'s agent, in its folder.
    fn as_auth(&self, args: &[&str]) -> super::Run {
        self.w.home.kk_env(
            &self.auth.workspace,
            args,
            &[("KIKI_THREAD", &self.auth.id)],
        )
    }

    fn row(&self, slug: &str) -> Value {
        self.w.thread(slug)
    }

    fn arrival(&self) -> Value {
        self.w
            .home
            .rows(&format!(
                "SELECT * FROM arrivals WHERE thread_id = '{}' ORDER BY created_at DESC",
                self.helper.id
            ))
            .into_iter()
            .next()
            .expect("an arrival")
    }

    /// Runs `kk status helper` until the arrival is in `state`. Status
    /// collects check results and starts the helper's checks.
    fn until_arrival(&self, state: &str) -> Value {
        wait_for(&format!("the arrival to be {state}"), SOON, || {
            self.w.kk(&["status", "helper"]).expect_ok();
            let arrival = self.arrival();
            (arrival["state"] == state).then_some(arrival)
        })
    }

    /// The parent's commit below `@`: its newest finished revision.
    fn auth_below_at(&self) -> String {
        self.w.home.commit(&self.auth.workspace, "@-")
    }

    /// Waits until no runner of a started check is alive. A runner is
    /// known by its process id and start time, as kiki knows it.
    fn checks_settle(&self) {
        wait_for("the started checks to end", SOON, || {
            let alive = self
                .w
                .home
                .rows("SELECT pid, start_time FROM arrival_checks WHERE pid IS NOT NULL")
                .iter()
                .any(|row| {
                    let pid = row["pid"].as_i64().unwrap() as u32;
                    kiki::outside::fake::start_time_of(pid) == row["start_time"].as_i64()
                });
            let waiting = !self
                .w
                .home
                .rows("SELECT 1 FROM arrival_checks WHERE state = 'waiting' AND pid IS NULL")
                .is_empty();
            (!alive && !waiting).then_some(())
        });
    }

    fn notes(&self, thread: &Thread, kind: &str) -> Vec<Value> {
        self.w.home.rows(&format!(
            "SELECT * FROM notes WHERE thread_id = '{}' AND kind = '{kind}' ORDER BY created_at",
            thread.id
        ))
    }

    /// Asserts that the helper folded into `auth` and was cleaned up.
    fn assert_folded(&self) {
        let auth = self.row("auth");
        assert_eq!(auth["tip_commit"], json!(self.tip));
        assert_eq!(self.auth_below_at(), self.tip);
        // The parent's unfinished work sits on top, with the same bytes.
        assert_eq!(read(&self.auth.workspace.join("wip.txt")), "half done\n");
        let helper = self.row("helper");
        assert_eq!(helper["lifecycle"], "closed");
        assert_eq!(helper["arrived_how"], "folded");
        assert!(!self.helper.workspace.exists());
        let bookmarks = self.w.bookmarks();
        assert!(!bookmarks.contains("helper "), "{bookmarks}");
        assert!(
            bookmarks.contains(&format!("auth {}", self.tip)),
            "{bookmarks}"
        );
        assert_eq!(self.arrival()["state"], "arrived");
    }
}

#[test]
fn the_parents_agent_folds_its_helper_and_the_output_names_both_old_tips() {
    let f = family("");
    let run = f.as_auth(&["close", "helper"]);
    run.expect_ok();
    assert!(
        run.stdout.contains(&format!(
            "folded    {}, 1 revision(s), into auth",
            &f.tip[..8]
        )),
        "{}",
        run.stdout
    );
    assert!(
        run.stdout.contains(&format!(
            "before    auth was {}, helper was {}",
            &f.trunk[..8],
            &f.tip[..8]
        )),
        "{}",
        run.stdout
    );
    assert!(run.stdout.contains("trash     "), "{}", run.stdout);
    f.assert_folded();
    let record: Value = serde_json::from_str(f.arrival()["fold_record"].as_str().unwrap()).unwrap();
    assert_eq!(record["parent_old_tip"], json!(f.trunk));
    assert_eq!(record["child_tip"], json!(f.tip));
    // The parent's agent is told.
    let notes = f.notes(&f.auth, "folded");
    assert_eq!(notes.len(), 1);
    assert!(notes[0]["text"].as_str().unwrap().contains("helper folded"));
    assert_eq!(f.w.home.events_of("folded").len(), 1);
}

/// The row "Folded: `kk resume`. At the parent's tip": the newest
/// finished tip of the parent, which now holds the helper's work too.
/// The helper is a child of its parent again, and the event names its
/// old revision.
#[test]
fn a_folded_helper_reopens_at_its_parents_tip() {
    let f = family("");
    f.as_auth(&["close", "helper"]).expect_ok();
    f.assert_folded();
    // The parent finishes more work after the fold.
    let newer = f.w.home.finish(&f.auth, "more.txt", "More");
    f.w.kk(&["ls"]).expect_ok();
    assert_eq!(f.row("auth")["tip_commit"], json!(newer));

    f.w.home.save_conversation(&f.helper);
    let run = f.w.kk(&["resume", "helper", "--json"]);
    run.expect_ok();
    assert_eq!(run.json()["start"], json!(newer));
    let helper = f.row("helper");
    assert_eq!(helper["lifecycle"], "active");
    assert_eq!(helper["parent_id"], json!(f.auth.id));
    assert_eq!(helper["synced_base"], json!(newer));
    assert_eq!(f.w.home.commit(&f.helper.workspace, "@-"), newer);
    assert_eq!(
        read(&f.helper.workspace.join("helper.txt")),
        "Add the helper\n"
    );
    let reopened = f.w.home.events_of("thread_reopened");
    assert_eq!(reopened.len(), 1);
    let shown = super::detail(&reopened[0]);
    assert_eq!(shown["old_revisions"], json!([f.tip]), "{shown:#}");
}

#[test]
fn an_owners_child_with_no_terminal_exits_3_naming_fold_and_keep() {
    let f = family("");
    f.w.home.write_db(|tx| {
        tx.execute(
            "UPDATE threads SET created_by = NULL WHERE thread_id = ?1",
            [&f.helper.id],
        )
        .unwrap();
    });
    let run = f.w.kk(&["close", "helper", "--json"]);
    run.expect_code(3);
    let message = run.json()["error"]["message"].as_str().unwrap().to_string();
    assert!(message.contains("--fold or --keep"), "{message}");
    assert_eq!(f.row("helper")["lifecycle"], "active");
    assert!(f.w.home.rows("SELECT * FROM arrivals").is_empty());

    // At a terminal, no to the fold, then yes to keeping it.
    let mut terminal = f.w.home.kk_at_terminal(&f.w.repo, &["close", "helper"]);
    let screen = terminal.wait_for("Fold it into auth?");
    assert!(screen.contains("fold    into auth"), "{screen}");
    terminal.type_line("n");
    terminal.wait_for("Keep its revisions instead");
    terminal.type_line("y");
    let run = terminal.finish();
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(f.row("helper")["lifecycle"], "closed");
    assert!(f.w.commit_exists(&f.tip));
    assert_eq!(f.row("auth")["tip_commit"], Value::Null);
}

#[test]
fn only_the_owner_or_the_parents_agent_may_fold() {
    let f = family("");
    let other = f.w.home.add_thread(&f.w.repo, &f.w.repo_id, "other");
    // `other`'s agent made `helper`, so `helper` is in its reach. But
    // `helper` folds into `auth`, so only `auth`'s agent or the owner may
    // fold it.
    f.w.home.write_db(|tx| {
        tx.execute(
            "UPDATE threads SET created_by = ?1 WHERE thread_id = ?2",
            [&other.id, &f.helper.id],
        )
        .unwrap();
    });
    let run = f.w.home.kk_env(
        &other.workspace,
        &["close", "helper", "--json"],
        &[("KIKI_THREAD", &other.id)],
    );
    run.expect_code(3);
    assert_eq!(run.json()["error"]["reason"], "not_parent_agent");
    assert_eq!(f.row("helper")["lifecycle"], "active");
}

#[test]
fn a_check_runs_at_the_exact_tip_in_its_own_workspace_which_then_goes_to_the_trash() {
    let f = family("[arrive.parent]\nchecks = [\"test -f helper.txt && test ! -f wip.txt\"]\n");
    let run = f.as_auth(&["close", "helper", "--json"]);
    run.expect_ok();
    assert_eq!(run.json()["lifecycle"], "proposed");
    assert_eq!(f.row("helper")["lifecycle"], "proposed");
    let arrival = f.until_arrival("ready");
    assert_eq!(arrival["tip"], json!(f.tip));

    let checks = f.w.home.rows("SELECT * FROM arrival_checks");
    assert_eq!(checks.len(), 1, "{checks:?}");
    assert_eq!(checks[0]["state"], "passed");
    assert_eq!(checks[0]["tip"], json!(f.tip));
    let folder = PathBuf::from(checks[0]["workspace"].as_str().unwrap());
    assert!(!folder.exists());
    let trash = f.w.home.rows("SELECT * FROM trash WHERE kind = 'check'");
    assert_eq!(trash.len(), 1, "{trash:?}");
    assert!(PathBuf::from(trash[0]["trash_path"].as_str().unwrap()).exists());
    assert!(
        !f.w.workspaces()
            .iter()
            .any(|name| name.starts_with("kiki-check-"))
    );

    // Ready, it waits for the parent; the agent's `kk sync` folds it.
    let run = f.as_auth(&["sync"]);
    run.expect_ok();
    assert!(run.stdout.contains("folded    "), "{}", run.stdout);
    f.assert_folded();
}

#[test]
fn a_failed_check_wakes_the_helper_and_after_two_attempts_it_is_blocked() {
    let f = family(
        "[arrive.parent]\nchecks = [\"seq 1 300; echo broken; exit 3\"]\ncheck_attempts = 2\n",
    );
    let run = f.as_auth(&["close", "helper", "--json"]);
    run.expect_ok();
    assert_eq!(run.json()["lifecycle"], "proposed");
    let arrival = f.until_arrival("wanted");
    assert_eq!(arrival["check_tries"], 1);
    assert_eq!(f.row("helper")["lifecycle"], "active");

    // The helper is woken with the last 200 lines of output.
    let notes = f.notes(&f.helper, "check_failed");
    assert_eq!(notes.len(), 1);
    let text = notes[0]["text"].as_str().unwrap();
    assert!(text.contains("ended with code 3"), "{text}");
    assert!(text.contains("broken"), "{text}");
    assert!(text.contains("\n102\n"), "{text}");
    assert!(!text.contains("\n101\n"), "{text}");
    assert!(notes[0]["wake_id"].is_string());
    // The parent is told too.
    assert_eq!(f.notes(&f.auth, "child_result").len(), 1);
    assert!(f.w.home.events_of("gate_failed").is_empty());

    // A new finished tip is proposed again with no new `kk close`.
    let fix = f.w.home.finish(&f.helper, "fix.txt", "Try a fix");
    f.w.kk(&["status", "helper"]).expect_ok();
    assert_eq!(f.row("helper")["lifecycle"], "proposed");
    assert_eq!(f.arrival()["tip"], json!(fix));
    let arrival = f.until_arrival("wanted");
    assert_eq!(arrival["check_tries"], 2);

    // Kiki stops proposing: the helper is blocked, and the owner and the
    // parent are told.
    let status = f.w.kk(&["status", "helper", "--json"]);
    let conditions = status.json()["conditions"].clone();
    assert!(
        conditions.as_array().unwrap().contains(&json!("blocked")),
        "{conditions}"
    );
    assert_eq!(f.w.home.events_of("gate_failed").len(), 1);
    let told = f.notes(&f.auth, "child_result");
    assert_eq!(told.len(), 2);
    assert!(
        told[1]["text"]
            .as_str()
            .unwrap()
            .contains("Kiki stops proposing")
    );
    // `kk wait --for blocked` sees it, though the agent is not blocked.
    f.w.kk(&["wait", "helper", "--for", "blocked", "--timeout", "0s"])
        .expect_ok();
    f.w.home.finish(&f.helper, "more.txt", "Another try");
    f.w.kk(&["status", "helper"]).expect_ok();
    assert_eq!(f.row("helper")["lifecycle"], "active");
    assert_eq!(f.arrival()["state"], "wanted");

    // A new `kk close` resets the count; `--cancel` drops the wish.
    let run = f.as_auth(&["close", "helper", "--json"]);
    run.expect_ok();
    assert_eq!(f.arrival()["check_tries"], 0);
    assert_eq!(f.row("helper")["lifecycle"], "proposed");
    let run = f.as_auth(&["close", "helper", "--cancel", "--json"]);
    run.expect_ok();
    assert_eq!(f.row("helper")["lifecycle"], "active");
    let arrival = f.arrival();
    assert_eq!(arrival["state"], "returned");
    // The check that the last close started runs on by itself. Wait for
    // it to end, so it never writes into a home the test deletes.
    f.checks_settle();
}

#[test]
fn a_check_that_never_ends_is_stopped_at_its_timeout_with_the_repo_lock_free() {
    let f = family("[arrive.parent]\nchecks = [\"sleep 600\"]\ncheck_timeout = \"1m\"\n");
    f.as_auth(&["close", "helper"]).expect_ok();
    // The runner claims its check, then waits on the test clock.
    let pid = wait_for("the check to run", SOON, || {
        f.w.home
            .rows("SELECT pid FROM arrival_checks WHERE state = 'running'")
            .first()
            .and_then(|row| row["pid"].as_i64())
    });
    let until = f.w.home.waiting_until(pid as u32, "check");
    let lock = format!("repo-{}.lock", f.w.repo_id);
    assert!(f.w.home.try_lock(&lock).is_some());
    f.w.home.set_clock(until + 1);
    let arrival = f.until_arrival("wanted");
    assert_eq!(arrival["check_tries"], 1);
    let checks = f.w.home.rows("SELECT * FROM arrival_checks");
    assert_eq!(checks[0]["state"], "timed_out");
    let text = f.notes(&f.helper, "check_failed")[0]["text"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(text.contains("ran longer than its limit of 60s"), "{text}");
}

/// The gates restart when the tip changes, while the check at the old tip
/// may still run in its own workspace. The check at the new tip gets a
/// workspace of its own: jj would refuse a second workspace with the same
/// name. The check here waits for a file the test writes, so both run at
/// once on every machine, however slow.
#[test]
fn a_check_at_a_new_tip_runs_beside_the_check_at_the_old_tip() {
    let f = family("[arrive.parent]\nchecks = [\"while [ ! -f ../go ]; do sleep 0.02; done\"]\n");
    f.as_auth(&["close", "helper"]).expect_ok();
    wait_for("the first check to run", SOON, || {
        (!f.w
            .home
            .rows("SELECT 1 FROM arrival_checks WHERE state = 'running'")
            .is_empty())
        .then_some(())
    });
    let newer =
        f.w.home
            .finish(&f.helper, "more.txt", "Add more to the helper");
    let running = wait_for("both checks to run", SOON, || {
        f.w.kk(&["status", "helper"]).expect_ok();
        let rows = f
            .w
            .home
            .rows("SELECT tip, workspace FROM arrival_checks WHERE state = 'running' ORDER BY tip");
        (rows.len() == 2).then_some(rows)
    });
    assert_ne!(running[0]["workspace"], running[1]["workspace"]);
    std::fs::write(f.w.home.state_dir().join("checks/go"), "").unwrap();
    let arrival = f.until_arrival("ready");
    assert_eq!(arrival["tip"], json!(newer));
    let failed =
        f.w.home
            .rows("SELECT * FROM arrival_checks WHERE state = 'failed'");
    assert!(failed.is_empty(), "{failed:#?}");
    f.checks_settle();
}

#[test]
fn a_check_whose_process_is_gone_runs_again_and_after_3_tries_counts_as_a_failure() {
    let f = family("[arrive.parent]\nchecks = [\"true\"]\n");
    // Each runner is killed as soon as it claims its check. A stop point
    // is taken once, so it is set again for the next runner.
    f.w.home.stop_at("check.claimed");
    f.as_auth(&["close", "helper"]).expect_ok();
    for attempt in 1..=3 {
        wait_for(&format!("runner {attempt} to be killed"), SOON, || {
            (!f.w.home.layout().stop_at().exists()).then_some(())
        });
        if attempt < 3 {
            f.w.home.stop_at("check.claimed");
        }
        wait_for(&format!("try {attempt} to be lost"), SOON, || {
            f.w.kk(&["status", "helper"]).expect_ok();
            let rows = f.w.home.rows(&format!(
                "SELECT state FROM arrival_checks WHERE try = {attempt}"
            ));
            (rows.first().is_some_and(|row| row["state"] == "failed")).then_some(())
        });
    }
    let arrival = f.until_arrival("wanted");
    assert_eq!(arrival["check_tries"], 1);
    assert_eq!(f.w.home.events_of("check_lost").len(), 3);
    let text = f.notes(&f.helper, "check_failed")[0]["text"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(text.contains("ended 3 times without a result"), "{text}");
}

#[test]
fn a_result_written_after_its_starter_died_is_read_and_not_run_again() {
    let f = family("[arrive.parent]\nchecks = [\"echo ran >> ../runs.txt\"]\n");
    // The `kk` that starts the check is killed right after it starts it.
    f.w.home.stop_at("check.start:after");
    let run = f.as_auth(&["close", "helper"]);
    assert_eq!(run.signal, Some(libc::SIGKILL), "{run:?}");
    std::fs::remove_file(f.w.home.layout().stop_at()).ok();
    f.until_arrival("ready");
    let runs = read(&f.w.home.state_dir().join("checks/runs.txt"));
    assert_eq!(runs, "ran\n");
    assert_eq!(f.w.home.rows("SELECT * FROM arrival_checks").len(), 1);
}

#[test]
fn human_approval_holds_the_fold_until_kk_approve() {
    let f = family("[arrive.parent]\napproval = \"human\"\n");
    let run = f.as_auth(&["close", "helper", "--json"]);
    run.expect_ok();
    assert_eq!(f.arrival()["state"], "waiting_approval");
    assert_eq!(f.row("helper")["lifecycle"], "proposed");
    assert_eq!(f.w.home.events_of("approval_wanted").len(), 1);

    // Only the owner approves.
    let run = f.as_auth(&["approve", "helper", "--json"]);
    run.expect_code(3);

    let run = f.w.kk(&["approve", "helper"]);
    run.expect_ok();
    assert!(run.stdout.contains(&f.tip[..8]), "{}", run.stdout);
    assert!(
        run.stdout.contains("1 revision(s), 1 file(s)"),
        "{}",
        run.stdout
    );
    assert!(run.stdout.contains("approved; folded"), "{}", run.stdout);
    f.assert_folded();
    assert_eq!(f.arrival()["approved_tip"], json!(f.tip));

    // Nothing waits any more.
    let run = f.w.kk(&["approve", "helper", "--json"]);
    run.expect_code(4);
}

#[test]
fn a_fold_waits_while_the_helper_has_an_unsaved_file() {
    let f = family("[arrive.parent]\napproval = \"human\"\n");
    f.as_auth(&["close", "helper"]).expect_ok();
    // A file over jj's size limit appears after the close: jj will not
    // save it, so folding now could lose it.
    let big = vec![b'x'; 2 * 1024 * 1024];
    std::fs::write(f.helper.workspace.join("big.bin"), &big).unwrap();
    let run = f.w.kk(&["approve", "helper"]);
    run.expect_ok();
    assert!(run.stdout.contains("big.bin"), "{}", run.stdout);
    assert_eq!(f.arrival()["state"], "ready");
    assert_eq!(f.row("auth")["tip_commit"], Value::Null);
    assert!(f.helper.workspace.join("big.bin").is_file());

    // Once it is ignored, the fold goes on.
    std::fs::write(f.helper.workspace.join(".gitignore"), "big.bin\n").unwrap();
    f.w.kk(&["sync", "auth"]).expect_ok();
    assert_eq!(f.row("auth")["tip_commit"], json!(f.tip));
}

#[test]
fn a_rejection_makes_the_helper_active_with_the_reason_and_no_wake() {
    let f = family("[arrive.parent]\napproval = \"human\"\n");
    f.as_auth(&["close", "helper"]).expect_ok();
    let run = f.w.kk(&["approve", "helper", "--reject", "-m", "no tests"]);
    run.expect_ok();
    assert!(run.stdout.contains("rejected"), "{}", run.stdout);
    assert_eq!(f.row("helper")["lifecycle"], "active");
    assert_eq!(f.arrival()["state"], "returned");
    let notes = f.notes(&f.helper, "returned");
    assert_eq!(notes.len(), 1);
    assert!(notes[0]["text"].as_str().unwrap().contains("no tests"));
    assert!(notes[0]["wake_id"].is_null());
    // `--reject` needs a reason.
    f.w.kk(&["approve", "helper", "--reject"]).expect_code(2);
}

/// `kk inbox` is the one list of what waits for the owner, so work that
/// waits for approval is in it, and its choices answer as `kk approve`
/// does (D-0038).
#[test]
fn the_inbox_lists_work_that_waits_for_approval_and_takes_the_answer() {
    let f = family("[arrive.parent]\napproval = \"human\"\n");
    f.as_auth(&["close", "helper"]).expect_ok();

    let listed = f.w.kk(&["inbox", "--json"]);
    listed.expect_ok();
    let waiting = listed.json()["waiting"].clone();
    let item = waiting
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["kind"] == "approval_wanted")
        .unwrap_or_else(|| panic!("no approval in {waiting:#}"));
    assert_eq!(item["thread"], "helper");
    assert_eq!(item["choices"], json!(["approve", "reject"]));
    let text = f.w.kk(&["inbox"]);
    assert!(
        text.stdout
            .contains("helper: its proposed work waits for your approval"),
        "{}",
        text.stdout
    );

    // An agent may not answer, and `reject` needs a reason.
    f.as_auth(&["inbox", "helper", "--choose", "approve"])
        .expect_code(3);
    let run = f.w.kk(&["inbox", "helper", "--choose", "reject", "--json"]);
    run.expect_code(2);
    assert_eq!(run.json()["error"]["reason"], "needs_reason");

    let run =
        f.w.kk(&["inbox", "helper", "--choose", "reject", "-m", "no tests"]);
    run.expect_ok();
    assert!(run.stdout.contains("rejected"), "{}", run.stdout);
    assert_eq!(f.row("helper")["lifecycle"], "active");

    // Asked again and approved through the inbox, it folds.
    f.as_auth(&["close", "helper"]).expect_ok();
    let run = f.w.kk(&["inbox", "helper", "--choose", "approve"]);
    run.expect_ok();
    assert!(run.stdout.contains("approved"), "{}", run.stdout);
    let listed = f.w.kk(&["inbox", "--json"]).json();
    assert!(
        listed["waiting"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["kind"] != "approval_wanted"),
        "{listed:#}"
    );
    // The old command is gone.
    f.w.kk(&["repair"]).expect_code(2);
}

#[test]
fn a_new_tip_after_approval_runs_every_gate_again() {
    let f = family("[arrive.parent]\napproval = \"human\"\n");
    // The parent's agent is in a turn, so the approved fold waits.
    let agent = f.w.home.live_agent(&f.auth, "claude-code");
    f.w.home
        .agent_hook(&agent, "UserPromptSubmit", json!({"prompt": "go"}))
        .expect_ok();
    f.as_auth(&["close", "helper"]).expect_ok();
    f.w.kk(&["approve", "helper"]).expect_ok();
    assert_eq!(f.arrival()["state"], "ready");
    assert_eq!(f.arrival()["approved_tip"], json!(f.tip));

    let newer = f.w.home.finish(&f.helper, "more.txt", "More work");
    f.w.kk(&["ls"]).expect_ok();
    let arrival = f.arrival();
    assert_eq!(arrival["tip"], json!(newer));
    assert_eq!(arrival["state"], "waiting_approval");
    assert_eq!(arrival["approved_tip"], Value::Null);
    drop(agent);
}

#[test]
fn a_clean_rebase_after_approval_keeps_it_and_runs_the_checks_again() {
    let f = family("[arrive.parent]\napproval = \"human\"\nchecks = [\"true\"]\n");
    let agent = f.w.home.live_agent(&f.auth, "claude-code");
    f.w.home
        .agent_hook(&agent, "UserPromptSubmit", json!({"prompt": "go"}))
        .expect_ok();
    f.as_auth(&["close", "helper"]).expect_ok();
    f.until_arrival("waiting_approval");
    f.w.kk(&["approve", "helper"]).expect_ok();
    assert_eq!(f.arrival()["state"], "ready");

    // The parent finishes new work in another file. The helper moves onto
    // it cleanly when the owner syncs it.
    std::fs::write(f.auth.workspace.join("auth.txt"), "auth\n").unwrap();
    f.w.home
        .jj(&f.auth.workspace, &["commit", "-m", "Add auth", "auth.txt"]);
    f.w.kk(&["ls"]).expect_ok();
    f.w.kk(&["sync", "helper"]).expect_ok();
    let moved = f.w.home.commit(&f.helper.workspace, "@-");
    assert_ne!(moved, f.tip);
    f.w.kk(&["status", "helper"]).expect_ok();
    let arrival = f.arrival();
    assert_eq!(arrival["tip"], json!(moved));
    assert_eq!(arrival["approved_tip"], json!(moved));
    let checked = f.w.home.rows(&format!(
        "SELECT * FROM arrival_checks WHERE tip = '{moved}'"
    ));
    assert_eq!(checked.len(), 1, "the checks ran again at the new tip");
    f.until_arrival("ready");
    drop(agent);
}

#[test]
fn a_new_tip_that_comes_with_a_base_move_drops_the_approval() {
    let f = family("[arrive.parent]\napproval = \"human\"\n");
    let agent = f.w.home.live_agent(&f.auth, "claude-code");
    f.w.home
        .agent_hook(&agent, "UserPromptSubmit", json!({"prompt": "go"}))
        .expect_ok();
    f.as_auth(&["close", "helper"]).expect_ok();
    assert_eq!(f.arrival()["state"], "waiting_approval");
    f.w.kk(&["approve", "helper"]).expect_ok();
    assert_eq!(f.arrival()["approved_tip"], json!(f.tip));

    // The fold waits for the busy parent, which finishes new work. While
    // the helper's update waits, its agent finishes one more revision.
    std::fs::write(f.auth.workspace.join("auth.txt"), "auth\n").unwrap();
    f.w.home
        .jj(&f.auth.workspace, &["commit", "-m", "Add auth", "auth.txt"]);
    f.w.kk(&["ls"]).expect_ok();
    f.w.home.finish(&f.helper, "more.txt", "More work");
    f.w.kk(&["sync", "helper"]).expect_ok();
    let moved = f.w.home.commit(&f.helper.workspace, "@-");

    // The owner approved only the first revision, so the new work waits
    // for a new approval.
    f.w.kk(&["status", "helper"]).expect_ok();
    let arrival = f.arrival();
    assert_eq!(arrival["tip"], json!(moved));
    assert_eq!(arrival["approved_tip"], Value::Null);
    assert_eq!(arrival["state"], "waiting_approval");
    assert_eq!(f.row("helper")["lifecycle"], "proposed");
    drop(agent);
}

#[test]
fn a_fold_waits_for_the_parents_safe_moment_and_keeps_its_unfinished_bytes() {
    let f = family("");
    let agent = f.w.home.live_agent(&f.auth, "claude-code");
    f.w.home
        .agent_hook(&agent, "UserPromptSubmit", json!({"prompt": "go"}))
        .expect_ok();
    // The owner folds the helper while the parent's agent works.
    let run = f.w.kk(&["close", "helper", "--fold", "--json"]);
    run.expect_ok();
    assert_eq!(run.json()["lifecycle"], "proposed");
    assert_eq!(f.arrival()["state"], "ready");
    assert_eq!(f.row("auth")["tip_commit"], Value::Null);

    // At the turn's end, the hook folds it.
    // At the first `Stop`, kiki asks the agent to finish `wip.txt`, so the
    // turn goes on. At the next, the turn ends.
    for again in [false, true] {
        f.w.home
            .agent_hook(
                &agent,
                "Stop",
                json!({
                    "stop_hook_active": again,
                    "last_assistant_message": "done",
                    "background_tasks": [],
                }),
            )
            .expect_ok();
    }
    assert_eq!(f.arrival()["state"], "arrived");
    assert_eq!(f.row("auth")["tip_commit"], json!(f.tip));
    assert_eq!(f.auth_below_at(), f.tip);
    assert_eq!(read(&f.auth.workspace.join("wip.txt")), "half done\n");
    // The hook leaves the cleanup to a command or the watcher.
    assert_eq!(f.row("helper")["lifecycle"], "arrived");
    f.w.kk(&["close", "helper"]).expect_ok();
    f.assert_folded();
    drop(agent);
}

#[test]
fn two_helpers_fold_one_at_a_time_and_the_second_is_updated_first() {
    let f = family("");
    let second =
        f.w.home
            .add_child(&f.w.repo, &f.w.repo_id, "second", &f.auth, &f.trunk);
    f.w.home.write_db(|tx| {
        tx.execute(
            "UPDATE threads SET created_by = ?1 WHERE thread_id = ?2",
            [&f.auth.id, &second.id],
        )
        .unwrap();
    });
    let other = f.w.home.finish(&second, "second.txt", "Add the second");
    f.as_auth(&["close", "helper"]).expect_ok();
    assert_eq!(f.row("auth")["tip_commit"], json!(f.tip));

    // The second sits on the old tip, so it is updated before it folds.
    let run = f.as_auth(&["close", "second", "--json"]);
    run.expect_ok();
    assert_eq!(run.json()["how"], "folded", "{}", run.stdout);
    let tip = f.row("auth")["tip_commit"].as_str().unwrap().to_string();
    assert_ne!(tip, other);
    let parents = f.w.home.jj(
        &f.w.repo,
        &[
            "log",
            "--no-graph",
            "-r",
            &format!("{tip}-"),
            "-T",
            "commit_id",
        ],
    );
    assert_eq!(parents.trim(), f.tip);
    assert_eq!(
        read(&f.auth.workspace.join("second.txt")),
        "Add the second\n"
    );
    assert_eq!(
        read(&f.auth.workspace.join("helper.txt")),
        "Add the helper\n"
    );
    // Each fold had its own operation, one after the other.
    let folds =
        f.w.home
            .rows("SELECT state FROM operations WHERE kind = 'arrive'");
    assert_eq!(folds.len(), 2);
}

#[test]
fn a_helper_proposed_into_a_thread_that_closes_is_active_again_with_the_reason() {
    let f = family("[arrive.parent]\napproval = \"human\"\n");
    f.as_auth(&["close", "helper"]).expect_ok();
    // The owner closes `auth` first, keeping its unfinished work. It has
    // nothing finished, so `helper` already sits on its base.
    f.w.kk(&["close", "auth", "--unfinished"]).expect_ok();
    assert_eq!(f.row("auth")["lifecycle"], "closed");
    f.w.kk(&["ls"]).expect_ok();
    assert_eq!(f.row("helper")["lifecycle"], "active");
    let arrival = f.arrival();
    assert_eq!(arrival["state"], "returned");
    assert!(
        arrival["reason"]
            .as_str()
            .unwrap()
            .contains("auth is closed"),
        "{arrival}"
    );
    assert_eq!(f.notes(&f.helper, "returned").len(), 1);
}

/// The row "`docs` is `proposed` into `tests`; `tests` folds": here the
/// helper's own helper `docs` waits for approval to fold into `helper`,
/// and `helper` folds into `auth` first. `docs` has nothing left to fold
/// into, so it is `active` again with the reason.
#[test]
fn a_helper_proposed_into_a_thread_that_folds_is_active_again_with_the_reason() {
    let f = family("[arrive.parent]\napproval = \"human\"\n");
    let docs =
        f.w.home
            .add_child(&f.w.repo, &f.w.repo_id, "docs", &f.helper, &f.tip);
    f.w.home.write_db(|tx| {
        tx.execute(
            "UPDATE threads SET created_by = ?1 WHERE thread_id = ?2",
            [&f.helper.id, &docs.id],
        )
        .unwrap();
    });
    f.w.home.finish(&docs, "docs.txt", "Add the docs");
    f.w.home
        .kk_env(
            &f.helper.workspace,
            &["close", "docs"],
            &[("KIKI_THREAD", &f.helper.id)],
        )
        .expect_ok();
    assert_eq!(f.row("docs")["lifecycle"], "proposed");

    f.as_auth(&["close", "helper"]).expect_ok();
    f.w.kk(&["approve", "helper"]).expect_ok();
    assert_eq!(f.row("helper")["arrived_how"], "folded");

    f.w.kk(&["ls"]).expect_ok();
    assert_eq!(f.row("docs")["lifecycle"], "active");
    let arrival = &f.w.home.rows(&format!(
        "SELECT * FROM arrivals WHERE thread_id = '{}'",
        docs.id
    ))[0];
    assert_eq!(arrival["state"], "returned");
    let reason = arrival["reason"].as_str().unwrap();
    assert!(reason.contains("helper is"), "{reason}");
    assert_eq!(f.notes(&docs, "returned").len(), 1);
}

#[test]
fn a_behind_helper_is_updated_first_and_a_conflict_stops_the_close() {
    let f = family("");
    // The parent finishes a change to the same file the helper changed.
    std::fs::write(f.auth.workspace.join("helper.txt"), "from auth\n").unwrap();
    f.w.home.jj(
        &f.auth.workspace,
        &["commit", "-m", "Change the helper file", "helper.txt"],
    );
    f.w.kk(&["ls"]).expect_ok();
    let run = f.as_auth(&["close", "helper", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "conflicted");
    assert_eq!(f.row("helper")["lifecycle"], "active");
    assert!(f.w.home.rows("SELECT * FROM arrivals").is_empty());
}

#[test]
fn trunk_gates_keep_a_root_thread_proposed_until_they_pass_then_keep_it() {
    let w = world();
    w.home
        .write_config("[update]\nquiet_period = \"0s\"\n[arrive.trunk]\nchecks = [\"true\"]\n");
    let login = w.home.add_thread(&w.repo, &w.repo_id, "login");
    w.home.add_bookmark(&w.repo, &login);
    let tip = w.home.finish(&login, "login.txt", "Add a login page");

    let mut terminal = w.home.kk_at_terminal(&w.repo, &["close", "login"]);
    let screen = terminal.wait_for("Close it?");
    assert!(screen.contains("  check   true"), "{screen}");
    terminal.type_line("y");
    let run = terminal.finish();
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(run.stdout.contains("proposed"), "{}", run.stdout);
    assert_eq!(w.thread("login")["lifecycle"], "proposed");

    wait_for("the gates to pass", SOON, || {
        w.kk(&["close", "login"]).expect_ok();
        (w.thread("login")["lifecycle"] == "closed").then_some(())
    });
    assert!(w.commit_exists(&tip));
    assert!(
        w.bookmarks().contains(&format!("login {tip}")),
        "{}",
        w.bookmarks()
    );
    let arrival = &w.home.rows("SELECT * FROM arrivals")[0];
    assert_eq!(arrival["state"], "returned");
    assert_eq!(arrival["reason"], "kept");
}

#[test]
fn a_pr_approval_does_nothing_while_pull_requests_are_off() {
    let w = world();
    w.home
        .write_config("[update]\nquiet_period = \"0s\"\n[arrive.trunk]\napproval = \"pr\"\n");
    let login = w.home.add_thread(&w.repo, &w.repo_id, "login");
    w.home.add_bookmark(&w.repo, &login);
    let tip = w.home.finish(&login, "login.txt", "Add a login page");

    let mut terminal = w.home.kk_at_terminal(&w.repo, &["close", "login"]);
    terminal.wait_for("Close it?");
    terminal.type_line("y");
    let run = terminal.finish();
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(w.thread("login")["lifecycle"], "closed");
    assert!(w.bookmarks().contains(&format!("login {tip}")));
    assert!(w.home.gh_calls().is_empty());
}

#[test]
fn with_children_closes_the_deepest_first_after_asking() {
    let w = world();
    let trunk = w.home.commit(&w.repo, "main");
    let tests = w.home.add_thread(&w.repo, &w.repo_id, "tests");
    let docs = w
        .home
        .add_child(&w.repo, &w.repo_id, "docs", &tests, &trunk);
    let agent = w.home.live_agent(&docs, "claude-code");

    let run = w.kk(&["close", "tests", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "child_running");
    assert!(
        run.json()["error"]["message"]
            .as_str()
            .unwrap()
            .contains("docs"),
        "{}",
        run.stdout
    );
    drop(agent);

    // No terminal: exit 3.
    w.kk(&["close", "tests", "--with-children"]).expect_code(3);
    let mut terminal = w
        .home
        .kk_at_terminal(&w.repo, &["close", "tests", "--with-children"]);
    let screen = terminal.wait_for("Close them all?");
    assert!(screen.contains("  close   docs"), "{screen}");
    terminal.type_line("y");
    let run = terminal.finish();
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let closed: Vec<String> = w
        .home
        .events_of("thread_closed")
        .iter()
        .map(|event| event["thread_id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(closed, [docs.id.clone(), tests.id.clone()]);
}

#[test]
fn a_fold_that_leaves_conflicts_wakes_an_idle_autonomous_parent() {
    let f = family("");
    // The parent's unfinished work writes the helper's file too.
    std::fs::write(f.auth.workspace.join("helper.txt"), "mine\n").unwrap();
    let _agent = f.w.home.live_agent(&f.auth, "claude-code");
    f.w.kk(&["close", "helper"]).expect_ok();
    assert_eq!(f.row("auth")["tip_commit"], json!(f.tip));

    let notes = f.notes(&f.auth, "conflict");
    assert_eq!(notes.len(), 1, "{notes:?}");
    let text = notes[0]["text"].as_str().unwrap();
    assert!(text.contains("has conflicts in: helper.txt"), "{text}");
    let wakes = f.w.home.rows(&format!(
        "SELECT * FROM wakes WHERE thread_id = '{}'",
        f.auth.id
    ));
    assert_eq!(wakes.len(), 1, "{wakes:?}");
    assert_eq!(json!(wakes[0]["wake_id"]), notes[0]["wake_id"]);
    let conflicted = f.w.home.events_of("conflicted");
    assert_eq!(conflicted.len(), 1);
    assert_eq!(conflicted[0]["level"], "loud");
}

#[test]
fn keeping_a_proposed_thread_is_refused_naming_cancel() {
    let f = family("[arrive.parent]\napproval = \"human\"\n");
    f.as_auth(&["close", "helper"]).expect_ok();
    let run = f.w.kk(&["close", "helper", "--keep", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "proposed");
    assert_eq!(
        run.json()["error"]["next"],
        json!(["kk close helper --cancel", "kk close helper --keep"])
    );
    assert_eq!(f.row("helper")["lifecycle"], "proposed");
}

#[test]
fn the_owners_approval_folds_only_once_the_parents_folder_is_quiet() {
    let f = family("");
    f.w.home
        .write_config("[update]\nquiet_period = \"30s\"\n[arrive.parent]\napproval = \"human\"\n");
    f.as_auth(&["close", "helper"]).expect_ok();
    // The owner may have just saved a file in the parent's folder, so the
    // fold waits for the quiet period, as the watcher's does.
    let run = f.w.kk(&["approve", "helper", "--json"]);
    run.expect_ok();
    assert_eq!(f.arrival()["state"], "ready");
    assert_eq!(f.row("auth")["tip_commit"], Value::Null);
    f.w.home.advance_clock(std::time::Duration::from_secs(30));
    f.w.kk(&["approve", "helper"]).expect_ok();
    f.assert_folded();
}

#[test]
fn unfinished_work_that_came_after_the_proposal_keeps_the_helper_open_after_the_fold() {
    let f = family("[arrive.parent]\napproval = \"human\"\n");
    f.as_auth(&["close", "helper"]).expect_ok();
    assert_eq!(f.arrival()["state"], "waiting_approval");
    // The helper's agent goes on working, and jj saves its new file.
    std::fs::write(f.helper.workspace.join("late.txt"), "late\n").unwrap();
    f.w.home.jj(&f.helper.workspace, &["status"]);
    f.w.kk(&["ls"]).expect_ok();

    f.w.kk(&["approve", "helper"]).expect_ok();
    // The approved tip folded. The work that came after it did not, so
    // the helper stays open with it, and nothing went to the trash.
    assert_eq!(f.row("auth")["tip_commit"], json!(f.tip));
    let helper = f.row("helper");
    assert_eq!(helper["lifecycle"], "active");
    assert_eq!(helper["arrived_how"], Value::Null);
    assert_eq!(read(&f.helper.workspace.join("late.txt")), "late\n");
    assert!(f.w.bookmarks().contains("helper "));
    let late = f.w.home.events_of("cleanup_late_edit");
    assert_eq!(late.len(), 1);
    assert_eq!(late[0]["level"], "loud");
    let notes = f.notes(&f.helper, "returned");
    assert_eq!(notes.len(), 1);
    assert!(
        notes[0]["text"].as_str().unwrap().contains("did not"),
        "{notes:?}"
    );
    assert!(
        f.w.home
            .rows("SELECT * FROM trash WHERE kind = 'workspace'")
            .is_empty()
    );
}

#[test]
fn a_fold_with_unfinished_kept_records_and_prints_the_kept_revisions() {
    let f = family("");
    std::fs::write(f.helper.workspace.join("scratch.txt"), "notes\n").unwrap();
    let run = f.as_auth(&["close", "helper", "--unfinished"]);
    run.expect_ok();
    assert!(
        run.stdout
            .contains("kept      1 unfinished revision(s) in jj"),
        "{}",
        run.stdout
    );
    f.assert_folded();
    let closed = f.w.home.events_of("thread_closed");
    assert_eq!(closed.len(), 1);
    let detail: Value = serde_json::from_str(closed[0]["detail"].as_str().unwrap()).unwrap();
    let kept = detail["unfinished"].as_array().unwrap();
    assert_eq!(kept.len(), 1, "{detail}");
    assert!(f.w.commit_exists(kept[0]["commit"].as_str().unwrap()));
}

#[test]
fn a_folded_helpers_cleanup_waits_until_its_agent_ends_its_turn() {
    let f = family("[arrive.parent]\napproval = \"human\"\n");
    let agent = f.w.home.live_agent(&f.helper, "claude-code");
    f.as_auth(&["close", "helper"]).expect_ok();
    // The owner types into the helper's terminal, and a turn starts.
    f.w.home
        .agent_hook(
            &agent,
            "UserPromptSubmit",
            json!({"prompt": "one more thing"}),
        )
        .expect_ok();

    // The fold goes ahead, but the cleanup would cut off the turn.
    f.w.kk(&["approve", "helper"]).expect_ok();
    assert_eq!(f.row("auth")["tip_commit"], json!(f.tip));
    assert_eq!(f.row("helper")["lifecycle"], "arrived");
    assert!(f.helper.workspace.exists());
    assert!(
        kiki::outside::fake::start_time_of(agent.pid()).is_some(),
        "the helper's harness was ended"
    );

    // Once the turn ends, the cleanup runs.
    f.w.home
        .agent_hook(
            &agent,
            "Stop",
            json!({
                "stop_hook_active": false,
                "last_assistant_message": "done",
                "background_tasks": [],
            }),
        )
        .expect_ok();
    // The stand-in harness ignores the polite request to end. Kiki waits
    // on its own clock, then ends it by force; the test moves that clock,
    // so the test takes no real time waiting.
    let close = f.w.home.spawn_kk(&f.w.repo, &["close", "helper"]);
    let until = f.w.home.waiting_until(close.id(), "end_wait");
    f.w.home.set_clock(until);
    close.finish().expect_ok();
    f.assert_folded();
}

// Crash tests: `kk close` is killed at each stop point of a fold. Then a
// plain `kk ls` finishes or undoes it, `kk close helper` ends the job,
// and a second `kk ls` changes nothing.

fn fold_crash(point: &str) {
    let f = family("");
    f.w.home.stop_at(point);
    let run = f.w.kk(&["close", "helper", "--fold"]);
    assert_eq!(run.signal, Some(libc::SIGKILL), "{point}: {run:?}");
    std::fs::remove_file(f.w.home.layout().stop_at()).ok();

    f.w.kk(&["ls"]).expect_ok();
    assert!(
        f.w.home
            .rows("SELECT 1 FROM operations WHERE state IN ('running','undoing','stuck')")
            .is_empty(),
        "{point}: an operation did not settle"
    );
    // Before files began to move, the fold was undone, and the helper
    // still waits to arrive. From then on, it went forward.
    let state = f.arrival()["state"].clone();
    let undone = matches!(point, "arrive.save:before" | "arrive.save:after");
    assert_eq!(state, if undone { "ready" } else { "arrived" }, "{point}");
    assert_eq!(
        read(&f.auth.workspace.join("wip.txt")),
        "half done\n",
        "{point}"
    );
    f.w.kk(&["close", "helper"]).expect_ok();
    f.assert_folded();
    assert_eq!(f.notes(&f.auth, "folded").len(), 1, "{point}");

    let before = crash_snapshot(&f);
    f.w.kk(&["ls"]).expect_ok();
    assert_eq!(
        crash_snapshot(&f),
        before,
        "{point}: a second catch-up changed something"
    );
}

fn crash_snapshot(f: &Family) -> Value {
    json!({
        "threads": f.w.home.rows(
            "SELECT thread_id, lifecycle, tip_commit, bookmark_commit FROM threads ORDER BY thread_id"
        ),
        "arrivals": f.w.home.rows("SELECT arrival_id, state FROM arrivals"),
        "operations": f.w.home.rows("SELECT operation_id, state FROM operations ORDER BY operation_id"),
        "events": f.w.home.events().iter().map(|event| event["kind"].clone()).collect::<Vec<_>>(),
        "workspaces": f.w.workspaces(),
        "bookmarks": f.w.bookmarks(),
    })
}

const FOLD_POINTS: &[&str] = &[
    "arrive.save:before",
    "arrive.save:after",
    "arrive.prepare:before",
    "arrive.prepare:after",
    "arrive.restore:before",
    "arrive.restore:after",
    "arrive.rebase:before",
    "arrive.rebase:after",
    "arrive.swap:before",
    "arrive.swap:after",
    "arrive.prove:before",
    "arrive.prove:after",
    "arrive.drop_copy:before",
    "arrive.drop_copy:after",
    "arrive.bookmark:before",
    "arrive.bookmark:after",
    "arrive.finish:before",
];

#[test]
fn the_crash_tests_name_every_stop_point_of_a_fold() {
    assert_eq!(forward_stop_points(&FOLD), FOLD_POINTS);
    // Only the save comes before the fold's point, so only it is ever
    // undone.
    let undone: Vec<String> = undo_stop_points(&FOLD)
        .into_iter()
        .filter(|point| point.starts_with("arrive.save.") || point.ends_with(".undone:before"))
        .collect();
    assert_eq!(undone, FOLD_UNDO_POINTS);
}

const FOLD_UNDO_POINTS: &[&str] = &[
    "arrive.save.undo:before",
    "arrive.save.undo:after",
    "arrive.undone:before",
];

/// A fold killed after its save is undone by the next catch-up. Here that
/// catch-up is killed too, at `point` of the undo. The parent then edits
/// its file, and a plain catch-up ends the undo. The fold that follows
/// proves its move against the newest save, so the edit is kept.
fn fold_undo_crash(point: &str) {
    let f = family("");
    f.w.home.stop_at("arrive.save:after");
    let run = f.w.kk(&["close", "helper", "--fold"]);
    assert_eq!(run.signal, Some(libc::SIGKILL), "{run:?}");
    f.w.home.stop_at(point);
    let run = f.w.kk(&["ls"]);
    assert_eq!(run.signal, Some(libc::SIGKILL), "{point}: {run:?}");
    std::fs::remove_file(f.w.home.layout().stop_at()).ok();

    std::fs::write(f.auth.workspace.join("wip.txt"), "edited after the crash\n").unwrap();
    f.w.kk(&["ls"]).expect_ok();
    assert!(
        f.w.home
            .rows("SELECT 1 FROM operations WHERE state IN ('running','undoing','stuck')")
            .is_empty(),
        "{point}: an operation did not settle"
    );
    assert_eq!(f.arrival()["state"], "ready", "{point}");
    f.w.kk(&["close", "helper"]).expect_ok();
    assert_eq!(f.row("auth")["tip_commit"], json!(f.tip), "{point}");
    assert_eq!(f.auth_below_at(), f.tip, "{point}");
    assert_eq!(
        read(&f.auth.workspace.join("wip.txt")),
        "edited after the crash\n",
        "{point}"
    );
    assert_eq!(f.row("helper")["lifecycle"], "closed", "{point}");
    assert_eq!(f.notes(&f.auth, "folded").len(), 1, "{point}");
    assert_eq!(f.w.home.events_of("folded").len(), 1, "{point}");
}

#[test]
fn a_fold_undo_killed_before_the_saves_undo() {
    fold_undo_crash("arrive.save.undo:before");
}

#[test]
fn a_fold_undo_killed_after_the_saves_undo() {
    fold_undo_crash("arrive.save.undo:after");
}

#[test]
fn a_fold_undo_killed_before_it_is_recorded() {
    fold_undo_crash("arrive.undone:before");
}

macro_rules! fold_crash_tests {
    ($($name:ident => $point:literal,)*) => {
        $(
            #[test]
            fn $name() {
                fold_crash($point);
            }
        )*
    };
}

fold_crash_tests! {
    a_fold_killed_before_save => "arrive.save:before",
    a_fold_killed_after_save => "arrive.save:after",
    a_fold_killed_before_prepare => "arrive.prepare:before",
    a_fold_killed_after_prepare => "arrive.prepare:after",
    a_fold_killed_before_restore => "arrive.restore:before",
    a_fold_killed_after_restore => "arrive.restore:after",
    a_fold_killed_before_rebase => "arrive.rebase:before",
    a_fold_killed_after_rebase => "arrive.rebase:after",
    a_fold_killed_before_swap => "arrive.swap:before",
    a_fold_killed_after_swap => "arrive.swap:after",
    a_fold_killed_before_prove => "arrive.prove:before",
    a_fold_killed_after_prove => "arrive.prove:after",
    a_fold_killed_before_drop_copy => "arrive.drop_copy:before",
    a_fold_killed_after_drop_copy => "arrive.drop_copy:after",
    a_fold_killed_before_bookmark => "arrive.bookmark:before",
    a_fold_killed_after_bookmark => "arrive.bookmark:after",
    a_fold_killed_before_finish => "arrive.finish:before",
}

/// The row "No network allowed: a full story, create, update, fold,
/// close". The fake `gh` fails every call as if offline. The story still
/// works, and kiki never runs `gh`, since nothing was pushed and pull
/// requests are off.
#[test]
fn a_full_story_works_with_no_network_and_never_runs_gh() {
    let w = world();
    w.home.write_config("[update]\nquiet_period = \"0s\"\n");
    let gh = w.home.layout().gh();
    std::fs::create_dir_all(&gh).unwrap();
    std::fs::write(gh.join("offline"), "").unwrap();

    // Create: the owner makes `auth`, and its agent makes `helper`.
    w.new_thread("auth");
    let auth = w.id("auth");
    let as_agent = |id: &str, slug: &str, args: &[&str]| {
        w.home.kk_env(&w.folder(slug), args, &[("KIKI_THREAD", id)])
    };
    as_agent(&auth, "auth", &["new", "helper"]).expect_ok();
    let helper = w.id("helper");
    w.write("helper", "helper.txt", "helper\n");
    as_agent(&helper, "helper", &["done", "-m", "Add the helper"]).expect_ok();

    // Update: `auth` finishes work, and `helper` moves onto it.
    w.write("auth", "auth.txt", "auth\n");
    as_agent(&auth, "auth", &["done", "-m", "Add auth"]).expect_ok();
    w.kk(&["sync", "helper"]).expect_ok();
    let updates = w.home.base_updates(&helper);
    assert_eq!(updates.last().unwrap()["state"], "done", "{updates:#?}");
    assert!(w.folder("helper").join("auth.txt").is_file());

    // Fold: `auth`'s agent folds its helper.
    as_agent(&auth, "auth", &["close", "helper"]).expect_ok();
    assert_eq!(w.thread("helper")["arrived_how"], "folded");
    assert!(w.folder("auth").join("helper.txt").is_file());

    // Close: the owner keeps `auth`.
    w.kk(&["close", "auth", "--keep"]).expect_ok();
    assert_eq!(w.thread("auth")["lifecycle"], "closed");

    assert!(w.home.gh_calls().is_empty(), "{:#?}", w.home.gh_calls());
}

/// `in_place = true`: the check runs in the helper's own folder while it
/// is idle, and that folder is never put in the trash.
#[test]
fn an_in_place_check_runs_in_the_threads_own_folder_and_leaves_it_there() {
    let f = family(
        "[arrive.parent]\nin_place = true\nchecks = [\"mkdir -p target && pwd > target/where && test -f helper.txt\"]\n",
    );
    f.as_auth(&["close", "helper"]).expect_ok();
    f.until_arrival("ready");
    let checks = f.w.home.rows("SELECT * FROM arrival_checks");
    assert_eq!(checks.len(), 1, "{checks:#?}");
    assert_eq!(checks[0]["state"], "passed");
    assert_eq!(
        checks[0]["workspace"],
        json!(f.helper.workspace.to_str().unwrap())
    );
    assert_eq!(
        read(&f.helper.workspace.join("target/where")).trim(),
        f.helper.workspace.to_str().unwrap()
    );
    assert!(f.w.home.rows("SELECT * FROM trash").is_empty());
    assert!(
        !f.w.workspaces()
            .iter()
            .any(|name| name.starts_with("kiki-check-"))
    );
    f.as_auth(&["sync"]).expect_ok();
    f.assert_folded();
}

/// The rows "An in-place check, and files keep changing: 3 tries, one
/// failed attempt" and "`proposed`, then its base moves: updated, unless
/// an in-place check runs". The check waits for the file `go` beside the
/// folder, so the test can act while it runs. Each time, the test changes
/// a tracked file meanwhile, so the result does not count; then it puts
/// the file back, as an editor might, so the next try may start.
#[test]
fn an_in_place_check_whose_files_keep_changing_fails_once_after_3_tries() {
    let f = family(
        "[arrive.parent]\nin_place = true\nchecks = [\"while [ ! -f ../go ]; do sleep 0.02; done; rm ../go\"]\n",
    );
    f.as_auth(&["close", "helper"]).expect_ok();
    let file = f.helper.workspace.join("helper.txt");
    let original = read(&file);
    let go = f.helper.workspace.parent().unwrap().join("go");
    for attempt in 1..=3 {
        wait_for(&format!("try {attempt} to run"), SOON, || {
            f.w.kk(&["status", "helper"]).expect_ok();
            let rows = f.w.home.rows(&format!(
                "SELECT state FROM arrival_checks WHERE try = {attempt}"
            ));
            (rows.first().is_some_and(|row| row["state"] == "running")).then_some(())
        });
        if attempt == 3 {
            // The parent finishes more while the last try runs: the
            // helper's update waits for the check.
            f.w.home.finish(&f.auth, "more.txt", "More for auth");
            f.w.kk(&["ls"]).expect_ok();
            let due = f.w.home.drive(&["due", "helper"]);
            due.expect_ok();
            assert_eq!(due.json()["state"], "waits", "{}", due.stdout);
            assert!(
                due.json()["why"]
                    .as_str()
                    .unwrap()
                    .contains("runs in its folder"),
                "{}",
                due.stdout
            );
            assert!(!f.helper.workspace.join("more.txt").exists());
        }
        std::fs::write(&file, format!("{original}changed by try {attempt}\n")).unwrap();
        std::fs::write(&go, "").unwrap();
        wait_for(&format!("try {attempt} not to count"), SOON, || {
            f.w.kk(&["status", "helper"]).expect_ok();
            let rows = f.w.home.rows(&format!(
                "SELECT state FROM arrival_checks WHERE try = {attempt}"
            ));
            (rows.first().is_some_and(|row| row["state"] == "failed")).then_some(())
        });
        std::fs::write(&file, &original).unwrap();
        f.w.home.jj(&f.helper.workspace, &["status"]);
    }
    let arrival = f.until_arrival("wanted");
    assert_eq!(arrival["check_tries"], 1);
    assert_eq!(f.w.home.events_of("check_discarded").len(), 3);
    let text = f.notes(&f.helper, "check_failed")[0]["text"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(text.contains("ran 3 times in place"), "{text}");
    // The folder was never put away.
    assert!(f.helper.workspace.join("helper.txt").is_file());
    assert!(f.w.home.rows("SELECT * FROM trash").is_empty());
    // With no check running, the waiting update goes on.
    let due = f.w.home.drive(&["due", "helper"]);
    due.expect_ok();
    assert_eq!(due.json()["state"], "done", "{}", due.stdout);
    assert!(f.helper.workspace.join("more.txt").is_file());
}
