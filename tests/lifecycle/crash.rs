//! Crash tests: `kk` is killed at each stop point of close's cleanup, a
//! trash restore, a reopen, a restart, and a repair. Then a plain `kk ls`
//! must finish or undo the work, and a second `kk ls` must change nothing,
//! as `docs/reference/book/14-testing.md#crash-tests` asks. Each stop
//! point has its own test, so they run in parallel, and one more test
//! checks that the lists match kiki's own.

use std::path::{Path, PathBuf};
use std::time::Duration;

use kiki::cleanup::CLEANUP;
use kiki::cleanup::restore::RESTORE;
use kiki::operations::{OperationKind, forward_stop_points, undo_stop_points};
use kiki::thread::reopen::REOPEN;
use kiki::thread::repair::REPAIR;
use kiki::thread::restart::RESTART;
use serde_json::json;

use super::support::wait_for;
use super::{SOON, World, read, world};

/// A thread `login` with no agent, a bookmark, and an ignored `.env`.
/// It is faster than `kk new`, and the steps that end an agent are tested
/// with a real one in `close.rs`.
fn quiet_thread(w: &World) -> PathBuf {
    let made = w.home.add_thread(&w.repo, &w.repo_id, "login");
    let commit = w.home.jj(
        &w.repo,
        &["log", "--no-graph", "-r", "main", "-T", "commit_id"],
    );
    w.home
        .jj(&w.repo, &["bookmark", "create", "login", "-r", &commit]);
    w.home.write_db(|tx| {
        tx.execute(
            "UPDATE threads SET bookmark = 'login', bookmark_commit = ?1 WHERE thread_id = ?2",
            [&commit, &made.id],
        )
        .unwrap();
    });
    std::fs::write(made.workspace.join(".env"), "SECRET=1\n").unwrap();
    made.workspace
}

/// Runs `args` in the repo and checks that `kk` killed itself at `point`.
fn killed_at(w: &World, point: &str, args: &[&str]) {
    w.home.stop_at(point);
    let run = w.kk(args);
    assert_eq!(run.signal, Some(libc::SIGKILL), "{point}: {run:?}");
    std::fs::remove_file(w.home.layout().stop_at()).ok();
}

fn assert_closed(w: &World, folder: &Path, point: &str) {
    let row = w.thread("login");
    assert_eq!(row["lifecycle"], "closed", "{point}");
    assert!(!folder.exists(), "{point}");
    let trash = w.trash();
    assert_eq!(trash.len(), 1, "{point}: {trash:?}");
    assert_eq!(trash[0]["state"], "held", "{point}");
    let moved = PathBuf::from(trash[0]["trash_path"].as_str().unwrap());
    assert_eq!(read(&moved.join(".env")), "SECRET=1\n", "{point}");
    assert!(
        !w.workspaces().contains(&"app-kiki-login".to_string()),
        "{point}"
    );
    assert!(!w.bookmarks().contains("login "), "{point}");
    assert_eq!(w.home.events_of("thread_closed").len(), 1, "{point}");
}

fn assert_still_active(w: &World, folder: &Path, point: &str) {
    assert_eq!(w.thread("login")["lifecycle"], "active", "{point}");
    assert_eq!(read(&folder.join(".env")), "SECRET=1\n", "{point}");
    assert!(
        w.workspaces().contains(&"app-kiki-login".to_string()),
        "{point}"
    );
    assert!(w.bookmarks().contains("login "), "{point}");
    assert!(w.trash().is_empty(), "{point}: {:?}", w.trash());
}

/// What a second catch-up could change: the rows kiki keeps, its events,
/// jj's operations, and the workspaces and bookmarks.
fn snapshot(w: &World) -> serde_json::Value {
    json!({
        "threads": w.home.rows(
            "SELECT thread_id, lifecycle, workspace_path, bookmark, bookmark_commit FROM threads
             ORDER BY thread_id"
        ),
        "operations": w.home.rows("SELECT operation_id, state FROM operations ORDER BY operation_id"),
        "steps": w.home.rows("SELECT * FROM operation_steps ORDER BY operation_id, position"),
        "trash": w.home.rows("SELECT entry_id, state, late_edit FROM trash ORDER BY entry_id"),
        "sessions": w.home.rows("SELECT session_id, state, pid FROM sessions ORDER BY session_id"),
        "events": w.home.events().len(),
        "op_heads": w.home.op_heads(&w.repo),
        "workspaces": w.workspaces(),
        "bookmarks": w.bookmarks(),
    })
}

