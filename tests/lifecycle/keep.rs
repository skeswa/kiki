//! Keeping a thread that has children: `kk close tests --keep` moves
//! `docs` off `tests` onto the base of `tests` first, and `tests` is
//! `closing` until it has. The rows are "`tests` has the stopped child
//! `docs`" and the one after it in the "Closing and arriving" table, and
//! the `kk close --keep` crash row, of `docs/reference/book/14-testing.md`.
//! The rules are in `docs/reference/book/03-threads.md#closing-a-thread`.
//!
//! The threads have no harness, so `kk-test drive due docs` runs the
//! watcher's update step for `docs`, and `kk-test drive cleanups` its
//! cleanup step.

use kiki::operations::forward_stop_points;
use kiki::update::UPDATE;
use serde_json::{Value, json};

use super::support::Thread;
use super::{World, read, world};

/// `auth` on trunk with A1; its child `tests` with T1, which adds
/// `tests.txt`, and a bookmark; and the child of `tests`, `docs`, with D1
/// and an unfinished edit, `draft.txt`.
struct Stack {
    w: World,
    tests: Thread,
    docs: Thread,
    a1: String,
    t1: String,
}

fn stack() -> Stack {
    let w = world();
    w.home.write_config("[update]\nquiet_period = \"0s\"\n");
    let auth = w.home.add_thread(&w.repo, &w.repo_id, "auth");
    let a1 = w.home.finish(&auth, "auth.txt", "Add auth");
    let tests = w.home.add_child(&w.repo, &w.repo_id, "tests", &auth, &a1);
    w.home.add_bookmark(&w.repo, &tests);
    let t1 = w.home.finish(&tests, "tests.txt", "Add tests");
    let docs = w.home.add_child(&w.repo, &w.repo_id, "docs", &tests, &t1);
    w.home.finish(&docs, "docs.txt", "Add docs");
    std::fs::write(docs.workspace.join("draft.txt"), "half a page\n").unwrap();
    Stack {
        w,
        tests,
        docs,
        a1,
        t1,
    }
}

impl Stack {
    /// The commit `docs`'s own lowest revision sits on.
    fn docs_sits_on(&self) -> String {
        self.w.home.jj(
            &self.w.repo,
            &[
                "--ignore-working-copy",
                "log",
                "--no-graph",
                "-r",
                &format!("roots(::\"app-kiki-docs\"@ ~ ::{})-", self.t1),
                "-T",
                "commit_id",
            ],
        )
    }

    fn lifecycle(&self, slug: &str) -> Value {
        self.w.thread(slug)["lifecycle"].clone()
    }

    /// Asserts that every byte of `docs` is where it was.
    fn docs_bytes_exist(&self, at: &str) {
        let folder = &self.docs.workspace;
        assert_eq!(read(&folder.join("docs.txt")), "Add docs\n", "{at}");
        assert_eq!(read(&folder.join("draft.txt")), "half a page\n", "{at}");
        assert_eq!(read(&folder.join("auth.txt")), "Add auth\n", "{at}");
    }

    /// `tests` is `closing` for as long as `docs` is still its child.
    fn closing_while_docs_sits_on_tests(&self, point: &str) {
        if self.w.thread("docs")["parent_id"] == json!(self.tests.id) {
            assert_eq!(self.lifecycle("tests"), "closing", "{point}");
        } else {
            assert_eq!(self.docs_sits_on(), self.a1, "{point}");
        }
    }

    /// Moves `docs` at its moment, until its update is done.
    fn move_docs(&self) {
        let run = self.w.home.drive(&["due", "docs"]);
        run.expect_ok();
        assert_eq!(run.json()["state"], "done", "{}", run.stdout);
    }
}

