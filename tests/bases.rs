//! Parents and bases: `kk new` on a parent thread, the waiting base
//! updates that catch-up writes when a parent finishes more, `kk sync`,
//! and `kk set --base trunk`. See `docs/reference/book/03-threads.md#parents-and-bases`,
//! `docs/reference/book/05-cascade.md#what-starts-an-update`, and the
//! "Finishing and bases" and "Updates" tables in
//! `docs/reference/book/14-testing.md`.
//!
//! `kk new` runs for real, with the fake Rex server and the scripted
//! harness. The other tests make threads with [`Home::add_thread`] and
//! [`Home::add_child`], which start no agent.

use crate::support;

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use support::{Home, Thread};

fn setup() -> (Home, PathBuf, String, Thread) {
    let home = Home::new();
    let repo = std::fs::canonicalize(home.repo("app")).unwrap();
    let repo_id = home.register(&repo);
    let auth = home.add_thread(&repo, &repo_id, "auth");
    (home, repo, repo_id, auth)
}

fn thread_row(home: &Home, slug: &str) -> Value {
    home.rows(&format!("SELECT * FROM threads WHERE slug = '{slug}'"))
        .pop()
        .unwrap_or_else(|| panic!("no thread {slug}"))
}

fn waiting(shape: &str, from: &str, to: &str) -> Value {
    json!({ "shape": shape, "from_commit": from, "to_commit": to, "state": "waiting" })
}

