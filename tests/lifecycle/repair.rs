//! `kk inbox`, for the problems this build can have. See
//! `docs/reference/book/03-threads.md#repair`.

use std::time::Duration;

use serde_json::json;

use super::support::wait_for;
use super::{SOON, World, read, world};

/// A thread `login` with no agent, whose folder was deleted by hand.
fn missing(w: &World) -> std::path::PathBuf {
    let made = w.home.add_thread(&w.repo, &w.repo_id, "login");
    std::fs::write(made.workspace.join("src/app.txt"), "saved edit\n").unwrap();
    // jj saves the edit before the folder goes.
    w.home.jj(&made.workspace, &["status"]);
    std::fs::remove_dir_all(&made.workspace).unwrap();
    made.workspace
}

#[test]
fn a_missing_folder_is_listed_and_made_again_at_the_last_working_revision() {
    let w = world();
    let folder = missing(&w);

    let listed = w.kk(&["inbox", "--json"]);
    listed.expect_ok();
    let problem = &listed.json()["problems"][0];
    assert_eq!(problem["kind"], "folder_missing");
    let names: Vec<&str> = problem["choices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|choice| choice["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["recreate", "close"]);

    // With no terminal and no choice, it lists and exits with 3.
    let asked = w.kk(&["inbox", "login"]);
    asked.expect_code(3);
    assert!(asked.stderr.contains("recreate"), "{}", asked.stderr);
    // With --json it is a read, which a script answers with --choose.
    let listed = w.kk(&["inbox", "login", "--json"]);
    listed.expect_ok();
    assert_eq!(listed.json()["problems"][0]["kind"], "folder_missing");

    // An agent may not take a choice that is the owner's.
    let other = w.home.add_thread(&w.repo, &w.repo_id, "other");
    w.home
        .kk_env(
            &w.repo,
            &["inbox", "login", "--choose", "recreate"],
            &[("KIKI_THREAD", &other.id)],
        )
        .expect_code(3);

    w.kk(&["inbox", "login", "--choose", "recreate"])
        .expect_ok();
    assert_eq!(read(&folder.join("src/app.txt")), "saved edit\n");
    assert!(w.workspaces().contains(&"app-kiki-login".to_string()));
    assert_eq!(w.kk(&["inbox", "--json"]).json()["problems"], json!([]));

    // Asked again, the problem is gone: refused with 4.
    w.kk(&["inbox", "login", "--choose", "recreate"])
        .expect_code(4);
}

#[test]
fn a_thread_whose_folder_is_missing_can_be_closed_and_keeps_its_revisions() {
    let w = world();
    missing(&w);
    let run = w.kk(&["inbox", "login", "--choose", "close", "--json"]);
    run.expect_ok();
    assert_eq!(w.thread("login")["lifecycle"], "closed");
    assert!(!w.workspaces().contains(&"app-kiki-login".to_string()));
    // Git's record of the gone folder is dropped too, so the path can be
    // used again.
    let worktrees = w
        .home
        .jj(&w.repo, &["util", "exec", "--", "git", "worktree", "list"]);
    assert!(!worktrees.contains("app-kiki-login"), "{worktrees}");
    let unfinished = w
        .home
        .rows("SELECT plan FROM operations WHERE kind = 'cleanup'");
    assert!(
        unfinished[0]["plan"]
            .as_str()
            .unwrap()
            .contains("unfinished_only"),
        "{unfinished:?}"
    );
}