#[test]
fn keeping_a_thread_moves_its_child_onto_its_base_and_then_cleans_up() {
    let s = stack();
    let run = s.w.kk(&["close", "tests", "--keep", "--json"]);
    run.expect_ok();
    let answer = run.json();
    assert_eq!(answer["lifecycle"], "closing", "{answer}");
    assert_eq!(answer["moving"], json!(["docs"]));
    assert_eq!(answer["moving_onto"], json!(s.a1));
    assert_eq!(s.lifecycle("tests"), "closing");
    // The trial copy is gone: only `docs`'s own D1 is above `tests`.
    assert_eq!(s.docs_sits_on(), s.t1);

    // `docs` gets an ordinary waiting update onto A1, and nothing moves
    // until its moment. `tests` waits for it.
    s.w.kk(&["ls"]).expect_ok();
    let updates = s.w.home.base_updates(&s.docs.id);
    assert_eq!(updates.last().unwrap()["state"], "waiting", "{updates:#?}");
    assert_eq!(updates.last().unwrap()["to_commit"], json!(s.a1));
    let run = s.w.kk(&["close", "tests", "--json"]);
    run.expect_ok();
    assert_eq!(run.json()["moving"], json!(["docs"]));
    s.w.home.drive(&["cleanups"]).expect_ok();
    assert_eq!(s.lifecycle("tests"), "closing");

    // At its moment `docs` moves, taking only its own revisions: the file
    // of T1 leaves its folder, and its own edits stay.
    s.move_docs();
    assert_eq!(s.docs_sits_on(), s.a1);
    s.docs_bytes_exist("after the move");
    assert!(!s.docs.workspace.join("tests.txt").exists());
    s.w.kk(&["ls"]).expect_ok();
    let auth = s.w.id("auth");
    assert_eq!(s.w.thread("docs")["parent_id"], json!(auth));
    assert_eq!(s.w.home.events_of("child_moved_off").len(), 1);

    // Now `tests` is cleaned up, and its bookmark stays on its work.
    s.w.home.drive(&["cleanups"]).expect_ok();
    assert_eq!(s.lifecycle("tests"), "closed");
    assert!(!s.tests.workspace.exists());
    assert!(
        s.w.bookmarks().contains(&format!("tests {}", s.t1)),
        "{}",
        s.w.bookmarks()
    );
    assert!(s.w.commit_exists(&s.t1));
    assert_eq!(s.lifecycle("docs"), "active");
}

#[test]
fn keeping_a_thread_whose_child_would_conflict_is_refused_naming_it() {
    let s = stack();
    // `docs` changes the file that T1 of `tests` added, so its revisions
    // cannot sit on A1 without a conflict.
    std::fs::write(s.docs.workspace.join("tests.txt"), "docs wrote this\n").unwrap();
    let ops = s.w.home.op_heads(&s.w.repo);
    let run = s.w.kk(&["close", "tests", "--keep", "--json"]);
    run.expect_code(4);
    let error = &run.json()["error"];
    assert_eq!(error["reason"], "child_conflict", "{error}");
    assert!(
        error["message"].as_str().unwrap().contains("docs"),
        "{error}"
    );
    assert!(
        error["message"].as_str().unwrap().contains("tests.txt"),
        "{error}"
    );
    assert_eq!(s.lifecycle("tests"), "active");
    // Nothing moved, and no trial copy is left.
    assert_ne!(s.w.home.op_heads(&s.w.repo), ops);
    assert_eq!(s.docs_sits_on(), s.t1);
    let copies = s.w.home.jj(
        &s.w.repo,
        &[
            "--ignore-working-copy",
            "log",
            "--no-graph",
            "-r",
            &format!("{}+ ~ ::\"app-kiki-tests\"@ ~ ::\"app-kiki-auth\"@", s.a1),
            "-T",
            "commit_id ++ \"\\n\"",
        ],
    );
    assert_eq!(copies.trim(), "", "a trial copy was left");
    assert!(s.w.home.events_of("children_moving").is_empty());
}

/// The trial passed, but `docs` changed before its real move, which then
/// conflicted: the close stops, `tests` is `active` again, and `docs`
/// keeps all its revisions, conflicted.
#[test]
fn a_real_move_that_conflicts_stops_the_close() {
    let s = stack();
    s.w.kk(&["close", "tests", "--keep"]).expect_ok();
    std::fs::write(s.docs.workspace.join("tests.txt"), "docs wrote this\n").unwrap();
    s.w.kk(&["ls"]).expect_ok();
    let run = s.w.home.drive(&["due", "docs"]);
    run.expect_ok();
    s.w.kk(&["ls"]).expect_ok();
    s.w.home.drive(&["cleanups"]).expect_ok();
    assert_eq!(s.lifecycle("tests"), "active");
    assert_eq!(s.w.thread("docs")["conflicted"], 1);
    let stopped = s.w.home.events_of("close_stopped");
    assert_eq!(stopped.len(), 1, "{stopped:#?}");
    assert_eq!(stopped[0]["level"], "loud");
    assert_eq!(read(&s.docs.workspace.join("draft.txt")), "half a page\n");
}