fn status(home: &Home, repo: &Path, name: &str) -> Value {
    let run = home.kk_in(repo, &["status", name, "--json"]);
    run.expect_ok();
    run.json()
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
fn new_inside_a_thread_sits_on_its_finished_tip_without_its_unfinished_files() {
    let (home, repo, _, auth) = setup();
    let a1 = home.finish(&auth, "a1.txt", "A1");
    for file in ["x.txt", "y.txt", "z.txt"] {
        std::fs::write(auth.workspace.join(file), "unfinished\n").unwrap();
    }

    let run = home.kk_in(&auth.workspace, &["new", "cart-tests"]);
    run.expect_ok();
    assert!(
        run.stdout
            .starts_with("note: auth has 3 unfinished files; cart-tests starts without them\n"),
        "{}",
        run.stdout
    );
    assert!(
        run.stdout
            .contains(&format!("cart-tests  on auth {}", &a1[..8])),
        "{}",
        run.stdout
    );
    let row = thread_row(&home, "cart-tests");
    assert_eq!(row["parent_id"], json!(auth.id));
    assert_eq!(row["synced_base"], json!(a1));
    assert_eq!(row["created_by"], Value::Null);
    let workspace = PathBuf::from(row["workspace_path"].as_str().unwrap());
    assert_eq!(home.commit(&workspace, "@-"), a1);
    assert!(workspace.join("a1.txt").is_file());
    assert!(!workspace.join("x.txt").exists());

    // `kk ls` draws it under its parent, in sync and not diverged.
    let child = status(&home, &repo, "cart-tests");
    assert_eq!(child["parent"], json!(auth.id));
    assert_eq!(conditions(&child), Vec::<String>::new());
    let listed = home.kk_in(&repo, &["ls"]);
    assert!(listed.stdout.contains("└ cart-tests"), "{}", listed.stdout);
}

#[test]
fn new_on_a_parent_with_changes_and_nothing_finished_is_refused_naming_kk_done() {
    let (home, repo, _, auth) = setup();
    std::fs::write(auth.workspace.join("x.txt"), "unfinished\n").unwrap();
    let run = home.kk_in(&repo, &["new", "cart", "--base", "auth", "--json"]);
    run.expect_code(4);
    let error = &run.json()["error"];
    assert_eq!(error["reason"], "nothing_finished");
    assert!(error["next"][0].as_str().unwrap().starts_with("kk done"));
    assert!(
        home.rows("SELECT * FROM threads WHERE slug = 'cart'")
            .is_empty()
    );
}

#[test]
fn a_child_takes_its_parents_mode_and_may_not_be_wider() {
    let (home, repo, _, auth) = setup();
    home.write_db(|tx| {
        tx.execute(
            "UPDATE threads SET mode = 'guarded', permissions = 'ask' WHERE thread_id = ?1",
            [&auth.id],
        )
        .unwrap();
    });
    for args in [
        [
            "new",
            "wide",
            "--base",
            "auth",
            "--mode",
            "autonomous",
            "--json",
        ],
        [
            "new",
            "wide",
            "--base",
            "auth",
            "--permissions",
            "reviewed",
            "--json",
        ],
    ] {
        let run = home.kk_in(&repo, &args);
        run.expect_code(4);
        assert_eq!(run.json()["error"]["reason"], "wider_than_parent");
    }
    home.kk_in(&repo, &["new", "narrow", "--base", "auth"])
        .expect_ok();
    let row = thread_row(&home, "narrow");
    assert_eq!(row["mode"], "guarded");
    assert_eq!(row["permissions"], "ask");
}

#[test]
fn an_agent_starts_a_helper_on_its_own_thread() {
    let (home, repo, _, _) = setup();
    home.kk_in(&repo, &["new", "lead"]).expect_ok();
    let lead = thread_row(&home, "lead");
    let id = lead["thread_id"].as_str().unwrap();
    let workspace = PathBuf::from(lead["workspace_path"].as_str().unwrap());

    let run = home.kk_env(
        &workspace,
        &["new", "helper", "--json"],
        &[("KIKI_THREAD", id)],
    );
    run.expect_ok();
    assert_eq!(run.json()["parent"], json!(id));
    assert_eq!(run.json()["created_by"], json!(id));
    // Another thread that it did not make is out of its reach.
    let other = home.kk_in(&repo, &["new", "other"]);
    other.expect_ok();
    let refused = home.kk_env(
        &workspace,
        &["new", "x", "--base", "other", "--json"],
        &[("KIKI_THREAD", id)],
    );
    refused.expect_code(3);
}

#[test]
fn unfinished_edits_in_the_parent_start_no_update() {
    let (home, repo, repo_id, auth) = setup();
    let trunk = home.commit(&repo, "main");
    let tests = home.add_child(&repo, &repo_id, "tests", &auth, &trunk);
    std::fs::write(auth.workspace.join("x.txt"), "x\n").unwrap();
    home.jj(&auth.workspace, &["status"]);
    // A revision with no description is not finished either.
    home.jj(&auth.workspace, &["new"]);
    home.kk_in(&repo, &["ls"]).expect_ok();
    assert!(home.base_updates(&tests.id).is_empty());
    assert_eq!(
        conditions(&status(&home, &repo, "tests")),
        Vec::<String>::new()
    );
}

#[test]
fn waiting_updates_merge_into_one_and_go_when_the_tip_goes_back() {
    let (home, repo, repo_id, auth) = setup();
    let trunk = home.commit(&repo, "main");
    let tests = home.add_child(&repo, &repo_id, "tests", &auth, &trunk);

    let a1 = home.finish(&auth, "a1.txt", "A1");
    home.kk_in(&repo, &["ls"]).expect_ok();
    assert_eq!(home.base_updates(&tests.id), [waiting("move", &trunk, &a1)]);
    let a2 = home.finish(&auth, "a2.txt", "A2");
    let a3 = home.finish(&auth, "a3.txt", "A3");
    home.kk_in(&repo, &["ls"]).expect_ok();
    // One row, straight to A3.
    assert_eq!(home.base_updates(&tests.id), [waiting("move", &trunk, &a3)]);
    assert_eq!(home.events_of("update_retargeted").len(), 1);

    // The parent abandons all three: the base is back where the child
    // sits, so the waiting update is dropped.
    home.jj(&auth.workspace, &["abandon", &format!("{a1}::{a3}")]);
    let _ = a2;
    home.kk_in(&repo, &["ls"]).expect_ok();
    assert!(home.base_updates(&tests.id).is_empty());
    assert_eq!(home.events_of("update_dropped").len(), 1);
}

#[test]
fn a_started_update_keeps_its_target_and_a_second_one_waits() {
    let (home, repo, repo_id, auth) = setup();
    let trunk = home.commit(&repo, "main");
    let tests = home.add_child(&repo, &repo_id, "tests", &auth, &trunk);
    let a1 = home.finish(&auth, "a1.txt", "A1");
    home.kk_in(&repo, &["ls"]).expect_ok();
    // The update module takes the row over: it starts it.
    home.write_db(|tx| {
        tx.execute(
            "UPDATE base_updates SET state = 'updating' WHERE thread_id = ?1",
            [&tests.id],
        )
        .unwrap();
    });
    let a2 = home.finish(&auth, "a2.txt", "A2");
    home.kk_in(&repo, &["ls"]).expect_ok();
    assert_eq!(
        home.base_updates(&tests.id),
        [
            json!({ "shape": "move", "from_commit": trunk, "to_commit": a1, "state": "updating" }),
            waiting("move", &a1, &a2),
        ]
    );
}

#[test]
fn a_rewritten_base_waits_as_the_rewritten_shape() {
    let (home, repo, repo_id, auth) = setup();
    let a1 = home.finish(&auth, "a1.txt", "A1");
    let tests = home.add_child(&repo, &repo_id, "tests", &auth, &a1);
    std::fs::write(tests.workspace.join("t.txt"), "t\n").unwrap();
    home.jj(&tests.workspace, &["commit", "-m", "T1"]);
    home.kk_in(&repo, &["ls"]).expect_ok();
    assert!(home.base_updates(&tests.id).is_empty());

    // The parent rewrites A1 beneath the child. jj rebuilds the child's
    // revisions, and its folder is now behind.
    home.jj(
        &auth.workspace,
        &["describe", "-r", &a1, "-m", "A1, renamed"],
    );
    let a1_new = home.commit(&auth.workspace, "@-");
    home.kk_in(&repo, &["ls"]).expect_ok();
    assert_eq!(
        home.base_updates(&tests.id),
        [waiting("rewritten", &a1, &a1_new)]
    );
    let shown = status(&home, &repo, "tests");
    assert!(conditions(&shown).contains(&"behind".to_string()));
    assert!(!conditions(&shown).contains(&"diverged".to_string()));
}

#[test]
fn sync_with_nothing_waiting_says_so() {
    let (home, repo, repo_id, auth) = setup();
    let trunk = home.commit(&repo, "main");
    let tests = home.add_child(&repo, &repo_id, "tests", &auth, &trunk);
    let run = home.kk_in(&tests.workspace, &["sync"]);
    run.expect_ok();
    assert_eq!(
        run.stdout,
        format!(
            "tests is up to date with auth {}; nothing to do\n",
            &trunk[..8]
        )
    );
}

#[test]
fn sync_runs_the_waiting_update_and_prints_its_note() {
    let (home, repo, repo_id, auth) = setup();
    let trunk = home.commit(&repo, "main");
    let tests = home.add_child(&repo, &repo_id, "tests", &auth, &trunk);
    let a1 = home.finish(&auth, "a1.txt", "A1");
    let run = home.kk_in(&tests.workspace, &["sync"]);
    run.expect_ok();
    // The output is the note: both bases and the changed file.
    assert!(
        run.stdout.contains(&format!(
            "The base of this thread moved from auth {} to auth {}.",
            &trunk[..8],
            &a1[..8]
        )),
        "{}",
        run.stdout
    );
    assert!(
        run.stdout.contains("These files changed on disk: a1.txt."),
        "{}",
        run.stdout
    );
    assert!(run.stdout.contains("Conflicts: none."), "{}", run.stdout);
    assert_eq!(home.base_updates(&tests.id)[0]["state"], "done");
    assert!(tests.workspace.join("a1.txt").is_file());
    assert_eq!(thread_row(&home, "tests")["synced_base"], json!(a1));
    // With nothing left to do, it says so.
    let again = home.kk_in(&tests.workspace, &["sync"]);
    again.expect_ok();
    assert!(again.stdout.contains("nothing to do"), "{}", again.stdout);
}

#[test]
fn sync_refuses_an_agent_with_background_work_and_another_thread() {
    let (home, repo, repo_id, auth) = setup();
    let trunk = home.commit(&repo, "main");
    let tests = home.add_child(&repo, &repo_id, "tests", &auth, &trunk);
    let as_tests = [("KIKI_THREAD", tests.id.as_str())];
    home.kk_env(&repo, &["sync", "auth", "--json"], &as_tests)
        .expect_code(3);
    // A stand-in agent whose batch started a background command.
    let agent = home.live_agent(&tests, "claude-code");
    home.agent_hook(&agent, "UserPromptSubmit", json!({"prompt": "go"}))
        .expect_ok();
    home.agent_hook(
        &agent,
        "PostToolBatch",
        json!({"tool_calls": [{"tool_name": "Bash",
            "tool_input": {"command": "npm test", "run_in_background": true}}]}),
    )
    .expect_ok();
    home.finish(&auth, "a1.txt", "A1");
    let run = home.kk_env(&tests.workspace, &["sync", "--json"], &as_tests);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "background_work");
}

