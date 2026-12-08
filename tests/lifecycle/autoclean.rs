//! Automatic cleanup: the rows of the "Cleanup and reopening" table in
//! `docs/reference/book/14-testing.md` that kiki does by itself, and the
//! table "What is cleaned up by itself" in
//! `docs/reference/book/03-threads.md#cleanup-and-trash`.
//!
//! Each test lands real work on the test's own trunk, `main@origin`, with
//! a squash, as a merged pull request would. `kk ls` notices the landing.
//! Then either the real watcher runs, or `kk-test drive cleanups` runs the
//! watcher's cleanup step once, so the test moves the fake clock between
//! passes and sees each one.

use std::path::PathBuf;
use std::time::Duration;

use kiki::cleanup::CLEANUP;
use serde_json::{Value, json};

use super::support::{Thread, Watching, wait_for};
use super::{SOON, World, detail, read, world};

const MINUTE: i64 = 60_000;

/// A world where the root thread `auth` finished A1, which adds `a.txt`,
/// and trunk then got a squash of it. `auth` has its bookmark and an
/// ignored `.env`. `kk ls` noticed the landing at `at`.
struct Landed {
    w: World,
    auth: Thread,
    a1: String,
    at: i64,
}

fn landed() -> Landed {
    let w = world();
    let auth = w.home.add_thread(&w.repo, &w.repo_id, "auth");
    w.home.add_bookmark(&w.repo, &auth);
    std::fs::write(auth.workspace.join(".env"), "SECRET=1\n").unwrap();
    let a1 = w.home.finish(&auth, "a.txt", "A1");
    w.kk(&["ls"]).expect_ok();
    squash_onto_trunk(&w, &[("a.txt", "A1\n")]);
    w.kk(&["ls"]).expect_ok();
    let row = w.thread("auth");
    assert_eq!(row["arrived_how"], "landed", "{row:#}");
    let at = w.home.now_ms();
    Landed { w, auth, a1, at }
}

/// Commits `files` on trunk in the main folder, as one squash, and pushes
/// `main`, so `main@origin` moves as a fetch would move it.
fn squash_onto_trunk(w: &World, files: &[(&str, &str)]) -> String {
    w.home.jj(&w.repo, &["new", "main"]);
    for (path, text) in files {
        std::fs::write(w.repo.join(path), text).unwrap();
    }
    w.home.jj(&w.repo, &["commit", "-m", "Squash (#12)"]);
    w.home.jj(&w.repo, &["bookmark", "set", "main", "-r", "@-"]);
    w.home.jj(&w.repo, &["git", "push", "--bookmark", "main"]);
    w.home.commit(&w.repo, "main@origin")
}

/// Runs the watcher's cleanup step once, at the fake clock's time.
fn cleanups(w: &World) -> Value {
    let run = w.home.drive(&["cleanups"]);
    run.expect_ok();
    run.json()
}

fn set_clock(w: &World, at: i64) {
    w.home.set_clock(at);
}

/// Checks the row "Cleanup done": the whole folder is in the trash, `.env`
/// included; jj forgot the workspace; the local bookmark is gone; and the
/// row stays.
fn assert_cleaned_up(w: &World, thread: &Thread) {
    let row = w.thread(&thread.slug);
    assert_eq!(row["lifecycle"], "closed", "{row:#}");
    assert!(!thread.workspace.exists());
    let name = format!("app-kiki-{}", thread.slug);
    assert!(!w.workspaces().contains(&name), "{:?}", w.workspaces());
    let entry = w
        .trash()
        .into_iter()
        .find(|entry| entry["thread_id"] == json!(thread.id))
        .expect("a trash entry");
    assert_eq!(entry["state"], "held");
    let moved = PathBuf::from(entry["trash_path"].as_str().unwrap());
    assert!(moved.is_dir());
    // A local bookmark that is gone may still be listed, with no commit,
    // while its remote branch remains.
    let bookmarks = w.bookmarks();
    let local = bookmarks
        .lines()
        .find(|line| line.split(' ').next() == Some(thread.slug.as_str()));
    assert!(
        local.is_none_or(|line| line.trim_end() == thread.slug),
        "{bookmarks}"
    );
}

fn assert_still_there(w: &World, thread: &Thread, lifecycle: &str) {
    let row = w.thread(&thread.slug);
    assert_eq!(row["lifecycle"], lifecycle, "{row:#}");
    assert!(thread.workspace.is_dir());
    assert!(
        w.trash()
            .iter()
            .all(|entry| entry["thread_id"] != json!(thread.id)),
        "{:?}",
        w.trash()
    );
}