/// Step 2 of a crash test, when the cut-short operation left a harness
/// running: `kk ls` catches up. That harness's hooks catch up for their
/// thread too, and one of them may hold the thread's lock, so `kk ls`
/// skips it and says so. Then the test runs `kk ls` again, as a person
/// would.
fn catch_up_until_settled(w: &World, point: &str) {
    wait_for(&format!("{point}: the operation to settle"), SOON, || {
        w.kk(&["ls"]).expect_ok();
        w.home
            .rows("SELECT 1 FROM operations WHERE state IN ('running','undoing')")
            .is_empty()
            .then_some(())
    });
}

/// Step 4 of a crash test: the same command again changes nothing.
fn again_changes_nothing(w: &World, point: &str) {
    let before = snapshot(w);
    w.kk(&["ls"]).expect_ok();
    assert_eq!(
        snapshot(w),
        before,
        "{point}: a second catch-up changed something"
    );
}

/// A crash in a close before the forget: the next catch-up undoes it.
fn close_undone(point: &str) {
    let w = world();
    let folder = quiet_thread(&w);
    killed_at(&w, point, &["close", "login"]);
    assert_eq!(w.thread("login")["lifecycle"], "closing", "{point}");
    w.kk(&["ls"]).expect_ok();
    assert_still_active(&w, &folder, point);
    again_changes_nothing(&w, point);
    // And a new close works.
    w.kk(&["close", "login"]).expect_ok();
    assert_closed(&w, &folder, point);
}

/// A crash in a close from the forget on: the next catch-up finishes it.
fn close_finished(point: &str) {
    let w = world();
    let folder = quiet_thread(&w);
    killed_at(&w, point, &["close", "login"]);
    w.kk(&["ls"]).expect_ok();
    assert_closed(&w, &folder, point);
    again_changes_nothing(&w, point);
}

/// A crash while a cut-short close is undone.
fn close_while_undoing(point: &str) {
    let w = world();
    let folder = quiet_thread(&w);
    killed_at(&w, "cleanup.record_folder:after", &["close", "login"]);
    killed_at(&w, point, &["ls"]);
    w.kk(&["ls"]).expect_ok();
    assert_still_active(&w, &folder, point);
    again_changes_nothing(&w, point);
}

/// A crash in `kk trash restore`. Before the rename begins, the next
/// catch-up undoes it, and the entry stays in the trash. From then on,
/// it finishes. Either way the folder is whole in one place.
fn restore_settled(point: &str) {
    let w = world();
    let folder = quiet_thread(&w);
    w.kk(&["close", "login"]).expect_ok();
    let id = w.trash()[0]["entry_id"].as_str().unwrap().to_string();
    let moved = PathBuf::from(w.trash()[0]["trash_path"].as_str().unwrap());
    killed_at(&w, point, &["trash", "restore", &id]);
    w.kk(&["ls"]).expect_ok();
    if point.starts_with("trash_restore.claim") {
        assert_eq!(read(&moved.join(".env")), "SECRET=1\n", "{point}");
        assert!(!folder.exists(), "{point}");
        assert_eq!(w.trash()[0]["state"], "held", "{point}");
    } else {
        assert_eq!(read(&folder.join(".env")), "SECRET=1\n", "{point}");
        assert!(!moved.exists(), "{point}");
        assert_eq!(w.trash()[0]["state"], "restored", "{point}");
    }
    // The thread's row remains either way.
    assert_eq!(w.home.rows("SELECT * FROM threads").len(), 1, "{point}");
    again_changes_nothing(&w, point);
}

/// A closed thread `login` made with `kk new`, so it has a conversation.
fn closed_with_agent(w: &World) -> PathBuf {
    w.new_thread("login");
    w.write("login", ".env", "SECRET=1\n");
    w.kk(&["close", "login"]).expect_ok();
    w.folder("login")
}

