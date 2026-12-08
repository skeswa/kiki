//! The finished tip, the owned chain, `diverged`, and the bookmark rules.
//! See `docs/reference/book/03-threads.md#revisions` and the "Finishing and
//! bases" table in `docs/reference/book/14-testing.md`.
//!
//! Each test edits a thread's workspace with real jj, as an agent or the
//! owner would, and then runs any `kk` command, whose catch-up notices.
//! Threads come from [`Home::add_thread`], which starts no agent.

use crate::support;

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use support::{Home, Thread};

/// A registered repo `app` in a fresh home.
fn setup() -> (Home, PathBuf, String) {
    let home = Home::new();
    let repo = home.repo("app");
    let repo_id = home.register(&repo);
    (home, std::fs::canonicalize(repo).unwrap(), repo_id)
}

/// Where the bookmark `name` points, or `None` if it does not exist.
fn bookmark(home: &Home, repo: &Path, name: &str) -> Option<String> {
    let out = home.jj(
        repo,
        &[
            "bookmark",
            "list",
            &format!("exact:{name}"),
            "-T",
            r#"if(normal_target, normal_target.commit_id(), "") ++ "\n""#,
        ],
    );
    out.lines()
        .next()
        .filter(|line| !line.is_empty())
        .map(str::to_string)
}

fn status(home: &Home, repo: &Path, name: &str) -> Value {
    let run = home.kk_in(repo, &["status", name, "--json"]);
    run.expect_ok();
    run.json()
}

fn status_text(home: &Home, repo: &Path, name: &str) -> String {
    let run = home.kk_in(repo, &["status", name]);
    run.expect_ok();
    run.stdout
}

fn row(home: &Home, thread: &Thread) -> Value {
    home.rows(&format!(
        "SELECT * FROM threads WHERE thread_id = '{}'",
        thread.id
    ))
    .remove(0)
}