/// What `kk status <slug> --json` says about why cleanup waits.
fn cleanup_waits(w: &World, slug: &str) -> String {
    let run = w.kk(&["status", slug, "--json"]);
    run.expect_ok();
    run.json()["cleanup_waits"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

/// Lets the watcher run a whole catch-up that begins at `at` or later.
///
/// A catch-up records its time when it ends, so one that ends after `at`
/// may have begun before. So this waits for that one, then wakes the
/// watcher once more, at its own next deadline, and waits for the next.
fn watcher_pass_after(w: &World, watcher: &Watching, at: i64) {
    let pid = watcher.id();
    let mine = |last: &Value| last["pid"] == pid;
    w.home.set_clock(at.max(w.home.now_ms()));
    let first = wait_for("a catch-up at the new time", SOON, || {
        let last = w.home.watch_last();
        (mine(&last) && last["at"].as_i64() >= Some(at)).then(|| last["catch_ups"].as_i64())
    });
    wait_for("one more catch-up", SOON, || {
        let last = w.home.watch_last();
        if mine(&last) && last["catch_ups"].as_i64() > first {
            return Some(());
        }
        if let Some(until) = w
            .home
            .waits()
            .into_iter()
            .find(|wait| wait["pid"] == pid)
            .and_then(|wait| wait["until"].as_i64())
            && until > w.home.now_ms()
        {
            w.home.set_clock(until);
        }
        None
    });
}

/// The row "Landed and idle: 59 minutes, then 61. Still there, then
/// cleaned up with a soft notification", and the row "Cleanup done", with
/// the real watcher.
#[test]
fn a_landed_idle_thread_is_cleaned_up_after_an_hour_with_a_soft_notification() {
    let Landed { w, auth, a1, at } = landed();
    // The bookmark was pushed, so a remote branch exists.
    w.home.jj(&w.repo, &["git", "push", "--bookmark", "auth"]);
    let watcher = w.home.start_watcher();

    watcher_pass_after(&w, &watcher, at + 59 * MINUTE);
    assert_still_there(&w, &auth, "arrived");
    assert!(w.home.notifications().is_empty());

    watcher_pass_after(&w, &watcher, at + 61 * MINUTE);
    assert_cleaned_up(&w, &auth);
    let entry = &w.trash()[0];
    let moved = PathBuf::from(entry["trash_path"].as_str().unwrap());
    assert_eq!(read(&moved.join(".env")), "SECRET=1\n");
    assert_eq!(read(&moved.join("a.txt")), "A1\n");
    // The remote branch stays; kiki never deletes one.
    let remote = w.home.jj(
        &w.repo,
        &[
            "--ignore-working-copy",
            "bookmark",
            "list",
            "--all-remotes",
            "auth",
            "-T",
            r#"if(remote, name ++ "@" ++ remote ++ "\n")"#,
        ],
    );
    assert!(remote.contains("auth@origin"), "{remote}");
    // The row stays, with its landed work.
    let row = w.thread("auth");
    assert_eq!(row["arrived_how"], "landed");
    assert_eq!(row["tip_commit"], json!(a1));

    let landed = w.home.events_of("landed");
    assert_eq!(landed.len(), 1, "{landed:#?}");
    assert_eq!(landed[0]["level"], "soft");
    assert_eq!(landed[0]["actor"], "kiki");
    let sent = wait_for("the soft notification", SOON, || {
        w.home
            .notifications()
            .into_iter()
            .find(|sent| sent["event"]["kind"] == "landed")
    });
    assert_eq!(sent["title"], "auth");
    assert_eq!(sent["sound"], false);
}

/// The row "Landed, with a child not yet moved: 2 hours. Not cleaned up".
/// The child moves onto trunk only at its own safe moment; after that,
/// the landed thread goes.
#[test]
fn a_child_not_yet_moved_holds_a_landed_thread_back() {
    let w = world();
    // Not a test of the quiet period: a folder counts as quiet at once.
    w.home.write_config("[update]\nquiet_period = \"0s\"\n");
    let auth = w.home.add_thread(&w.repo, &w.repo_id, "auth");
    let a1 = w.home.finish(&auth, "a.txt", "A1");
    // The owner made `tests` on A1, so it is no helper.
    let tests = w.home.add_child(&w.repo, &w.repo_id, "tests", &auth, &a1);
    w.home.finish(&tests, "t.txt", "T1");
    w.kk(&["ls"]).expect_ok();
    squash_onto_trunk(&w, &[("a.txt", "A1\n")]);
    w.kk(&["ls"]).expect_ok();
    assert_eq!(w.thread("auth")["arrived_how"], "landed");
    assert_eq!(w.thread("tests")["parent_id"], Value::Null);

    w.home.advance_clock(Duration::from_secs(2 * 3600));
    cleanups(&w);
    assert_still_there(&w, &auth, "arrived");
    let why = cleanup_waits(&w, "auth");
    assert!(why.contains("tests"), "{why}");
    let text = w.kk(&["status", "auth"]);
    assert!(text.stdout.contains("cleanup   waits:"), "{}", text.stdout);

    // `tests` moves onto trunk, and nothing holds `auth` back any more.
    w.home.drive(&["due", "tests"]).expect_ok();
    let trunk = w.home.commit(&w.repo, "main@origin");
    assert_eq!(w.thread("tests")["synced_base"], json!(trunk));
    cleanups(&w);
    assert_cleaned_up(&w, &auth);
    assert_eq!(w.thread("tests")["lifecycle"], "active");
    assert!(tests.workspace.is_dir());
    // The reason is gone with the wait.
    assert_eq!(w.home.meta(&format!("cleanup_waits.{}", auth.id)), None);
}

/// The row "Landed, with a new unsaved edit: Cleanup. Stops. `active`
/// again, with a notification".
#[test]
fn a_new_edit_stops_the_cleanup_and_the_thread_is_active_again() {
    let Landed { w, auth, at, .. } = landed();
    set_clock(&w, at + 61 * MINUTE);
    std::fs::write(auth.workspace.join("late.txt"), "written late\n").unwrap();
    cleanups(&w);

    assert_still_there(&w, &auth, "active");
    let row = w.thread("auth");
    assert_eq!(row["arrived_how"], Value::Null);
    assert_eq!(read(&auth.workspace.join("late.txt")), "written late\n");
    assert_eq!(read(&auth.workspace.join(".env")), "SECRET=1\n");
    let late = w.home.events_of("cleanup_late_edit");
    assert_eq!(late.len(), 1, "{late:#?}");
    assert_eq!(late[0]["level"], "loud");
    assert!(w.home.events_of("landed").is_empty());
    // An active thread is never cleaned up by itself.
    set_clock(&w, at + 300 * MINUTE);
    cleanups(&w);
    assert_still_there(&w, &auth, "active");
}

/// The row "`tests` has an unsaved file: 2 MiB, new, above jj's size
/// limit. Automatic cleanup is refused and names the file and the fix.
/// The folder is not moved."
#[test]
fn an_unsaved_file_refuses_automatic_cleanup_and_names_the_file_and_the_fix() {
    let Landed { w, auth, at, .. } = landed();
    set_clock(&w, at + 61 * MINUTE);
    std::fs::write(auth.workspace.join("big.bin"), vec![b'x'; 2 * 1024 * 1024]).unwrap();
    cleanups(&w);

    assert_still_there(&w, &auth, "arrived");
    assert!(auth.workspace.join("big.bin").is_file());
    let why = cleanup_waits(&w, "auth");
    assert!(why.contains("big.bin"), "{why}");
    assert!(why.contains(".gitignore"), "{why}");
    assert!(why.contains("snapshot.max-new-file-size"), "{why}");
    let text = w.kk(&["status", "auth"]);
    assert!(text.stdout.contains("big.bin"), "{}", text.stdout);
    // Asking again records nothing new.
    let events = w.home.events_of("cleanup_waits").len();
    cleanups(&w);
    assert_eq!(w.home.events_of("cleanup_waits").len(), events);

    // Once the file is moved out, the cleanup goes on.
    std::fs::remove_file(auth.workspace.join("big.bin")).unwrap();
    cleanups(&w);
    assert_cleaned_up(&w, &auth);
    assert_eq!(cleanup_waits(&w, "auth"), "");
}

/// "A new turn starts the hour again", and kiki never cuts off a turn.
#[test]
fn a_new_turn_starts_the_hour_again() {
    let Landed { w, auth, at, .. } = landed();
    let agent = w.home.live_agent(&auth, "claude-code");
    set_clock(&w, at + 30 * MINUTE);
    w.home
        .agent_hook(&agent, "UserPromptSubmit", json!({"prompt": "look again"}))
        .expect_ok();

    // In a turn: nothing ends it.
    set_clock(&w, at + 61 * MINUTE);
    cleanups(&w);
    assert_still_there(&w, &auth, "arrived");

    set_clock(&w, at + 70 * MINUTE);
    w.home
        .agent_hook(
            &agent,
            "Stop",
            json!({"last_assistant_message": "Nothing to do."}),
        )
        .expect_ok();
    set_clock(&w, at + 129 * MINUTE);
    cleanups(&w);
    assert_still_there(&w, &auth, "arrived");

    set_clock(&w, at + 131 * MINUTE);
    cleanups(&w);
    assert_cleaned_up(&w, &auth);
    assert!(w.live_sessions("auth").is_empty());
}

/// The row "Helper with no changes, parent closed: Catch-up. Cleaned up",
/// and "Made by the owner, with nothing to land: never".
#[test]
fn a_helper_with_no_changes_goes_once_its_parent_closes_and_the_owners_child_stays() {
    let w = world();
    let auth = w.home.add_thread(&w.repo, &w.repo_id, "auth");
    let base = w.home.commit(&w.repo, "main");
    let helper = w
        .home
        .add_child(&w.repo, &w.repo_id, "helper", &auth, &base);
    made_by(&w, &helper, &auth);
    let mine = w.home.add_child(&w.repo, &w.repo_id, "mine", &auth, &base);
    w.kk(&["ls"]).expect_ok();

    // While the parent is open, the helper stays.
    cleanups(&w);
    assert_still_there(&w, &helper, "active");

    w.kk(&["close", "auth"]).expect_ok();
    assert_eq!(w.thread("auth")["lifecycle"], "closed");
    cleanups(&w);
    assert_cleaned_up(&w, &helper);
    let closed = w.home.events_of("thread_closed");
    let how: Vec<Value> = closed.iter().map(|e| detail(e)["how"].clone()).collect();
    assert_eq!(how, vec![json!("no_changes"), json!("no_changes")]);
    // No `landed` event: nothing landed.
    assert!(w.home.events_of("landed").is_empty());

    w.home.advance_clock(Duration::from_secs(30 * 86_400));
    cleanups(&w);
    assert_still_there(&w, &mine, "active");
}

/// A helper with no changes whose parent landed goes at once, and does
/// not hold its landed parent back.
#[test]
fn a_helper_with_no_changes_goes_once_its_parent_lands() {
    let w = world();
    let auth = w.home.add_thread(&w.repo, &w.repo_id, "auth");
    let a1 = w.home.finish(&auth, "a.txt", "A1");
    let helper = w.home.add_child(&w.repo, &w.repo_id, "helper", &auth, &a1);
    made_by(&w, &helper, &auth);
    w.kk(&["ls"]).expect_ok();
    squash_onto_trunk(&w, &[("a.txt", "A1\n")]);
    w.kk(&["ls"]).expect_ok();
    assert_eq!(w.thread("auth")["arrived_how"], "landed");

    cleanups(&w);
    assert_cleaned_up(&w, &helper);
    assert_still_there(&w, &auth, "arrived");

    w.home.advance_clock(Duration::from_secs(61 * 60));
    cleanups(&w);
    assert_cleaned_up(&w, &auth);
}

/// The fallback "Landing detection reports a false landing: automatic
/// cleanup stays off" (`15-build-sequencing.md`). Kiki sees a landing it
/// detected leave trunk, so it stops cleaning up detected landings. A
/// landing that the owner declares is still cleaned up.
#[test]
fn a_landing_that_leaves_trunk_turns_automatic_cleanup_of_detected_landings_off() {
    let Landed { w, auth, at, .. } = landed();
    // Trunk goes back to before the squash, so the landing was false.
    w.home.jj(
        &w.repo,
        &[
            "bookmark",
            "set",
            "main",
            "-r",
            "main-",
            "--allow-backwards",
        ],
    );
    w.home.jj(&w.repo, &["git", "push", "--bookmark", "main"]);
    let api = w.home.add_thread(&w.repo, &w.repo_id, "api");
    let db = w.home.add_thread(&w.repo, &w.repo_id, "db");
    w.home.finish(&api, "api.txt", "API");
    w.home.finish(&db, "db.txt", "DB");
    w.kk(&["ls"]).expect_ok();

    set_clock(&w, at + 61 * MINUTE);
    cleanups(&w);
    assert_still_there(&w, &auth, "arrived");
    let false_landing = w.home.events_of("false_landing");
    assert_eq!(false_landing.len(), 1, "{false_landing:#?}");
    assert_eq!(false_landing[0]["level"], "loud");
    assert!(w.home.meta("cleanup.false_landing").is_some());
    let why = cleanup_waits(&w, "auth");
    assert!(why.contains("no longer on trunk"), "{why}");

    // `api` lands by detection: it is not cleaned up by itself.
    squash_onto_trunk(&w, &[("api.txt", "API\n")]);
    w.kk(&["ls"]).expect_ok();
    assert_eq!(w.thread("api")["arrived_how"], "landed");
    // The owner says `db` landed: that one is still cleaned up.
    w.kk(&["landed", "db"]).expect_ok();
    w.home.advance_clock(Duration::from_secs(61 * 60));
    cleanups(&w);
    assert_still_there(&w, &api, "arrived");
    assert!(cleanup_waits(&w, "api").contains("off"));
    assert_cleaned_up(&w, &db);
    assert_eq!(w.home.events_of("false_landing").len(), 1);
}

/// Marks `helper` as made by `parent`'s agent, which makes it a helper.
fn made_by(w: &World, helper: &Thread, parent: &Thread) {
    w.home.write_db(|tx| {
        tx.execute(
            "UPDATE threads SET created_by = ?1 WHERE thread_id = ?2",
            [&parent.id, &helper.id],
        )
        .unwrap();
    });
}

/// Crash tests for an automatic cleanup: `kk-test drive cleanups` is
/// killed at a stop point, and `kk ls` catches up. Before the forget it
/// is undone, and the thread is `arrived` again, so the next pass cleans
/// it up. From the forget on, catch-up finishes it, `landed` event and all.
fn crashed_at(point: &str) {
    let Landed { w, auth, at, .. } = landed();
    set_clock(&w, at + 61 * MINUTE);
    w.home.stop_at(point);
    let run = w.home.drive(&["cleanups"]);
    assert_eq!(run.signal, Some(libc::SIGKILL), "{point}: {run:?}");
    std::fs::remove_file(w.home.layout().stop_at()).ok();
    assert_eq!(w.thread("auth")["lifecycle"], "closing", "{point}");

    w.kk(&["ls"]).expect_ok();
    // A second catch-up changes nothing.
    let settled = |w: &World| {
        json!({
            "threads": w.home.rows("SELECT thread_id, lifecycle, arrived_how FROM threads"),
            "operations": w.home.rows("SELECT operation_id, state FROM operations"),
            "trash": w.trash(),
            "events": w.home.events().len(),
            "workspaces": w.workspaces(),
        })
    };
    let before = settled(&w);
    w.kk(&["ls"]).expect_ok();
    assert_eq!(settled(&w), before, "{point}");
    let finished = point.starts_with("cleanup.forget_workspace")
        || point.starts_with("cleanup.rename_to_trash")
        || point.starts_with("cleanup.delete_bookmark")
        || point.starts_with("cleanup.finish");
    if finished {
        assert_cleaned_up(&w, &auth);
    } else {
        assert_still_there(&w, &auth, "arrived");
        assert_eq!(w.thread("auth")["arrived_how"], "landed", "{point}");
        assert_eq!(read(&auth.workspace.join(".env")), "SECRET=1\n", "{point}");
        cleanups(&w);
        assert_cleaned_up(&w, &auth);
    }
    assert_eq!(w.home.events_of("landed").len(), 1, "{point}");
}

// One test per stop point, so they run in parallel.

#[test]
fn a_crash_after_ending_terminals_leaves_the_landed_thread_for_the_next_pass() {
    crashed_at("cleanup.end_terminals:after");
}

#[test]
fn a_crash_after_recording_the_folder_leaves_the_landed_thread_for_the_next_pass() {
    crashed_at("cleanup.record_folder:after");
}

#[test]
fn a_crash_after_the_rename_is_finished_by_catch_up() {
    crashed_at("cleanup.rename_to_trash:after");
}

#[test]
fn a_crash_before_the_finish_is_finished_by_catch_up() {
    crashed_at("cleanup.finish:before");
}

/// The points the crash tests use are real stop points of a cleanup.
#[test]
fn the_crash_points_are_cleanups_own() {
    let points = kiki::operations::forward_stop_points(&CLEANUP);
    for point in [
        "cleanup.end_terminals:after",
        "cleanup.record_folder:after",
        "cleanup.rename_to_trash:after",
        "cleanup.finish:before",
    ] {
        assert!(points.contains(&point.to_string()), "{point}");
    }
}