#[test]
fn a_stuck_operation_can_be_tried_again() {
    let w = world();
    w.home.add_thread(&w.repo, &w.repo_id, "login");
    let commit = w.home.jj(
        &w.repo,
        &["log", "--no-graph", "-r", "main", "-T", "commit_id"],
    );
    w.home
        .jj(&w.repo, &["bookmark", "create", "login", "-r", &commit]);
    w.home.write_db(|tx| {
        tx.execute(
            "UPDATE threads SET bookmark = 'login', bookmark_commit = ?1",
            [&commit],
        )
        .unwrap();
    });
    for n in 0..3 {
        w.home.jj_fault(
            &format!("delete-{n}"),
            json!({ "match": ["delete"], "action": "fail", "stderr": "disk on fire" }),
        );
    }
    // The close gets past the forget, so it only goes forward. The step
    // fails, and catch-up tries it twice more.
    w.kk(&["close", "login"]).expect_code(1);
    wait_for("the operation to stick", SOON, || {
        w.kk(&["ls"]).expect_ok();
        let state = w.home.rows("SELECT state FROM operations")[0]["state"].clone();
        (state == "stuck").then_some(())
    });
    let problem = &w.kk(&["inbox", "--json"]).json()["problems"][0];
    assert_eq!(problem["kind"], "operation_stuck");
    // Past its point, it cannot be undone; only tried again.
    assert_eq!(problem["choices"].as_array().unwrap().len(), 1);

    w.kk(&["inbox", "login", "--choose", "retry"]).expect_ok();
    assert_eq!(w.thread("login")["lifecycle"], "closed");
    assert!(!w.bookmarks().contains("login "));
}

#[test]
fn a_late_edit_in_the_trash_is_restored_beside_the_workspace() {
    let w = world();
    w.new_thread("login");
    w.kk(&["close", "login"]).expect_ok();
    let moved = std::path::PathBuf::from(w.trash()[0]["trash_path"].as_str().unwrap());
    std::fs::write(moved.join("src/app.txt"), "a stray write\n").unwrap();
    w.home.advance_clock(Duration::from_secs(8 * 86_400));
    w.kk(&["ls"]).expect_ok();

    let problem = &w.kk(&["inbox", "--json"]).json()["problems"][0];
    assert_eq!(problem["kind"], "trash_late_edit");
    w.kk(&["inbox", "login", "--choose", "restore-beside"])
        .expect_ok();
    let short = {
        let id = w.trash()[0]["entry_id"].as_str().unwrap().to_string();
        id[id.len() - 8..].to_string()
    };
    let beside = w
        .folder("login")
        .with_file_name(format!("app-kiki-login-late-{short}"));
    assert_eq!(read(&beside.join("src/app.txt")), "a stray write\n");
    assert!(!moved.exists());
    assert_eq!(w.trash()[0]["state"], "restored");
}

#[test]
fn a_failed_creation_that_left_edits_can_be_cleaned_up_by_the_owner() {
    let w = world();
    w.home.harness_script(
        "default",
        json!({
            "session_start": false,
            "steps": [{ "do": "write", "path": "src/new.txt", "text": "an edit\n" }],
        }),
    );
    let folder = w.folder("login");
    let mut new = w.home.spawn_kk(&w.repo, &["new", "login"]);
    new.wait_for("the harness to write", || {
        folder.join("src/new.txt").is_file().then_some(())
    });
    w.home.advance_clock(Duration::from_secs(61));
    new.finish().expect_code(1);
    assert_eq!(w.thread("login")["lifecycle"], "failed");
    assert!(folder.join("src/new.txt").is_file());

    let problem = &w.kk(&["inbox", "--json"]).json()["problems"][0];
    assert_eq!(problem["kind"], "creation_failed");
    w.kk(&["inbox", "login", "--choose", "clean-up"])
        .expect_ok();
    assert_eq!(w.thread("login")["lifecycle"], "closed");
    assert!(!folder.exists());
    let moved = std::path::PathBuf::from(w.trash().last().unwrap()["trash_path"].as_str().unwrap());
    assert_eq!(read(&moved.join("src/new.txt")), "an edit\n");
}