/// A crash in `kk reopen` before the step that waits for the report has
/// ended: once its 60 seconds pass, catch-up undoes it, and the thread is
/// closed again, as with creating a thread.
fn reopen_undone(point: &str) {
    let w = world();
    let folder = closed_with_agent(&w);
    w.home
        .harness_script("default", json!({ "session_start": false }));
    killed_at(&w, point, &["reopen", "login"]);
    w.home.advance_clock(Duration::from_secs(61));
    catch_up_until_settled(&w, point);
    assert_eq!(w.thread("login")["lifecycle"], "closed", "{point}");
    assert!(!folder.exists(), "{point}");
    assert!(
        !w.workspaces().contains(&"app-kiki-login".to_string()),
        "{point}"
    );
    assert!(w.live_sessions("login").is_empty(), "{point}");
    again_changes_nothing(&w, point);
}

/// A crash in `kk reopen` after the report: catch-up finishes it.
fn reopen_finished(point: &str) {
    let w = world();
    let folder = closed_with_agent(&w);
    killed_at(&w, point, &["reopen", "login"]);
    wait_for_report(&w, 2);
    w.home.advance_clock(Duration::from_secs(61));
    catch_up_until_settled(&w, point);
    assert_eq!(w.thread("login")["lifecycle"], "active", "{point}");
    assert_eq!(read(&folder.join(".env")), "SECRET=1\n", "{point}");
    assert_eq!(w.live_sessions("login").len(), 1, "{point}");
    again_changes_nothing(&w, point);
}

/// A crash in `kk restart`: once its 60 seconds pass, catch-up finishes
/// or undoes it. Either way there is at most one harness, on the same
/// conversation.
fn restart_settled(point: &str) {
    let w = world();
    w.new_thread("login");
    let conversation = w.live_sessions("login")[0]["harness_session_id"].clone();
    // As with creating, a crash before the report is undone once the 60
    // seconds pass, even if the agent reports later.
    let reported = matches!(
        point,
        "restart.session_started:after" | "restart.finish:before"
    );
    if !reported {
        w.home
            .harness_script("default", json!({ "session_start": false }));
    }
    killed_at(&w, point, &["restart", "login"]);
    if reported {
        wait_for_report(&w, 2);
    }
    w.home.advance_clock(Duration::from_secs(61));
    catch_up_until_settled(&w, point);
    let live = w.live_sessions("login");
    assert!(live.len() <= 1, "{point}: {live:?}");
    if reported {
        assert_eq!(live.len(), 1, "{point}");
        assert_eq!(live[0]["harness_session_id"], conversation, "{point}");
    }
    let state = w
        .home
        .rows("SELECT state FROM operations WHERE kind = 'restart'");
    assert!(
        state[0]["state"] == "done" || state[0]["state"] == "undone",
        "{point}: {state:?}"
    );
    again_changes_nothing(&w, point);
}

/// A crash while `kk repair --choose recreate` makes a missing folder
/// again. Before the change begins, the next catch-up undoes it, and the
/// folder is still missing for the next repair. From then on, it
/// finishes.
fn repair_settled(point: &str) {
    let w = world();
    let folder = quiet_thread(&w);
    std::fs::remove_dir_all(&folder).unwrap();
    killed_at(&w, point, &["repair", "login", "--choose", "recreate"]);
    w.kk(&["ls"]).expect_ok();
    let state = w
        .home
        .rows("SELECT state FROM operations WHERE kind = 'repair'");
    if point.starts_with("repair.save") || point.starts_with("repair.check_still_true") {
        assert_eq!(state[0]["state"], "undone", "{point}");
        assert!(!folder.exists(), "{point}");
        w.kk(&["repair", "login", "--choose", "recreate"])
            .expect_ok();
    } else {
        assert_eq!(state[0]["state"], "done", "{point}");
    }
    assert!(folder.join("README.md").is_file(), "{point}");
    assert!(
        w.workspaces().contains(&"app-kiki-login".to_string()),
        "{point}"
    );
    again_changes_nothing(&w, point);
}