/// The owner's root thread with a child, closed with no flag: the plan
/// names the move, and a yes keeps it as `--keep` would.
#[test]
fn the_owners_close_of_a_root_thread_asks_and_then_moves_its_child() {
    let w = world();
    w.home.write_config("[update]\nquiet_period = \"0s\"\n");
    let trunk = w.home.commit(&w.repo, "main");
    let login = w.home.add_thread(&w.repo, &w.repo_id, "login");
    w.home.add_bookmark(&w.repo, &login);
    let l1 = w.home.finish(&login, "login.txt", "Add login");
    let page = w.home.add_child(&w.repo, &w.repo_id, "page", &login, &l1);
    w.home.finish(&page, "page.txt", "Add a page");

    let mut terminal = w.home.kk_at_terminal(&w.repo, &["close", "login"]);
    let screen = terminal.wait_for("Close it?");
    assert!(
        screen.contains(&format!("  move    page onto {}", &trunk[..8])),
        "{screen}"
    );
    terminal.type_line("y");
    let run = terminal.finish();
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stdout.contains("closing   login waits for page"),
        "{}",
        run.stdout
    );
    assert_eq!(w.thread("login")["lifecycle"], "closing");

    let moved = w.home.drive(&["due", "page"]);
    moved.expect_ok();
    w.home.drive(&["cleanups"]).expect_ok();
    assert_eq!(w.thread("login")["lifecycle"], "closed");
    // `page` is a root thread now, on trunk.
    assert_eq!(w.thread("page")["parent_id"], Value::Null);
    assert!(page.workspace.join("page.txt").is_file());
    assert!(!page.workspace.join("login.txt").exists());
}

/// The crash row for `kk close --keep`: `docs`'s update is killed at a
/// stop point. Catch-up finishes or undoes it, `tests` stays `closing`
/// until `docs` has moved, and every byte of `docs` exists. The update's
/// own crash tests cover every one of its stop points; these name the
/// ones on each side of the move, so each phase of the close is seen.
fn keep_crash(point: &str) {
    let s = stack();
    s.w.kk(&["close", "tests", "--keep"]).expect_ok();
    s.w.kk(&["ls"]).expect_ok();
    s.w.home.stop_at(point);
    let run = s.w.home.drive(&["due", "docs"]);
    assert_eq!(run.signal, Some(libc::SIGKILL), "{point}: {run:?}");
    std::fs::remove_file(s.w.home.layout().stop_at()).ok();

    // Catch-up finishes or undoes the update. Past its point, with no
    // harness, it may finish the move at once.
    s.w.kk(&["ls"]).expect_ok();
    s.closing_while_docs_sits_on_tests(point);
    s.w.home.drive(&["cleanups"]).expect_ok();
    s.closing_while_docs_sits_on_tests(point);
    s.docs_bytes_exist(point);
    // The next moment finishes the move, or makes it again.
    s.w.home.drive(&["due", "docs"]).expect_ok();
    s.w.kk(&["ls"]).expect_ok();
    assert_eq!(s.docs_sits_on(), s.a1, "{point}");
    s.docs_bytes_exist(point);
    s.w.home.drive(&["cleanups"]).expect_ok();
    assert_eq!(s.lifecycle("tests"), "closed", "{point}");
    s.docs_bytes_exist(point);
}

macro_rules! keep_crash_tests {
    ($($name:ident => $point:literal,)*) => {
        $(
            #[test]
            fn $name() {
                keep_crash($point);
            }
        )*

        #[test]
        fn the_keep_crash_tests_name_real_stop_points() {
            let points = forward_stop_points(&UPDATE);
            for point in [$($point),*] {
                assert!(points.iter().any(|p| p == point), "{point}");
            }
        }
    };
}

keep_crash_tests! {
    keep_killed_after_the_save => "update.save:after",
    keep_killed_after_the_rebase => "update.rebase:after",
    keep_killed_after_the_swap => "update.swap:after",
    keep_killed_before_the_update_finishes => "update.finish:before",
}