#[test]
fn detach_puts_the_child_on_the_trunk_commit_beneath_and_keeps_its_revisions() {
    let (home, repo, repo_id, auth) = setup();
    let trunk = home.commit(&repo, "main");
    let a1 = home.finish(&auth, "a1.txt", "A1");
    let tests = home.add_child(&repo, &repo_id, "tests", &auth, &a1);
    let u1 = home.finish(&tests, "u1.txt", "U1");
    let a2 = home.finish(&auth, "a2.txt", "A2");
    home.kk_in(&repo, &["ls"]).expect_ok();
    assert_eq!(home.base_updates(&tests.id), [waiting("move", &a1, &a2)]);
    let history = |home: &Home| {
        home.jj(
            &tests.workspace,
            &[
                "log",
                "--no-graph",
                "-r",
                "::@",
                "-T",
                "commit_id ++ \"\\n\"",
            ],
        )
    };
    let before = history(&home);

    let run = home.kk_in(&repo, &["set", "tests", "--base", "trunk"]);
    run.expect_ok();
    assert_eq!(
        run.stdout,
        format!(
            "tests no longer follows auth; its base is trunk {}\n1 revision from auth is now its own\n",
            &trunk[..8]
        )
    );
    assert_eq!(history(&home), before);
    let row = thread_row(&home, "tests");
    assert_eq!(row["parent_id"], Value::Null);
    assert_eq!(row["detached_from"], json!(auth.id));
    assert_eq!(row["synced_base"], json!(trunk));
    assert!(home.base_updates(&tests.id).is_empty());
    let shown = status(&home, &repo, "tests");
    assert_eq!(shown["parent"], Value::Null);
    assert_eq!(conditions(&shown), Vec::<String>::new());
    assert_eq!(shown["finished_tip"], json!(u1));
    assert_eq!(shown["finished_revisions"], 2);
    // The parent is not diverged either, and a new finish there queues
    // nothing for the detached thread.
    assert!(!conditions(&status(&home, &repo, "auth")).contains(&"diverged".to_string()));
    home.finish(&auth, "a3.txt", "A3");
    home.kk_in(&repo, &["ls"]).expect_ok();
    assert!(home.base_updates(&tests.id).is_empty());
    assert_eq!(home.events_of("detached").len(), 1);
}