/// Waits until `n` harness runs have reported in, so that moving the
/// clock cannot expire the newest one first.
fn wait_for_report(w: &World, n: usize) {
    wait_for("the new harness to report in", SOON, || {
        let reported = w
            .home
            .rows("SELECT * FROM sessions WHERE harness_session_id IS NOT NULL");
        (reported.len() >= n).then_some(())
    });
}

/// One test per stop point.
macro_rules! crash_tests {
    ($list:ident, $check:ident, { $($name:ident => $point:literal,)* }) => {
        const $list: &[&str] = &[$($point),*];
        $(
            #[test]
            fn $name() {
                $check($point);
            }
        )*
    };
}

crash_tests!(CLOSE_UNDONE, close_undone, {
    close_before_ending_terminals => "cleanup.end_terminals:before",
    close_after_ending_terminals => "cleanup.end_terminals:after",
    close_before_the_snapshot => "cleanup.snapshot:before",
    close_after_the_snapshot => "cleanup.snapshot:after",
    close_before_the_record => "cleanup.record_folder:before",
    close_after_the_record => "cleanup.record_folder:after",
});

crash_tests!(CLOSE_FINISHED, close_finished, {
    close_before_the_forget => "cleanup.forget_workspace:before",
    close_after_the_forget => "cleanup.forget_workspace:after",
    close_before_the_rename => "cleanup.rename_to_trash:before",
    close_after_the_rename => "cleanup.rename_to_trash:after",
    close_before_deleting_the_bookmark => "cleanup.delete_bookmark:before",
    close_after_deleting_the_bookmark => "cleanup.delete_bookmark:after",
    close_before_the_finish => "cleanup.finish:before",
});

crash_tests!(CLOSE_UNDOING, close_while_undoing, {
    undoing_before_the_record => "cleanup.record_folder.undo:before",
    undoing_after_the_record => "cleanup.record_folder.undo:after",
    undoing_before_the_snapshot => "cleanup.snapshot.undo:before",
    undoing_after_the_snapshot => "cleanup.snapshot.undo:after",
    undoing_before_ending_terminals => "cleanup.end_terminals.undo:before",
    undoing_after_ending_terminals => "cleanup.end_terminals.undo:after",
    undoing_before_the_save => "cleanup.undone:before",
});

crash_tests!(RESTORE_SETTLED, restore_settled, {
    restore_before_the_claim => "trash_restore.claim:before",
    restore_after_the_claim => "trash_restore.claim:after",
    restore_before_the_rename => "trash_restore.rename_back:before",
    restore_after_the_rename => "trash_restore.rename_back:after",
    restore_before_the_finish => "trash_restore.finish:before",
});

crash_tests!(REOPEN_UNDONE, reopen_undone, {
    reopen_before_the_workspace => "reopen.add_workspace:before",
    reopen_after_the_workspace => "reopen.add_workspace:after",
    reopen_before_the_bookmark => "reopen.create_bookmark:before",
    reopen_after_the_bookmark => "reopen.create_bookmark:after",
    reopen_before_copying => "reopen.copy_ignored:before",
    reopen_after_copying => "reopen.copy_ignored:after",
    reopen_before_the_agent => "reopen.start_agent:before",
    reopen_after_the_agent => "reopen.start_agent:after",
    reopen_while_waiting => "reopen.session_started:before",
});

crash_tests!(REOPEN_FINISHED, reopen_finished, {
    reopen_after_the_report => "reopen.session_started:after",
    reopen_before_the_finish => "reopen.finish:before",
});

crash_tests!(RESTART_SETTLED, restart_settled, {
    restart_before_ending => "restart.end_old_agent:before",
    restart_after_ending => "restart.end_old_agent:after",
    restart_before_starting => "restart.start_agent:before",
    restart_after_starting => "restart.start_agent:after",
    restart_while_waiting => "restart.session_started:before",
    restart_after_the_report => "restart.session_started:after",
    restart_before_the_finish => "restart.finish:before",
});