#[test]
fn two_harnesses_are_both_shown_and_only_the_owner_may_end_one() {
    let w = world();
    w.new_thread("login");
    let thread_id = w.id("login");
    // A second harness for one thread needs kiki to be wrong that the
    // first one ended, which a test cannot cause on demand. So the first
    // run's row is marked ended by hand, and a second run is launched.
    w.home.write_db(|tx| {
        tx.execute(
            "UPDATE sessions SET state = 'ended' WHERE thread_id = ?1",
            [&thread_id],
        )
        .unwrap()
    });
    w.home.drive(&["start", &thread_id, "restart"]).expect_ok();
    wait_for("the second harness to report in", SOON, || {
        w.home
            .rows(&format!(
                "SELECT 1 FROM sessions WHERE thread_id = '{thread_id}'
                 AND attempt = 2 AND state = 'running'"
            ))
            .first()
            .cloned()
    });
    let pids: Vec<i64> = w
        .home
        .rows(&format!(
            "SELECT pid FROM sessions WHERE thread_id = '{thread_id}' ORDER BY attempt"
        ))
        .iter()
        .map(|run| run["pid"].as_i64().unwrap())
        .collect();
    assert_eq!(pids.len(), 2);
    assert!(pids.iter().all(|pid| super::support::process_exists(*pid)));

    // A restart refuses and points to repair.
    let restart = w.kk(&["resume", "login", "--json"]);
    restart.expect_code(4);
    assert_eq!(restart.json()["error"]["reason"], "two_harnesses");

    // Repair shows both, and the status lists it for attention.
    let listed = w.kk(&["inbox", "--json"]);
    listed.expect_ok();
    let problem = listed.json()["problems"]
        .as_array()
        .unwrap()
        .iter()
        .find(|problem| problem["kind"] == "two_harnesses")
        .cloned()
        .expect("a two_harnesses problem");
    let names: Vec<&str> = problem["choices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|choice| choice["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["end-1", "end-2"]);
    let status = w.kk(&["status", "login", "--json"]);
    status.expect_ok();
    assert_eq!(status.json()["problems"][0]["kind"], "two_harnesses");

    // An agent may not end one.
    let other = w.home.add_thread(&w.repo, &w.repo_id, "other");
    w.home
        .kk_env(
            &w.repo,
            &["inbox", "login", "--choose", "end-1"],
            &[("KIKI_THREAD", &other.id)],
        )
        .expect_code(3);
    assert!(pids.iter().all(|pid| super::support::process_exists(*pid)));

    // The owner ends the first; the second keeps running.
    let ended = w.kk(&["inbox", "login", "--choose", "end-1", "--json"]);
    ended.expect_ok();
    wait_for("the first harness to end", SOON, || {
        (!super::support::process_exists(pids[0])).then_some(())
    });
    assert!(super::support::process_exists(pids[1]));
    assert_eq!(w.live_sessions("login")[0]["attempt"], 2);
    let left = w.kk(&["inbox", "--json"]);
    assert!(
        !left.json()["problems"]
            .as_array()
            .unwrap()
            .iter()
            .any(|problem| problem["kind"] == "two_harnesses"),
        "{}",
        left.stdout
    );
}