#[test]
fn detach_refuses_a_root_thread_an_agent_and_a_thread_in_an_update() {
    let (home, repo, repo_id, auth) = setup();
    let trunk = home.commit(&repo, "main");
    let run = home.kk_in(&repo, &["set", "auth", "--base", "trunk", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "on_trunk");

    let tests = home.add_child(&repo, &repo_id, "tests", &auth, &trunk);
    home.kk_env(
        &repo,
        &["set", "tests", "--base", "trunk"],
        &[("KIKI_THREAD", &auth.id)],
    )
    .expect_code(3);
    let now = home.now_ms();
    home.write_db(|tx| {
        tx.execute(
            "INSERT INTO base_updates (update_id, thread_id, shape, from_commit, to_commit,
               state, created_at)
             VALUES ('u1', ?1, 'move', 'a', 'b', 'updating', ?2)",
            rusqlite::params![tests.id, now],
        )
        .unwrap();
    });
    let run = home.kk_in(&repo, &["set", "tests", "--base", "trunk", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "busy");

    // Trunk is the only base a thread can move to, and a base change
    // goes alone. The old command is gone (D-0038).
    let run = home.kk_in(&repo, &["set", "tests", "--base", "auth", "--json"]);
    run.expect_code(2);
    assert_eq!(run.json()["error"]["reason"], "bad_base");
    home.kk_in(&repo, &["set", "tests", "--base", "trunk", "--pin"])
        .expect_code(2);
    home.kk_in(&repo, &["detach", "tests"]).expect_code(2);
}

#[test]
fn a_detached_thread_gets_a_rewritten_update_when_its_old_parent_amends_a_shared_revision() {
    let (home, repo, repo_id, auth) = setup();
    let a1 = home.finish(&auth, "a1.txt", "A1");
    let tests = home.add_child(&repo, &repo_id, "tests", &auth, &a1);
    home.finish(&tests, "u1.txt", "U1");
    home.kk_in(&repo, &["set", "tests", "--base", "trunk"])
        .expect_ok();
    let trunk = thread_row(&home, "tests")["synced_base"].clone();

    // `auth` amends A1, which `tests` now owns too. jj rebuilds `tests`
    // above it, so its folder is stale, though its base did not move
    // (`03-threads.md#detaching`).
    std::fs::write(auth.workspace.join("fix.txt"), "fix\n").unwrap();
    home.jj(&auth.workspace, &["squash", "--into", &a1]);
    home.kk_in(&repo, &["ls"]).expect_ok();
    let updates = home.base_updates(&tests.id);
    assert_eq!(updates.len(), 1, "{updates:?}");
    assert_eq!(updates[0]["shape"], "rewritten");
    assert_eq!(updates[0]["to_commit"], trunk);
    assert!(conditions(&status(&home, &repo, "tests")).contains(&"behind".to_string()));

    let run = home.kk_in(&tests.workspace, &["sync"]);
    run.expect_ok();
    assert!(
        run.stdout.contains("jj rewrote revisions of this thread")
            && run.stdout.contains("These files changed on disk: fix.txt."),
        "{}",
        run.stdout
    );
    assert!(tests.workspace.join("fix.txt").is_file());
    assert_eq!(home.base_updates(&tests.id)[0]["state"], "done");
    assert!(!conditions(&status(&home, &repo, "tests")).contains(&"behind".to_string()));
}

#[test]
fn a_finished_revision_rewritten_from_another_folder_is_brought_in_by_kk_sync() {
    let (home, repo, repo_id, auth) = setup();
    let a1 = home.finish(&auth, "a1.txt", "A1");
    let tests = home.add_child(&repo, &repo_id, "tests", &auth, &a1);
    let u1 = home.finish(&tests, "u1.txt", "U1");
    std::fs::write(tests.workspace.join("draft.txt"), "unfinished\n").unwrap();
    home.kk_in(&repo, &["ls"]).expect_ok();
    assert!(home.base_updates(&tests.id).is_empty());

    // The owner squashes a file into U1 from the main folder. The base of
    // `tests` stays A1, but its folder is now stale.
    home.jj(&repo, &["new", &u1]);
    std::fs::write(repo.join("owner.txt"), "owner\n").unwrap();
    home.jj(&repo, &["squash", "--into", &u1]);
    home.kk_in(&repo, &["ls"]).expect_ok();
    assert_eq!(home.base_updates(&tests.id)[0]["shape"], "rewritten");

    // `kk done` points to `kk sync`, and `kk sync` brings the files in.
    let refused = home.kk_in(&tests.workspace, &["done", "-m", "Draft", "--json"]);
    refused.expect_code(4);
    assert_eq!(refused.json()["error"]["reason"], "stale");
    home.kk_in(&tests.workspace, &["sync"]).expect_ok();
    assert_eq!(
        std::fs::read_to_string(tests.workspace.join("owner.txt")).unwrap(),
        "owner\n"
    );
    assert_eq!(
        std::fs::read_to_string(tests.workspace.join("draft.txt")).unwrap(),
        "unfinished\n"
    );
    home.kk_in(&tests.workspace, &["done", "-m", "Draft"])
        .expect_ok();
}