crash_tests!(REPAIR_SETTLED, repair_settled, {
    repair_before_saving => "repair.save:before",
    repair_after_saving => "repair.save:after",
    repair_before_looking_again => "repair.check_still_true:before",
    repair_after_looking_again => "repair.check_still_true:after",
    repair_before_applying => "repair.apply:before",
    repair_after_applying => "repair.apply:after",
    repair_before_proving => "repair.prove:before",
    repair_after_proving => "repair.prove:after",
    repair_before_the_finish => "repair.finish:before",
});

/// The testing chapter: "The test reads kiki's own list of steps, so none
/// is left out." Undo points of steps after an operation's point are not
/// listed: those steps are never undone.
#[test]
fn every_reachable_stop_point_has_a_crash_test() {
    let check = |kind: &dyn OperationKind, tested: Vec<&str>, undo_steps: &[&str]| {
        let mut expected = forward_stop_points(kind);
        expected.extend(undo_stop_points(kind).into_iter().filter(|point| {
            point.ends_with(".undone:before")
                || undo_steps
                    .iter()
                    .any(|step| point.starts_with(&format!("{}.{step}.undo", kind.name())))
        }));
        let mut tested: Vec<String> = tested.into_iter().map(str::to_string).collect();
        expected.sort();
        tested.sort();
        assert_eq!(tested, expected, "{}", kind.name());
    };
    check(
        &CLEANUP,
        [CLOSE_UNDONE, CLOSE_FINISHED, CLOSE_UNDOING].concat(),
        &["end_terminals", "snapshot", "record_folder"],
    );
    // A reopen and a restart are undone when their agent never reports
    // in, so every undo point of theirs is tested too.
    check(
        &REOPEN,
        [REOPEN_UNDONE, REOPEN_FINISHED, REOPEN_UNDOING].concat(),
        REOPEN.steps(),
    );
    check(
        &RESTART,
        [RESTART_SETTLED, RESTART_UNDOING].concat(),
        RESTART.steps(),
    );
    // A restore is undone only when a step fails, which a crash does not
    // cause. A repair is undone after a crash before its change begins;
    // `tests/recovery.rs` tests its undo points. Here, each forward point
    // is tested.
    for (kind, tested) in [
        (&RESTORE as &dyn OperationKind, RESTORE_SETTLED.to_vec()),
        (&REPAIR, REPAIR_SETTLED.to_vec()),
    ] {
        let mut expected = forward_stop_points(kind);
        let mut tested: Vec<String> = tested.into_iter().map(str::to_string).collect();
        expected.sort();
        tested.sort();
        assert_eq!(tested, expected, "{}", kind.name());
    }
}

/// A crash while a reopen is undone after its agent never reported in:
/// the next catch-up finishes the undo, and the thread is closed again
/// with no folder and no agent.
fn reopen_while_undoing(point: &str) {
    let w = world();
    let folder = closed_with_agent(&w);
    w.home
        .harness_script("default", json!({ "session_start": false }));
    w.home.stop_at(point);
    let mut reopen = w.home.spawn_kk(&w.repo, &["reopen", "login"]);
    reopen.wait_for("the harness to start", || {
        (w.home.harness_starts().len() == 2).then_some(())
    });
    w.home.advance_clock(Duration::from_secs(61));
    let run = reopen.finish();
    // The reopen, or a hook of the new harness catching up for its own
    // thread, may reach the point first. Whoever does is killed there.
    let fired = w.home.layout().stop_at().with_extension("fired");
    assert!(
        run.signal == Some(libc::SIGKILL) || fired.exists(),
        "{point}: no kk reached it: {run:?}"
    );
    std::fs::remove_file(w.home.layout().stop_at()).ok();
    catch_up_until_settled(&w, point);
    assert_eq!(w.thread("login")["lifecycle"], "closed", "{point}");
    assert!(!folder.exists(), "{point}");
    assert!(
        !w.workspaces().contains(&"app-kiki-login".to_string()),
        "{point}"
    );
    assert!(w.live_sessions("login").is_empty(), "{point}");
    again_changes_nothing(&w, point);
}

