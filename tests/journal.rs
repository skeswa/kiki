//! End-to-end tests of the operations journal and the locks.
//!
//! Each test starts from a cleanup that a crash cut short: the database
//! and the repo are prepared as the dead `kk` left them. Then a plain
//! `kk ls` must finish or undo it, as
//! `docs/reference/book/02-invariants.md#one-recovery-path` asks. The crash
//! tests kill `kk` at every stop point that kiki itself lists, and check
//! that the next catch-up still gets it right
//! (`docs/reference/book/14-testing.md#crash-tests`).

use crate::support;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use kiki::cleanup::CLEANUP;
use kiki::operations::{self, forward_stop_points, undo_stop_points};
use serde_json::{Value, json};
use support::{Home, KK_TEST, wait_for};

/// A cleanup cut short, and where to look for its effects.
struct Cut {
    home: Home,
    repo: PathBuf,
    repo_id: String,
    thread_id: String,
    folder: PathBuf,
}

const WORKSPACE: &str = "app-kiki-auth";

/// Prepares thread `auth`, in `closing`, whose cleanup has done the steps
/// in `done`, and has begun `started` but not saved its result.
///
/// If the forget is done, jj has already forgotten the workspace, as the
/// real step would leave it.
fn cleanup_cut_short(done: &[&str], started: Option<&str>) -> Cut {
    let home = Home::new();
    let repo = home.repo("app");
    let repo_id = home.register(&repo);
    let folder = home.path().join(WORKSPACE);
    home.jj(
        &repo,
        &[
            "workspace",
            "add",
            "--name",
            WORKSPACE,
            "-r",
            "@",
            folder.to_str().unwrap(),
        ],
    );
    let commit = home.jj(
        &repo,
        &[
            "log",
            "--no-graph",
            "-r",
            &format!("{WORKSPACE}@"),
            "-T",
            "commit_id",
        ],
    );
    home.jj(&repo, &["bookmark", "create", "auth", "-r", &commit]);
    let trunk = home.jj(
        &repo,
        &["log", "--no-graph", "-r", "trunk()", "-T", "commit_id"],
    );

    let thread_id = kiki::store::new_id();
    let now = home.now_ms();
    home.write_db(|tx| {
        tx.execute(
            "INSERT INTO threads (thread_id, repo_id, slug, lifecycle, mode, permissions,
               harness, workspace_name, workspace_path, bookmark, bookmark_commit,
               synced_base, base_change, touched_at, created_at)
             VALUES (?1, ?2, 'auth', 'closing', 'autonomous', 'reviewed', 'claude-code',
               ?3, ?4, 'auth', ?5, ?6, ?6, ?7, ?7)",
            rusqlite::params![
                thread_id,
                repo_id,
                WORKSPACE,
                folder.to_str().unwrap(),
                commit,
                trunk,
                now
            ],
        )
        .unwrap();
        let trash = home.state_dir().join("trash");
        let plan = json!({
            "from": "active",
            "workspace_name": WORKSPACE,
            "workspace_path": folder,
            "bookmark": "auth",
            "bookmark_commit": commit,
            "entry_id": ENTRY,
            "trash_dir": trash,
            "trash_path": trash.join(WORKSPACE),
            "trash_days": 7,
        });
        let id =
            operations::begin(tx, &CLEANUP, &repo_id, &thread_id, "owner", &plan, now).unwrap();
        for step in done {
            tx.execute(
                "UPDATE operation_steps SET state = 'done', tries = 1, before = '{}', result = '{}'
                 WHERE operation_id = ?1 AND kind = ?2",
                [&id, *step],
            )
            .unwrap();
        }
        if let Some(step) = started {
            tx.execute(
                "UPDATE operation_steps SET state = 'started', tries = 1, before = '{}'
                 WHERE operation_id = ?1 AND kind = ?2",
                [&id, step],
            )
            .unwrap();
        }
        if done.contains(&"record_folder") {
            tx.execute(
                "INSERT INTO trash (entry_id, repo_id, thread_id, kind, original_path,
                   trash_path, file_record, state, created_at)
                 VALUES (?1, ?2, ?3, 'workspace', ?4, ?5, '{\"files\":{},\"ignored\":[]}',
                   'planned', ?6)",
                rusqlite::params![
                    ENTRY,
                    repo_id,
                    thread_id,
                    folder.to_str().unwrap(),
                    trash.join(WORKSPACE).to_str().unwrap(),
                    now
                ],
            )
            .unwrap();
        }
    });
    // The forget is done in jj, as the real step would leave it. It runs
    // while the folder is still in place.
    if done.contains(&"forget_workspace") {
        home.jj(&repo, &["workspace", "forget", WORKSPACE]);
    }
    Cut {
        home,
        repo,
        repo_id,
        thread_id,
        folder,
    }
}