fn conditions(json: &Value) -> Vec<String> {
    json["conditions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|word| word.as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_commit_by_hand_finishes_a_revision_and_kiki_moves_its_bookmark_once() {
    let (home, repo, repo_id) = setup();
    let auth = home.add_thread(&repo, &repo_id, "auth");
    home.add_bookmark(&repo, &auth);
    let login = home.finish(&auth, "login.txt", "Add login");

    // Any command catches up: the revision is the finished tip, and kiki
    // moves its own bookmark onto it.
    let json = status(&home, &repo, "auth");
    assert_eq!(json["finished_tip"], json!(login));
    assert_eq!(json["finished_revisions"], 1);
    assert_eq!(json["unfinished_files"], 0);
    assert_eq!(json["bookmark_state"]["state"], "kiki");
    assert_eq!(bookmark(&home, &repo, "auth"), Some(login.clone()));
    let saved = row(&home, &auth);
    assert_eq!(saved["tip_commit"], json!(login));
    assert_eq!(saved["bookmark_commit"], json!(login));

    // Catching up again changes nothing and repeats no event.
    home.kk_in(&repo, &["ls"]).expect_ok();
    home.kk_in(&repo, &["ls"]).expect_ok();
    let finished = home.events_of("revision_finished");
    assert_eq!(finished.len(), 1);
    let detail: Value = serde_json::from_str(finished[0]["detail"].as_str().unwrap()).unwrap();
    assert_eq!(detail["tip"], json!(login));
    assert_eq!(detail["title"], "Add login");
    assert_eq!(home.events_of("bookmark_moved").len(), 1);

    let text = status_text(&home, &repo, "auth");
    assert!(
        text.contains(&format!(
            "  work      1 finished revision, tip {}, bookmark auth\n",
            &login[..8]
        )),
        "{text}"
    );
}

#[test]
fn an_undescribed_revision_keeps_the_finished_tip_below_a_described_one() {
    let (home, repo, repo_id) = setup();
    let auth = home.add_thread(&repo, &repo_id, "auth");
    let base = row(&home, &auth)["synced_base"].clone();
    // r1 has content but no description; r2 above it is described.
    std::fs::write(auth.workspace.join("limits.txt"), "limits\n").unwrap();
    home.jj(&auth.workspace, &["new"]);
    home.finish(&auth, "retry.txt", "Add retries");

    let json = status(&home, &repo, "auth");
    assert_eq!(json["finished_tip"], base);
    assert_eq!(json["finished_revisions"], 0);
    assert_eq!(json["unfinished_files"], 2);
    assert_eq!(conditions(&json), ["unfinished"]);
    assert!(home.events_of("revision_finished").is_empty());

    // Describing r1 finishes both at once.
    home.jj(&auth.workspace, &["describe", "@--", "-m", "Add limits"]);
    let json = status(&home, &repo, "auth");
    assert_eq!(
        json["finished_tip"],
        json!(home.commit(&auth.workspace, "@-"))
    );
    assert_eq!(json["finished_revisions"], 2);
    assert_eq!(json["unfinished_files"], 0);
}

#[test]
fn an_empty_described_revision_is_not_finished_and_blocks_nothing() {
    let (home, repo, repo_id) = setup();
    let auth = home.add_thread(&repo, &repo_id, "auth");
    let base = row(&home, &auth)["synced_base"].clone();
    home.jj(&auth.workspace, &["commit", "-m", "Nothing yet"]);

    let json = status(&home, &repo, "auth");
    assert_eq!(json["finished_tip"], base);
    assert_eq!(json["finished_revisions"], 0);

    // A finished revision above it is the tip; the empty one is skipped.
    let real = home.finish(&auth, "real.txt", "Real work");
    let json = status(&home, &repo, "auth");
    assert_eq!(json["finished_tip"], json!(real));
    assert_eq!(json["finished_revisions"], 1);
}

#[test]
fn a_revision_with_a_conflict_is_not_finished() {
    let (home, repo, repo_id) = setup();
    let auth = home.add_thread(&repo, &repo_id, "auth");
    let base = row(&home, &auth)["synced_base"].clone();
    std::fs::write(auth.workspace.join("src/app.txt"), "one\n").unwrap();
    home.jj(&auth.workspace, &["commit", "-m", "Say one"]);
    std::fs::write(auth.workspace.join("src/app.txt"), "two\n").unwrap();
    home.jj(&auth.workspace, &["commit", "-m", "Say two"]);
    // Moving "Say two", and `@` above it, onto trunk leaves it with a
    // conflict.
    home.jj(&auth.workspace, &["rebase", "-s", "@-", "-d", "main"]);

    let json = status(&home, &repo, "auth");
    assert_eq!(json["finished_tip"], base);
    assert_eq!(json["finished_revisions"], 0);
    assert!(
        conditions(&json).contains(&"conflicted".to_string()),
        "{json}"
    );
    assert_eq!(row(&home, &auth)["conflicted"], 1);
}

#[test]
fn a_merge_makes_the_thread_diverged_until_the_chain_is_straight_again() {
    let (home, repo, repo_id) = setup();
    let auth = home.add_thread(&repo, &repo_id, "auth");
    home.add_bookmark(&repo, &auth);
    let base = row(&home, &auth)["synced_base"].clone();
    // A revision off trunk, made in the main folder.
    home.jj(&repo, &["new", "main", "-m", "Side work"]);
    std::fs::write(repo.join("side.txt"), "side\n").unwrap();
    home.jj(&repo, &["new"]);
    let side = home.commit(&repo, "@-");
    // The thread finishes work on a merge of its base and that revision.
    let r1 = home.finish(&auth, "a.txt", "Add a");
    home.jj(&auth.workspace, &["new", &r1, &side, "-m", "Merge side"]);
    std::fs::write(auth.workspace.join("m.txt"), "m\n").unwrap();
    home.jj(&auth.workspace, &["new"]);
    let merge = home.commit(&auth.workspace, "@-");

    let json = status(&home, &repo, "auth");
    assert!(
        conditions(&json).contains(&"diverged".to_string()),
        "{json}"
    );
    let reason = format!("merge revision {}", &merge[..8]);
    assert_eq!(row(&home, &auth)["diverged"], json!(reason));
    let problem = &json["problems"][0];
    assert_eq!(problem["kind"], "diverged");
    assert!(problem["what"].as_str().unwrap().contains(&reason));
    assert!(status_text(&home, &repo, "auth").contains(&format!("  diverged  {reason}")));
    // Kiki stops: it does not save a tip or move the bookmark, and shows
    // the last tip it could read.
    assert_eq!(json["finished_tip"], base);
    assert_eq!(row(&home, &auth)["tip_commit"], Value::Null);
    assert_eq!(
        bookmark(&home, &repo, "auth"),
        base.as_str().map(str::to_string)
    );
    // One loud event, however often it is seen.
    home.kk_in(&repo, &["ls"]).expect_ok();
    let diverged = home.events_of("diverged");
    assert_eq!(diverged.len(), 1);
    assert_eq!(diverged[0]["level"], "loud");

    // Straighten it in jj; the next catch-up clears the condition.
    home.jj(&auth.workspace, &["rebase", "-s", &merge, "-d", &r1]);
    let json = status(&home, &repo, "auth");
    assert!(
        !conditions(&json).contains(&"diverged".to_string()),
        "{json}"
    );
    assert_eq!(row(&home, &auth)["diverged"], Value::Null);
    assert_eq!(home.events_of("diverged_cleared").len(), 1);
    let tip = home.commit(&auth.workspace, "@-");
    assert_eq!(json["finished_tip"], json!(tip));
    assert_eq!(bookmark(&home, &repo, "auth"), Some(tip));
}

#[test]
fn a_second_root_makes_the_thread_diverged() {
    let (home, repo, repo_id) = setup();
    let auth = home.add_thread(&repo, &repo_id, "auth");
    home.jj(&auth.workspace, &["new", "root()"]);

    let json = status(&home, &repo, "auth");
    assert!(
        conditions(&json).contains(&"diverged".to_string()),
        "{json}"
    );
    let reason = row(&home, &auth)["diverged"].as_str().unwrap().to_string();
    assert!(reason.starts_with("second root"), "{reason}");
}

#[test]
fn another_threads_revision_diverges_only_the_thread_that_took_it() {
    let (home, repo, repo_id) = setup();
    let auth = home.add_thread(&repo, &repo_id, "auth");
    let docs = home.add_thread(&repo, &repo_id, "docs");
    let a1 = home.finish(&auth, "a.txt", "Add a");
    let d1 = home.finish(&docs, "d.txt", "Add d");
    home.kk_in(&repo, &["ls"]).expect_ok();
    // Someone moves docs' work onto auth's revision by hand.
    home.jj(&docs.workspace, &["rebase", "-s", &d1, "-d", &a1]);

    let listed = home.kk_in(&repo, &["ls", "--json"]);
    listed.expect_ok();
    let threads = listed.json()["repos"][0]["threads"].clone();
    let of = |name: &str| {
        threads
            .as_array()
            .unwrap()
            .iter()
            .find(|thread| thread["name"] == name)
            .unwrap()
            .clone()
    };
    assert!(!conditions(&of("auth")).contains(&"diverged".to_string()));
    assert!(conditions(&of("docs")).contains(&"diverged".to_string()));
    assert_eq!(
        row(&home, &docs)["diverged"],
        json!(format!("revision {} belongs to thread auth", &a1[..8]))
    );
    assert_eq!(row(&home, &auth)["diverged"], Value::Null);
}

#[test]
fn a_change_with_two_visible_copies_is_diverged() {
    let (home, repo, repo_id) = setup();
    let auth = home.add_thread(&repo, &repo_id, "auth");
    let a1 = home.finish(&auth, "a.txt", "Add a");
    let op = home
        .jj(&repo, &["op", "log", "--no-graph", "-n1", "-T", "id"])
        .trim()
        .to_string();
    home.jj(
        &auth.workspace,
        &["describe", "@-", "-m", "Add a, version one"],
    );
    // The same revision rewritten again from the older operation: jj now
    // has two visible copies of one change.
    home.jj(
        &repo,
        &[
            "--at-op",
            &op,
            "--ignore-working-copy",
            "describe",
            &a1,
            "-m",
            "Add a, version two",
        ],
    );

    let json = status(&home, &repo, "auth");
    assert!(
        conditions(&json).contains(&"diverged".to_string()),
        "{json}"
    );
    let reason = row(&home, &auth)["diverged"].as_str().unwrap().to_string();
    assert!(reason.contains("two visible copies"), "{reason}");
}

#[test]
fn kiki_leaves_a_bookmark_that_someone_else_moved_and_says_so() {
    let (home, repo, repo_id) = setup();
    let auth = home.add_thread(&repo, &repo_id, "auth");
    home.add_bookmark(&repo, &auth);
    let base = row(&home, &auth)["synced_base"]
        .as_str()
        .unwrap()
        .to_string();
    home.finish(&auth, "a.txt", "Add a");
    home.kk_in(&repo, &["ls"]).expect_ok();
    // The owner moves the bookmark back to trunk.
    home.jj(
        &repo,
        &["bookmark", "set", "auth", "-r", "main", "--allow-backwards"],
    );
    let a2 = home.finish(&auth, "b.txt", "Add b");

    // Kiki leaves it there and says so. The thread still works.
    let json = status(&home, &repo, "auth");
    assert_eq!(json["finished_tip"], json!(a2));
    assert_eq!(json["bookmark"], "auth");
    assert_eq!(
        json["bookmark_state"],
        json!({ "state": "moved", "at": [base] })
    );
    assert_eq!(bookmark(&home, &repo, "auth"), Some(base.clone()));
    let problem = &json["problems"][0];
    assert_eq!(problem["kind"], "bookmark_moved");
    let names: Vec<&str> = problem["choices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|choice| choice["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["put-back", "leave"]);
    let text = status_text(&home, &repo, "auth");
    assert!(
        text.contains("bookmark auth (moved by someone else"),
        "{text}"
    );
    let listed = home.kk_in(&repo, &["ls"]);
    assert!(
        listed.stdout.contains("bookmark moved"),
        "{}",
        listed.stdout
    );

    // Put it back: it goes to the finished tip, and kiki follows it again.
    home.kk_in(&repo, &["inbox", "auth", "--choose", "put-back"])
        .expect_ok();
    assert_eq!(bookmark(&home, &repo, "auth"), Some(a2.clone()));
    let a3 = home.finish(&auth, "c.txt", "Add c");
    home.kk_in(&repo, &["ls"]).expect_ok();
    assert_eq!(bookmark(&home, &repo, "auth"), Some(a3));
}

#[test]
fn kiki_leaves_a_deleted_or_renamed_bookmark_and_the_thread_keeps_its_name() {
    let (home, repo, repo_id) = setup();
    let auth = home.add_thread(&repo, &repo_id, "auth");
    home.add_bookmark(&repo, &auth);
    home.jj(&repo, &["bookmark", "rename", "auth", "auth-v2"]);
    let a1 = home.finish(&auth, "a.txt", "Add a");

    let json = status(&home, &repo, "auth");
    assert_eq!(json["name"], "auth");
    assert_eq!(json["finished_tip"], json!(a1));
    assert_eq!(json["bookmark_state"]["state"], "gone");
    assert!(
        status_text(&home, &repo, "auth").contains("deleted or renamed by someone else"),
        "the status says what happened"
    );
    // Kiki made no bookmark of its own, and left the renamed one alone.
    assert_eq!(bookmark(&home, &repo, "auth"), None);
    assert_ne!(bookmark(&home, &repo, "auth-v2"), Some(a1));

    // Leaving it stops the problem from being listed.
    home.kk_in(&repo, &["inbox", "auth", "--choose", "leave"])
        .expect_ok();
    assert_eq!(status(&home, &repo, "auth")["problems"], json!([]));
}

#[test]
fn a_bookmark_that_jj_carries_through_a_rewrite_stays_kikis() {
    let (home, repo, repo_id) = setup();
    let auth = home.add_thread(&repo, &repo_id, "auth");
    home.add_bookmark(&repo, &auth);
    home.finish(&auth, "a.txt", "Add a");
    home.kk_in(&repo, &["ls"]).expect_ok();
    // A new description rewrites the revision; jj carries the bookmark.
    home.jj(
        &auth.workspace,
        &["describe", "@-", "-m", "Add a, in better words"],
    );
    let rewritten = home.commit(&auth.workspace, "@-");

    let json = status(&home, &repo, "auth");
    assert_eq!(json["bookmark_state"]["state"], "kiki");
    assert_eq!(json["problems"], json!([]));
    assert_eq!(row(&home, &auth)["bookmark_commit"], json!(rewritten));
    assert_eq!(home.events_of("revision_finished").len(), 1);

    // And kiki still moves it forward.
    let a2 = home.finish(&auth, "b.txt", "Add b");
    home.kk_in(&repo, &["ls"]).expect_ok();
    assert_eq!(bookmark(&home, &repo, "auth"), Some(a2));
}

#[test]
fn a_tip_above_the_working_revision_stays_until_it_is_abandoned() {
    let (home, repo, repo_id) = setup();
    let auth = home.add_thread(&repo, &repo_id, "auth");
    let base = row(&home, &auth)["synced_base"].clone();
    let r1 = home.finish(&auth, "a.txt", "Add a");
    let r2 = home.finish(&auth, "b.txt", "Add b");
    home.kk_in(&repo, &["ls"]).expect_ok();
    // The agent goes back to fix r1.
    home.jj(&auth.workspace, &["edit", &r1]);

    let json = status(&home, &repo, "auth");
    assert_eq!(json["finished_tip"], json!(r2));
    assert_eq!(json["tip_above"], true);
    assert!(
        status_text(&home, &repo, "auth")
            .contains(&format!("the finished tip {} is above @", &r2[..8]))
    );
    // Closing would leave r2 out, so it is refused.
    home.kk_in(&repo, &["close", "auth", "--keep", "--json"])
        .expect_code(4);

    // Only when r2 is really abandoned does the tip go lower.
    home.jj(&auth.workspace, &["abandon", &r2]);
    let json = status(&home, &repo, "auth");
    assert_eq!(json["finished_tip"], base);
    assert_eq!(json["tip_above"], false);
    assert_eq!(home.events_of("finished_tip_moved").len(), 1);
}

/// Kills `kk` at each point of the bookmark move, then checks that the
/// next catch-up finishes it, once.
fn crash_while_moving_the_bookmark(point: &str) {
    let (home, repo, repo_id) = setup();
    let auth = home.add_thread(&repo, &repo_id, "auth");
    home.add_bookmark(&repo, &auth);
    let a1 = home.finish(&auth, "a.txt", "Add a");

    home.stop_at(point);
    let killed = home.kk_in(&repo, &["ls"]);
    assert_ne!(killed.code, Some(0), "kk should have died at {point}");

    home.kk_in(&repo, &["ls"]).expect_ok();
    assert_eq!(bookmark(&home, &repo, "auth"), Some(a1.clone()));
    assert_eq!(row(&home, &auth)["bookmark_commit"], json!(a1));
    assert_eq!(home.events_of("revision_finished").len(), 1);
    home.kk_in(&repo, &["ls"]).expect_ok();
    assert!(home.events_of("bookmark_moved").len() <= 1);
}

#[test]
fn a_crash_before_moving_the_bookmark_is_finished_by_the_next_catch_up() {
    crash_while_moving_the_bookmark("chain.move_bookmark:before");
}

#[test]
fn a_crash_after_moving_the_bookmark_is_finished_by_the_next_catch_up() {
    crash_while_moving_the_bookmark("chain.move_bookmark:after");
}

#[test]
fn a_diverged_child_gets_no_update_until_its_chain_is_straight_again() {
    let (home, repo, repo_id) = setup();
    home.write_config("[update]\nquiet_period = \"0s\"\n");
    let auth = home.add_thread(&repo, &repo_id, "auth");
    let a1 = home.finish(&auth, "a1.txt", "A1");
    let tests = home.add_child(&repo, &repo_id, "tests", &auth, &a1);
    let b1 = home.finish(&tests, "b1.txt", "B1");
    let a2 = home.finish(&auth, "a2.txt", "A2");
    home.kk_in(&repo, &["ls"]).expect_ok();
    assert_eq!(home.base_updates(&tests.id)[0]["to_commit"], json!(a2));

    // `tests` makes a merge with a revision off trunk: it is diverged.
    home.jj(&repo, &["new", "main", "-m", "Side work"]);
    std::fs::write(repo.join("side.txt"), "side\n").unwrap();
    home.jj(&repo, &["new"]);
    let side = home.commit(&repo, "@-");
    home.jj(&tests.workspace, &["new", &b1, &side, "-m", "Merge side"]);
    std::fs::write(tests.workspace.join("m.txt"), "m\n").unwrap();
    home.jj(&tests.workspace, &["new"]);
    let merge = home.commit(&tests.workspace, "@-");
    assert!(conditions(&status(&home, &repo, "tests")).contains(&"diverged".to_string()));

    // The waiting update does not run, and a newer base does not move it.
    let due = home.drive(&["due", "tests"]);
    due.expect_ok();
    assert_eq!(due.json()["state"], "waits", "{}", due.stdout);
    assert!(
        due.json()["why"].as_str().unwrap().contains("diverged"),
        "{}",
        due.stdout
    );
    let a3 = home.finish(&auth, "a3.txt", "A3");
    home.kk_in(&repo, &["ls"]).expect_ok();
    let updates = home.base_updates(&tests.id);
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0]["to_commit"], json!(a2));
    assert_eq!(updates[0]["state"], "waiting");
    assert!(!tests.workspace.join("a2.txt").exists());

    // Once the chain is straight, the update goes to the newest tip.
    home.jj(&tests.workspace, &["rebase", "-s", &merge, "-d", &b1]);
    home.kk_in(&repo, &["ls"]).expect_ok();
    assert_eq!(home.base_updates(&tests.id)[0]["to_commit"], json!(a3));
    let done = home.drive(&["due", "tests"]);
    done.expect_ok();
    assert_eq!(done.json()["state"], "done", "{}", done.stdout);
    assert!(tests.workspace.join("a3.txt").is_file());
}