/// A crash while a restart is undone after its new agent never reported
/// in: the next catch-up finishes the undo. The old agent was already
/// ended, so the thread is left with no harness, which shows `stopped`.
fn restart_while_undoing(point: &str) {
    let w = world();
    w.new_thread("login");
    w.home
        .harness_script("default", json!({ "session_start": false }));
    w.home.stop_at(point);
    let mut restart = w.home.spawn_kk(&w.repo, &["restart", "login"]);
    restart.wait_for("the new harness to start", || {
        (w.home.harness_starts().len() == 2).then_some(())
    });
    w.home.advance_clock(Duration::from_secs(61));
    let run = restart.finish();
    // The restart, or a hook of the new harness catching up for its own
    // thread, may reach the point first. Whoever does is killed there.
    let fired = w.home.layout().stop_at().with_extension("fired");
    assert!(
        run.signal == Some(libc::SIGKILL) || fired.exists(),
        "{point}: no kk reached it: {run:?}"
    );
    std::fs::remove_file(w.home.layout().stop_at()).ok();
    catch_up_until_settled(&w, point);
    assert!(w.live_sessions("login").is_empty(), "{point}");
    let state = w
        .home
        .rows("SELECT state FROM operations WHERE kind = 'restart'");
    assert_eq!(state[0]["state"], "undone", "{point}");
    let shown = w.kk(&["status", "login", "--json"]);
    shown.expect_ok();
    assert_eq!(
        shown.json()["agent"],
        "stopped",
        "{point}: {:?} {:?} {:?}",
        w.home
            .rows("SELECT attempt, state, end_reason, last_hook FROM sessions"),
        w.home
            .events()
            .iter()
            .map(|event| event["kind"].clone())
            .collect::<Vec<_>>(),
        w.home.harness_log()
    );
    again_changes_nothing(&w, point);
}

crash_tests!(REOPEN_UNDOING, reopen_while_undoing, {
    reopen_undoing_before_the_wait => "reopen.session_started.undo:before",
    reopen_undoing_after_the_wait => "reopen.session_started.undo:after",
    reopen_undoing_before_the_agent => "reopen.start_agent.undo:before",
    reopen_undoing_after_the_agent => "reopen.start_agent.undo:after",
    reopen_undoing_before_copying => "reopen.copy_ignored.undo:before",
    reopen_undoing_after_copying => "reopen.copy_ignored.undo:after",
    reopen_undoing_before_the_bookmark => "reopen.create_bookmark.undo:before",
    reopen_undoing_after_the_bookmark => "reopen.create_bookmark.undo:after",
    reopen_undoing_before_the_workspace => "reopen.add_workspace.undo:before",
    reopen_undoing_after_the_workspace => "reopen.add_workspace.undo:after",
    reopen_undoing_before_the_save => "reopen.undone:before",
});

crash_tests!(RESTART_UNDOING, restart_while_undoing, {
    restart_undoing_before_the_wait => "restart.session_started.undo:before",
    restart_undoing_after_the_wait => "restart.session_started.undo:after",
    restart_undoing_before_the_agent => "restart.start_agent.undo:before",
    restart_undoing_after_the_agent => "restart.start_agent.undo:after",
    restart_undoing_before_ending => "restart.end_old_agent.undo:before",
    restart_undoing_after_ending => "restart.end_old_agent.undo:after",
    restart_undoing_before_the_save => "restart.undone:before",
});

/// A hook catches up for its own thread, so an agent's next hook finishes
/// its thread's interrupted work even when nobody runs a command.
#[test]
fn a_hook_of_the_thread_finishes_its_interrupted_work() {
    let w = world();
    let folder = quiet_thread(&w);
    let point = "cleanup.forget_workspace:before";
    killed_at(&w, point, &["close", "login"]);
    assert_eq!(w.thread("login")["lifecycle"], "closing");

    // A hook of another thread leaves it alone.
    let run = w.home.hook(
        &w.repo,
        "Stop",
        &json!({}),
        &[("KIKI_THREAD", "someone-else")],
    );
    run.expect_ok();
    assert_eq!(w.thread("login")["lifecycle"], "closing");

    let run = w.home.hook(
        &w.repo,
        "Stop",
        &json!({}),
        &[("KIKI_THREAD", &w.id("login"))],
    );
    run.expect_ok();
    assert!(run.stdout.is_empty() && run.stderr.is_empty(), "{run:?}");
    assert_closed(&w, &folder, point);
}