/// Every step up to and including the forget, after which cleanup only
/// goes forward.
const THROUGH_FORGET: &[&str] = &[
    "end_terminals",
    "snapshot",
    "record_folder",
    "forget_workspace",
];

/// The trash entry that the cut-short cleanup planned.
const ENTRY: &str = "01a00000-0000-7000-8000-000000000001";

impl Cut {
    fn workspaces(&self) -> Vec<String> {
        self.home
            .jj(&self.repo, &["workspace", "list", "-T", r#"name ++ "\n""#])
            .lines()
            .map(str::to_string)
            .collect()
    }

    fn has_bookmark(&self) -> bool {
        !self
            .home
            .jj(
                &self.repo,
                &["bookmark", "list", "exact:auth", "-T", "name"],
            )
            .is_empty()
    }

    fn lifecycle(&self) -> Value {
        self.home.rows("SELECT lifecycle FROM threads")[0]["lifecycle"].clone()
    }

    fn operation(&self) -> Value {
        self.home.rows("SELECT state, error FROM operations")[0].clone()
    }

    fn step_states(&self) -> Vec<Value> {
        self.home
            .rows("SELECT state FROM operation_steps ORDER BY position")
            .into_iter()
            .map(|row| row["state"].clone())
            .collect()
    }

    fn event_kinds(&self) -> Vec<String> {
        self.home
            .events()
            .into_iter()
            .map(|event| event["kind"].as_str().unwrap().to_string())
            .collect()
    }

    /// Checks that the cleanup finished: the workspace is forgotten, the
    /// folder is held in the trash, the bookmark is gone, and the thread
    /// is `closed` once.
    fn assert_finished(&self) {
        assert_eq!(self.operation()["state"], "done");
        assert_eq!(self.lifecycle(), "closed");
        assert!(!self.workspaces().contains(&WORKSPACE.to_string()));
        assert!(!self.folder.exists());
        let held = self.home.rows("SELECT state, trash_path FROM trash");
        assert_eq!(held.len(), 1, "{held:?}");
        assert_eq!(held[0]["state"], "held");
        assert!(
            Path::new(held[0]["trash_path"].as_str().unwrap())
                .join("README.md")
                .is_file()
        );
        assert!(!self.has_bookmark());
        assert_eq!(self.step_states(), vec![json!("done"); 6]);
        let kinds = self.event_kinds();
        assert_eq!(
            kinds.iter().filter(|kind| *kind == "thread_closed").count(),
            1,
            "{kinds:?}"
        );
        assert_eq!(
            kinds
                .iter()
                .filter(|kind| *kind == "operation_done")
                .count(),
            1,
            "{kinds:?}"
        );
    }

    /// Checks that the cleanup was undone: the thread is `active` again,
    /// and its workspace, folder, and bookmark are all still there.
    fn assert_undone(&self) {
        assert_eq!(self.operation()["state"], "undone");
        assert_eq!(self.lifecycle(), "active");
        assert!(self.workspaces().contains(&WORKSPACE.to_string()));
        assert!(self.folder.join("README.md").is_file());
        assert!(self.has_bookmark());
        let states = self.step_states();
        assert_eq!(&states[..2], &[json!("undone"), json!("undone")]);
        assert_eq!(&states[2..], vec![json!("planned"); 4]);
        let kinds = self.event_kinds();
        assert_eq!(
            kinds
                .iter()
                .filter(|kind| *kind == "cleanup_stopped")
                .count(),
            1,
            "{kinds:?}"
        );
    }

    /// Runs `kk ls` once more and checks that nothing changes: no new
    /// event and no new jj operation.
    fn assert_nothing_more(&self) {
        let events = self.home.events().len();
        let heads = self.home.op_heads(&self.repo);
        self.home.kk(&["ls"]).expect_ok();
        assert_eq!(self.home.events().len(), events);
        assert_eq!(self.home.op_heads(&self.repo), heads);
    }
}

#[test]
fn catch_up_finishes_a_cleanup_cut_short_after_the_forget() {
    let cut = cleanup_cut_short(THROUGH_FORGET, None);
    let run = cut.home.kk(&["ls"]);
    run.expect_ok();
    assert!(run.stderr.is_empty(), "{}", run.stderr);
    cut.assert_finished();
    cut.assert_nothing_more();
}

#[test]
fn catch_up_undoes_a_cleanup_cut_short_before_the_forget() {
    let cut = cleanup_cut_short(&["end_terminals"], Some("snapshot"));
    let run = cut.home.kk(&["ls"]);
    run.expect_ok();
    assert!(run.stderr.is_empty(), "{}", run.stderr);
    cut.assert_undone();
    cut.assert_nothing_more();
}

/// Kills `kk` at `point` while it finishes or undoes the cut, then checks
/// that the next `kk ls` gets the same result as with no crash.
fn crash_at(point: &str, cut: Cut, check: fn(&Cut)) {
    cut.home.stop_at(point);
    let killed = cut.home.kk(&["ls"]);
    assert_eq!(
        killed.signal,
        Some(libc::SIGKILL),
        "kk did not stop at {point}: {killed:?}"
    );
    cut.home.kk(&["ls"]).expect_ok();
    check(&cut);
    cut.assert_nothing_more();
}

/// One test for each stop point, so the test runner runs them in
/// parallel and each stays within the 1-second budget.
macro_rules! crash_tests {
    ($list:ident, $check:expr, $seed:expr, { $($name:ident => $point:literal,)* }) => {
        const $list: &[&str] = &[$($point),*];
        $(
            #[test]
            fn $name() {
                crash_at($point, $seed, $check);
            }
        )*
    };
}

// A crash after the forget: every step that is left, and the final save.
crash_tests!(AFTER_FORGET, Cut::assert_finished, cleanup_cut_short(THROUGH_FORGET, None), {
    crash_before_the_rename => "cleanup.rename_to_trash:before",
    crash_after_the_rename => "cleanup.rename_to_trash:after",
    crash_before_deleting_the_bookmark => "cleanup.delete_bookmark:before",
    crash_after_deleting_the_bookmark => "cleanup.delete_bookmark:after",
    crash_before_saving_the_finish => "cleanup.finish:before",
});

// A crash while undoing a cleanup cut short before the forget.
crash_tests!(WHILE_UNDOING, Cut::assert_undone, cleanup_cut_short(&["end_terminals"], Some("snapshot")), {
    crash_before_undoing_the_snapshot => "cleanup.snapshot.undo:before",
    crash_after_undoing_the_snapshot => "cleanup.snapshot.undo:after",
    crash_before_undoing_the_end_of_terminals => "cleanup.end_terminals.undo:before",
    crash_after_undoing_the_end_of_terminals => "cleanup.end_terminals.undo:after",
    crash_before_saving_the_undo => "cleanup.undone:before",
});

#[test]
fn the_crash_tests_cover_every_stop_point_kiki_lists() {
    // The testing chapter: "The test reads kiki's own list of steps, so
    // none is left out." Here only the points a cut-short cleanup can reach
    // are listed; `tests/lifecycle` crashes a real `kk close` at the rest.
    let after_forget: Vec<String> = forward_stop_points(&CLEANUP)
        .into_iter()
        .filter(|point| {
            !THROUGH_FORGET
                .iter()
                .any(|step| point.starts_with(&format!("cleanup.{step}:")))
        })
        .collect();
    assert_eq!(after_forget, AFTER_FORGET);
    let mut undoing: Vec<String> = undo_stop_points(&CLEANUP)
        .into_iter()
        .filter(|point| {
            point.starts_with("cleanup.end_terminals.")
                || point.starts_with("cleanup.snapshot.")
                || point.starts_with("cleanup.undone")
        })
        .collect();
    let mut listed: Vec<&str> = WHILE_UNDOING.to_vec();
    undoing.sort();
    listed.sort();
    assert_eq!(undoing, listed);
}

#[test]
fn a_step_that_fails_three_times_is_stuck_and_raises_attention() {
    let cut = cleanup_cut_short(THROUGH_FORGET, None);
    for n in 0..3 {
        cut.home.jj_fault(
            &format!("forget-{n}"),
            json!({ "match": ["delete"], "action": "fail", "stderr": "disk on fire" }),
        );
    }
    for _ in 0..3 {
        let run = cut.home.kk(&["ls"]);
        // A failed step never fails the command that caught up.
        run.expect_ok();
        assert!(run.stderr.contains("disk on fire"), "{}", run.stderr);
    }
    let op = cut.operation();
    assert_eq!(op["state"], "stuck");
    assert!(
        op["error"].as_str().unwrap().contains("disk on fire"),
        "{op}"
    );
    let stuck: Vec<Value> = cut
        .home
        .events()
        .into_iter()
        .filter(|event| event["kind"] == "operation_stuck")
        .collect();
    assert_eq!(stuck.len(), 1);
    assert_eq!(stuck[0]["level"], "loud");
    assert_eq!(stuck[0]["thread_id"], json!(cut.thread_id));

    // Kiki stops trying: the bookmark stays, and nothing more happens
    // until a repair.
    cut.assert_nothing_more();
    assert!(cut.has_bookmark());
    assert_eq!(cut.lifecycle(), "closing");
}

#[test]
fn catch_up_skips_a_thread_whose_lock_another_kk_holds() {
    let cut = cleanup_cut_short(THROUGH_FORGET, None);
    let lock = cut
        .home
        .try_lock(&format!("thread-{}.lock", cut.thread_id))
        .expect("take the thread lock");

    let run = cut.home.kk(&["ls", "--json"]);
    run.expect_ok();
    // It ends while the lock is still held, so it did not wait for it,
    // and it leaves that thread's work alone. Its time is not checked: a
    // busy machine can make any run slow.
    assert!(run.stderr.contains("skipped thread"), "{}", run.stderr);
    assert_eq!(run.json()["repos"][0]["repo_id"], json!(cut.repo_id));
    assert_eq!(cut.operation()["state"], "running");
    assert_eq!(cut.lifecycle(), "closing");

    drop(lock);
    cut.home.kk(&["ls"]).expect_ok();
    cut.assert_finished();
}

#[test]
fn a_jj_command_keeps_the_locks_until_it_ends_even_if_kk_dies() {
    let cut = cleanup_cut_short(THROUGH_FORGET, None);
    let go = cut.home.path().join("go");
    cut.home.jj_fault(
        "hold",
        json!({ "match": ["delete"], "action": "wait", "until": go }),
    );
    let mut kk = cut
        .home
        .command(KK_TEST)
        .arg("ls")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let waiting = PathBuf::from(format!("{}.waiting", go.display()));
    wait_for(
        "jj to start deleting the bookmark",
        Duration::from_secs(10),
        || waiting.exists().then_some(()),
    );

    // `kk` dies while jj still runs. jj has its own copy of the lock
    // files, so both locks stay held.
    kk.kill().unwrap();
    kk.wait().unwrap();
    let thread_lock = format!("thread-{}.lock", cut.thread_id);
    let repo_lock = format!("repo-{}.lock", cut.repo_id);
    assert!(cut.home.try_lock(&thread_lock).is_none());
    assert!(cut.home.try_lock(&repo_lock).is_none());

    // When jj ends, the system frees them.
    std::fs::write(&go, "").unwrap();
    wait_for("jj to free the locks", Duration::from_secs(10), || {
        let free =
            cut.home.try_lock(&thread_lock).is_some() && cut.home.try_lock(&repo_lock).is_some();
        free.then_some(())
    });

    // The delete happened, but its result was never saved. The next
    // catch-up sees that and goes on.
    cut.home.kk(&["ls"]).expect_ok();
    cut.assert_finished();
    assert_lock_files_kept(cut.home.state_dir().join("locks").as_path());
}

/// Lock files are never deleted, or two callers could lock two files with
/// one name.
fn assert_lock_files_kept(dir: &Path) {
    let names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        names.iter().any(|name| name.starts_with("thread-")),
        "{names:?}"
    );
    assert!(
        names.iter().any(|name| name.starts_with("repo-")),
        "{names:?}"
    );
}