/// The names of a listed problem's choices.
fn choice_names(problem: &serde_json::Value) -> Vec<String> {
    problem["choices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|choice| choice["name"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_workspace_that_jj_forgot_is_copied_aside_and_added_again() {
    let w = world();
    let made = w.home.add_thread(&w.repo, &w.repo_id, "login");
    std::fs::write(made.workspace.join("src/app.txt"), "an edit\n").unwrap();
    w.home
        .jj(&w.repo, &["workspace", "forget", "app-kiki-login"]);

    let listed = w.kk(&["inbox", "--json"]);
    listed.expect_ok();
    let problem = &listed.json()["problems"][0];
    assert_eq!(problem["kind"], "workspace_unknown", "{}", listed.stdout);
    assert_eq!(choice_names(problem), ["add-again"]);

    w.kk(&["inbox", "login", "--choose", "add-again"])
        .expect_ok();
    assert!(w.workspaces().contains(&"app-kiki-login".to_string()));
    assert!(made.workspace.join("src").is_dir());
    // The old folder, edit and all, is in the recovery copy.
    let plan: serde_json::Value = serde_json::from_str(
        w.home
            .rows("SELECT plan FROM operations WHERE kind = 'repair'")[0]["plan"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let copy = std::path::PathBuf::from(plan["copy"].as_str().unwrap());
    assert_eq!(read(&copy.join("src/app.txt")), "an edit\n");
    assert_eq!(w.kk(&["inbox", "--json"]).json()["problems"], json!([]));
}

#[test]
fn a_missing_terminal_is_made_again_and_the_agent_resumes() {
    let w = world();
    w.new_thread("login");
    let before = w.thread("login")["rex_session"].clone();
    // Rex lost the session, as if its window was closed by hand.
    w.home.write_db(|tx| {
        tx.execute("UPDATE threads SET rex_session = 'session:999'", [])
            .unwrap();
    });
    let listed = w.kk(&["inbox", "--json"]);
    let problem = &listed.json()["problems"][0];
    assert_eq!(problem["kind"], "terminal_missing", "{}", listed.stdout);
    assert_eq!(choice_names(problem), ["restart"]);

    // The old agent still runs in the session that kiki no longer knows,
    // so kiki cannot hang up its terminal. It waits for the agent to end,
    // and then ends it by force. Moving the fake clock skips that wait.
    let choose = w
        .home
        .spawn_kk(&w.repo, &["inbox", "login", "--choose", "restart"]);
    let until = w.home.waiting_until(choose.id(), "end_wait");
    w.home.set_clock(until);
    choose.finish().expect_ok();
    wait_for("the agent to resume", SOON, || {
        (w.home.harness_starts().len() == 2).then_some(())
    });
    let after = w.thread("login")["rex_session"].clone();
    assert!(after.is_string() && after != "session:999" && after != before);
    assert_eq!(w.kk(&["inbox", "--json"]).json()["problems"], json!([]));
}

#[test]
fn of_two_terminals_the_owner_ends_one_and_the_claiming_one_is_marked() {
    use kiki::outside::rex::Rex;
    let w = world();
    w.new_thread("login");
    let session = w.thread("login")["rex_session"]
        .as_str()
        .unwrap()
        .to_string();
    // Someone opened a second terminal in the thread's session.
    let socket = kiki::thread::rex_server::spec(&w.home.state_dir()).socket;
    let mut rex = kiki::outside::rex::RexCli::new("unused")
        .connect(&socket, Duration::from_secs(5))
        .unwrap();
    let opened = rex
        .call(
            "session.new_window",
            json!({
                "session_id": session,
                "window_label": "extra",
                "layout": {"block": {"flavor": "com.superlogical.terminal.shell",
                  "options": {"command": ["/bin/sleep", "600"], "shell": "none"}}},
            }),
        )
        .unwrap();
    let extra = opened["block_ids"][0].as_str().unwrap().to_string();

    let listed = w.kk(&["inbox", "--json"]);
    let problem = &listed.json()["problems"][0];
    assert_eq!(problem["kind"], "two_terminals", "{}", listed.stdout);
    let choices = problem["choices"].as_array().unwrap();
    assert_eq!(choices.len(), 2);
    let marked: Vec<&serde_json::Value> = choices
        .iter()
        .filter(|choice| {
            choice["text"]
                .as_str()
                .unwrap()
                .contains("claimed the newest attempt")
        })
        .collect();
    assert_eq!(marked.len(), 1, "{choices:?}");
    assert!(choices.iter().all(|choice| choice["owner_only"] == true));
    let end = format!("end-{}", extra.rsplit(':').next().unwrap());
    assert_ne!(marked[0]["name"], json!(end));

    w.kk(&["inbox", "login", "--choose", &end]).expect_ok();
    assert_eq!(w.kk(&["inbox", "--json"]).json()["problems"], json!([]));
    assert_eq!(w.home.harness_starts().len(), 1);
}

#[test]
fn a_folder_both_in_place_and_in_the_trash_is_picked_and_the_other_stays_in_the_trash() {
    let w = world();
    let made = w.home.add_thread(&w.repo, &w.repo_id, "login");
    w.home.stop_at("cleanup.rename_to_trash:before");
    let run = w.kk(&["close", "login"]);
    assert_eq!(run.signal, Some(libc::SIGKILL), "{run:?}");
    std::fs::remove_file(w.home.layout().stop_at()).ok();
    // Someone made the trash path by hand while kiki was down.
    let target = std::path::PathBuf::from(
        w.home.rows("SELECT trash_path FROM trash")[0]["trash_path"]
            .as_str()
            .unwrap(),
    );
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(target.join("other.txt"), "the other copy\n").unwrap();
    wait_for("the cleanup to stick", SOON, || {
        w.kk(&["ls"]).expect_ok();
        let state = w.home.rows("SELECT state FROM operations")[0]["state"].clone();
        (state == "stuck").then_some(())
    });
    let listed = w.kk(&["inbox", "--json"]);
    let problems = listed.json()["problems"].clone();
    assert_eq!(problems.as_array().unwrap().len(), 1, "{problems}");
    assert_eq!(problems[0]["kind"], "both_present");
    assert_eq!(choice_names(&problems[0]), ["use-folder", "use-trash"]);

    // An agent may pick, since both copies stay.
    w.kk(&["inbox", "login", "--choose", "use-trash"])
        .expect_ok();
    assert_eq!(w.thread("login")["lifecycle"], "closed");
    assert!(!made.workspace.exists());
    assert_eq!(read(&target.join("other.txt")), "the other copy\n");
    let held = w
        .home
        .rows("SELECT trash_path FROM trash WHERE state = 'held'");
    assert_eq!(held.len(), 2, "{held:?}");
    let moved = held
        .iter()
        .map(|row| std::path::PathBuf::from(row["trash_path"].as_str().unwrap()))
        .find(|path| *path != target)
        .unwrap();
    assert!(moved.join("src").is_dir());
}

/// A crash while adding a workspace again loses no edit: after catch-up,
/// the edit is in the folder, or in the recovery copy with the workspace
/// back in jj.
#[test]
fn a_crash_while_adding_a_workspace_again_loses_no_edit() {
    for point in ["repair.save:after", "repair.apply:after"] {
        let w = world();
        let made = w.home.add_thread(&w.repo, &w.repo_id, "login");
        std::fs::write(made.workspace.join("src/app.txt"), "an edit\n").unwrap();
        w.home
            .jj(&w.repo, &["workspace", "forget", "app-kiki-login"]);
        w.home.stop_at(point);
        let run = w.kk(&["inbox", "login", "--choose", "add-again"]);
        assert_eq!(run.signal, Some(libc::SIGKILL), "{point}: {run:?}");
        std::fs::remove_file(w.home.layout().stop_at()).ok();
        w.kk(&["ls"]).expect_ok();

        let ops = w.home.rows("SELECT state, plan FROM operations");
        assert!(
            ops.iter()
                .all(|op| op["state"] == "done" || op["state"] == "undone"),
            "{point}: {ops:?}"
        );
        let plan: serde_json::Value =
            serde_json::from_str(ops[0]["plan"].as_str().unwrap()).unwrap();
        let copy = std::path::PathBuf::from(plan["copy"].as_str().unwrap());
        if ops[0]["state"] == "done" {
            assert_eq!(read(&copy.join("src/app.txt")), "an edit\n", "{point}");
            assert!(w.workspaces().contains(&"app-kiki-login".to_string()));
        } else {
            assert_eq!(
                read(&made.workspace.join("src/app.txt")),
                "an edit\n",
                "{point}"
            );
        }
    }
}

/// The problems of one thread in `kk ls --json`, as the watcher saved them.
fn saved_problems(w: &World, slug: &str) -> Vec<serde_json::Value> {
    let ls = w.kk(&["ls", "--json"]);
    ls.expect_ok();
    ls.json()["repos"][0]["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|thread| thread["name"] == slug)
        .unwrap_or_else(|| panic!("no {slug} in {}", ls.stdout))["repair_problems"]
        .as_array()
        .unwrap()
        .clone()
}

/// Lets each burst of the watcher end until it sleeps on its timer, and
/// returns when the timer rings.
fn settle(w: &World, watcher: u32) -> i64 {
    wait_for("the watcher to settle", SOON, || {
        let wait = w
            .home
            .waits()
            .into_iter()
            .find(|wait| wait["pid"] == watcher)?;
        let until = wait["until"].as_i64()?;
        if wait["why"] == "idle" {
            return Some(until);
        }
        w.home.set_clock(until.max(w.home.now_ms()));
        None
    })
}

#[test]
fn the_watcher_saves_the_deep_checks_and_kk_ls_shows_them_with_their_time() {
    let w = world();
    w.new_thread("login");
    let session = w.thread("login")["rex_session"].clone();
    // Rex lost login's terminal, and jj forgot api's workspace.
    w.home.write_db(|tx| {
        tx.execute(
            "UPDATE threads SET rex_session = 'session:999' WHERE slug = 'login'",
            [],
        )
        .unwrap();
    });
    w.home.add_thread(&w.repo, &w.repo_id, "api");
    w.home.jj(&w.repo, &["workspace", "forget", "app-kiki-api"]);

    // With no watcher, `kk ls` shows nothing new, and it asks Rex nothing.
    let asked = w.home.rex_requests().len();
    assert_eq!(saved_problems(&w, "login"), Vec::<serde_json::Value>::new());
    assert_eq!(saved_problems(&w, "api"), Vec::<serde_json::Value>::new());
    assert_eq!(w.home.rex_requests().len(), asked);

    // The watcher checks when it starts, and saves what it found.
    let watcher = w.home.start_watcher();
    let first = w.home.now_ms();
    let login = saved_problems(&w, "login");
    assert_eq!(login.len(), 1, "{login:?}");
    assert_eq!(login[0]["kind"], "terminal_missing");
    assert_eq!(
        login[0]["checked_at"],
        json!(kiki::outside::clock::utc_text(first))
    );
    let api = saved_problems(&w, "api");
    assert_eq!(api[0]["kind"], "workspace_unknown", "{api:?}");

    // The text and the attention list say so too, with the check's time.
    let text = w.kk(&["ls"]);
    let clock = kiki::outside::clock::local_clock_text(first);
    assert!(
        text.stdout
            .contains(&format!("terminal missing, checked {clock}")),
        "{}",
        text.stdout
    );
    let status = w.kk(&["status", "--json"]);
    status.expect_ok();
    let attention = status.json()["attention"].clone();
    let item = attention
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["kind"] == "terminal_missing")
        .unwrap_or_else(|| panic!("{attention}"))
        .clone();
    assert_eq!(item["thread"], "login");
    assert!(item["checked_at"].is_string(), "{item}");
    let shown = w.home.kk_on_screen(&w.repo, "size 120 40\nsnap\nkey q\n");
    shown.run.expect_ok();
    assert!(
        shown.screens[0].contains("terminal missing, checked 0s ago"),
        "{}",
        shown.screens[0]
    );

    // The terminal is back. The next check on the timer clears login's
    // problem and checks api's again, at the new time.
    w.home.write_db(|tx| {
        tx.execute(
            "UPDATE threads SET rex_session = ?1 WHERE slug = 'login'",
            [session.as_str()],
        )
        .unwrap();
    });
    // Each round lets the watcher's wait end, burst or timer, until a
    // check on the timer has run.
    wait_for("the timer's check", SOON, || {
        let until = settle(&w, watcher.id());
        w.home.set_clock(until);
        saved_problems(&w, "login").is_empty().then_some(())
    });
    let api = saved_problems(&w, "api");
    assert_eq!(api[0]["kind"], "workspace_unknown");
    assert_ne!(
        api[0]["checked_at"],
        json!(kiki::outside::clock::utc_text(first))
    );
    assert_eq!(
        api[0]["found_at"],
        json!(kiki::outside::clock::utc_text(first))
    );
}
