//! Noticing that work landed on trunk, by jj alone, and `kk close --landed`. The
//! rows are in the "Landing" table of `docs/reference/book/14-testing.md`,
//! and the crash tests follow its "Crash tests" section.
//!
//! Each test builds a real jj history in a scratch repo: a squash merge, a
//! rebase merge, a plain merge, or an unrelated commit, pushed to the
//! test's own `origin` so that `main@origin` (trunk) moves as a fetch
//! would move it. Then a plain `kk ls` catches up, and the test checks
//! what a user could see: the thread's row, its arrivals, its waiting
//! updates, the events, and jj's history.
//!
//! The GitHub lookup tests push the thread's bookmark to `origin` and
//! write the fake `gh`'s pull requests. They check that `gh` was only
//! asked to read, and that kiki pushed nothing.

use crate::support;

use std::path::PathBuf;

use kiki::arrive::landing::LANDING_TEST;
use kiki::operations::{forward_stop_points, undo_stop_points};
use serde_json::{Value, json};
use support::{Home, Landed, Run, Thread};

/// A registered repo `app` with the root thread `auth`.
struct World {
    home: Home,
    repo: PathBuf,
    repo_id: String,
    auth: Thread,
}

fn world() -> World {
    let home = Home::new();
    let repo = std::fs::canonicalize(home.repo("app")).unwrap();
    let repo_id = home.register(&repo);
    let auth = home.add_thread(&repo, &repo_id, "auth");
    World {
        home,
        repo,
        repo_id,
        auth,
    }
}

/// The same, where `auth` has finished two revisions: A1 adds `a.txt`
/// and A2 adds `b.txt`, each holding its title and a newline. Returns
/// their commits, once catch-up has saved them.
fn two_revisions() -> (World, String, String) {
    let w = world();
    let a1 = w.home.finish(&w.auth, "a.txt", "A1");
    let a2 = w.home.finish(&w.auth, "b.txt", "A2");
    w.kk(&["ls"]).expect_ok();
    assert_eq!(w.row("auth")["tip_commit"], json!(a2));
    (w, a1, a2)
}

impl World {
    fn kk(&self, args: &[&str]) -> Run {
        self.home.kk_in(&self.repo, args)
    }

    fn row(&self, slug: &str) -> Value {
        self.home
            .rows(&format!(
                "SELECT * FROM threads WHERE slug = '{slug}' ORDER BY created_at DESC"
            ))
            .into_iter()
            .next()
            .unwrap_or_else(|| panic!("no thread {slug}"))
    }

    fn arrivals(&self, thread_id: &str) -> Vec<Value> {
        self.home.rows(&format!(
            "SELECT tip, state, landed_commit, landed_by, reason FROM arrivals
             WHERE thread_id = '{thread_id}' ORDER BY created_at, arrival_id"
        ))
    }

    /// Lands `commits` on trunk with one push ([`Home::land`]).
    fn land(&self, commits: &[Landed<'_>]) -> Vec<String> {
        self.home.land(&self.repo, commits)
    }

    fn push_main(&self, rev: &str) {
        self.home
            .jj(&self.repo, &["bookmark", "set", "main", "-r", rev]);
        self.home
            .jj(&self.repo, &["git", "push", "--bookmark", "main"]);
    }

    /// The landing tests in the journal.
    fn landing_tests(&self) -> Vec<Value> {
        self.home
            .rows("SELECT state, plan FROM operations WHERE kind = 'check'")
    }

    /// Checks that kiki left no temporary merge commit visible in jj.
    fn assert_no_test_commit(&self) {
        let left = self.home.jj(
            &self.repo,
            &[
                "log",
                "--no-graph",
                "-r",
                "description(substring:\"kiki landing test\")",
                "-T",
                "commit_id",
            ],
        );
        assert_eq!(left, "", "a temporary merge commit is still visible");
    }

    /// The parent of the revision below `@` in a thread's folder.
    fn parent_of_finished(&self, thread: &Thread) -> String {
        self.home.commit(&thread.workspace, "@--")
    }
}

/// The trunk commit now.
fn trunk(w: &World) -> String {
    w.home.commit(&w.repo, "main@origin")
}

fn assert_landed(w: &World, slug: &str, revision: &str, commit: &str, by: &str) {
    let row = w.row(slug);
    assert_eq!(row["lifecycle"], "arrived", "{row:#}");
    assert_eq!(row["arrived_how"], "landed", "{row:#}");
    let id = row["thread_id"].as_str().unwrap();
    let arrived: Vec<Value> = w
        .arrivals(id)
        .into_iter()
        .filter(|a| a["state"] == "arrived")
        .collect();
    let last = arrived.last().expect("an arrived arrival");
    assert_eq!(last["tip"], json!(revision));
    assert_eq!(last["landed_commit"], json!(commit));
    assert_eq!(last["landed_by"], json!(by));
    // Its work is on trunk, so nothing waits to move it there.
    assert!(
        w.home.base_updates(id).is_empty(),
        "{:?}",
        w.home.base_updates(id)
    );
}

#[test]
fn a_squash_of_two_revisions_lands_the_thread() {
    let (w, _a1, a2) = two_revisions();
    let files_before = std::fs::read_to_string(w.auth.workspace.join("a.txt")).unwrap();
    let heads_in_folder = w.home.commit(&w.auth.workspace, "@");
    let [s1]: [String; 1] = w
        .land(&[(
            "Add auth (#12)",
            &[("a.txt", Some("A1\n")), ("b.txt", Some("A2\n"))],
        )])
        .try_into()
        .unwrap();
    w.kk(&["ls"]).expect_ok();

    assert_landed(&w, "auth", &a2, &s1, "merge");
    let noticed = w.home.events_of("landing_noticed");
    assert_eq!(noticed.len(), 1, "{noticed:#?}");
    // One merge test was enough, made and abandoned in the journal.
    let tests = w.landing_tests();
    assert_eq!(tests.len(), 1, "{tests:#?}");
    assert_eq!(tests[0]["state"], "done");
    w.assert_no_test_commit();
    // No folder changed, and the landed revisions stay in jj.
    assert_eq!(
        std::fs::read_to_string(w.auth.workspace.join("a.txt")).unwrap(),
        files_before
    );
    assert_eq!(w.home.commit(&w.auth.workspace, "@"), heads_in_folder);
    assert_eq!(w.home.commit(&w.repo, &a2), a2);
    assert!(w.home.gh_calls().is_empty());
    // `kk ls` says so.
    let listed = w.kk(&["ls"]);
    listed.expect_ok();
    assert!(listed.stdout.contains("landed"), "{}", listed.stdout);
}

#[test]
fn an_unrelated_commit_lands_nothing_and_needs_no_merge_test() {
    let (w, _a1, _a2) = two_revisions();
    let [t1]: [String; 1] = w
        .land(&[("Fix the docs", &[("README.md", Some("new docs\n"))])])
        .try_into()
        .unwrap();
    w.kk(&["ls"]).expect_ok();

    let row = w.row("auth");
    assert_eq!(row["lifecycle"], "active");
    assert_eq!(row["landing_seen"], json!(t1));
    // The commit touched none of auth's files, so no merge was needed.
    assert!(w.landing_tests().is_empty(), "{:#?}", w.landing_tests());
    // Then the ordinary trunk update waits.
    let updates = w.home.base_updates(&w.auth.id);
    assert_eq!(updates.len(), 1, "{updates:#?}");
    assert_eq!(updates[0]["to_commit"], json!(t1));
    assert_eq!(updates[0]["state"], "waiting");
    assert!(w.home.events_of("landing_noticed").is_empty());
}

#[test]
fn a_squash_and_then_an_edit_to_the_same_line_in_one_fetch_lands_at_the_squash() {
    let (w, _a1, a2) = two_revisions();
    let commits = w.land(&[
        (
            "Add auth (#12)",
            &[("a.txt", Some("A1\n")), ("b.txt", Some("A2\n"))],
        ),
        ("Reword a", &[("a.txt", Some("A1, reworded\n"))]),
    ]);
    w.kk(&["ls"]).expect_ok();
    // Each new commit is tested, oldest first, so the later edit that
    // would conflict never hides the squash.
    assert_landed(&w, "auth", &a2, &commits[0], "merge");
    w.assert_no_test_commit();
}

#[test]
fn a_squash_with_a_reviewers_edit_in_another_file_lands() {
    let (w, _a1, a2) = two_revisions();
    let [s1]: [String; 1] = w
        .land(&[(
            "Add auth (#12)",
            &[
                ("a.txt", Some("A1\n")),
                ("b.txt", Some("A2\n")),
                ("src/app.txt", Some("the reviewer's edit\n")),
            ],
        )])
        .try_into()
        .unwrap();
    w.kk(&["ls"]).expect_ok();
    assert_landed(&w, "auth", &a2, &s1, "merge");
}

#[test]
fn a_squash_where_a_reviewer_changed_the_same_line_needs_kk_landed() {
    let (w, a1, a2) = two_revisions();
    let [s1, t2]: [String; 2] = w
        .land(&[
            (
                "Add auth (#12)",
                &[
                    ("a.txt", Some("A1, as reviewed\n")),
                    ("b.txt", Some("A2\n")),
                ],
            ),
            ("Fix the docs", &[("README.md", Some("new docs\n"))]),
        ])
        .try_into()
        .unwrap();
    w.kk(&["ls"]).expect_ok();

    // jj alone cannot see it. The thread has no pushed bookmark, so `gh`
    // never ran.
    let row = w.row("auth");
    assert_eq!(row["lifecycle"], "active");
    assert_eq!(row["landing_seen"], json!(t2));
    assert!(w.arrivals(&w.auth.id).is_empty());
    assert!(w.home.gh_calls().is_empty());
    w.assert_no_test_commit();

    // An agent may not say so, with or without `KIKI_THREAD`.
    w.home
        .kk_env(
            &w.repo,
            &["close", "auth", "--landed", "--as", &s1],
            &[("KIKI_THREAD", &w.auth.id)],
        )
        .expect_code(3);
    w.home
        .kk_below_harness(
            &w.auth.id,
            &w.repo,
            &["close", "auth", "--landed", "--as", &s1],
        )
        .expect_code(3);
    // A commit that is not on trunk is refused.
    let run = w.kk(&["close", "auth", "--landed", "--as", &a1, "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "not_on_trunk");
    // A commit jj cannot find is not there at all: code 2
    // (`09-commands.md#exit-codes`).
    let run = w.kk(&["close", "auth", "--landed", "--as", "deadbeef", "--json"]);
    run.expect_code(2);
    assert_eq!(run.json()["error"]["reason"], "no_commit");
    // The trunk commit the thread started on came before its work.
    let base = w.row("auth")["synced_base"].as_str().unwrap().to_string();
    let run = w.kk(&["close", "auth", "--landed", "--as", &base, "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "before_the_work");
    assert_eq!(w.row("auth")["lifecycle"], "active");

    let run = w.kk(&["close", "auth", "--landed", "--as", &s1, "--json"]);
    run.expect_ok();
    let answer = run.json();
    assert_eq!(answer["revision"], json!(a2));
    assert_eq!(answer["commit"], json!(s1));
    assert_eq!(answer["lifecycle"], "arrived");
    assert_landed(&w, "auth", &a2, &s1, "owner");
    let noticed = w.home.events_of("landing_noticed");
    assert_eq!(noticed[0]["actor"], "owner");
    // Saying it again is refused.
    w.kk(&["close", "auth", "--landed"]).expect_code(4);
    assert!(w.home.gh_calls().is_empty());
}

#[test]
fn kk_landed_defaults_to_the_newest_trunk_commit_and_prints_what_it_did() {
    let (w, _a1, a2) = two_revisions();
    w.land(&[("Fix the docs", &[("README.md", Some("new docs\n"))])]);
    let run = w.kk(&["close", "auth", "--landed"]);
    run.expect_ok();
    let t1 = trunk(&w);
    assert_eq!(
        run.stdout,
        format!("auth  {} landed as {}\n", &a2[..8], &t1[..8])
    );
    assert_landed(&w, "auth", &a2, &t1, "owner");
}

#[test]
fn a_rebase_merge_lands_at_the_copy_of_the_tip() {
    let (w, a1, a2) = two_revisions();
    let copies = w.land(&[
        ("A1", &[("a.txt", Some("A1\n"))]),
        ("A2", &[("b.txt", Some("A2\n"))]),
    ]);
    w.kk(&["ls"]).expect_ok();
    // The copy of A1 holds A1 alone, so A1 lands there first and A2 is
    // newer work. Then the copy of A2 holds A2.
    assert_landed(&w, "auth", &a2, &copies[1], "merge");
    let arrivals = w.arrivals(&w.auth.id);
    assert_eq!(arrivals.len(), 2, "{arrivals:#?}");
    assert_eq!(arrivals[0]["tip"], json!(a1));
    assert_eq!(arrivals[0]["landed_commit"], json!(copies[0]));
    w.assert_no_test_commit();
}

#[test]
fn a_tip_merged_into_trunk_lands_as_an_ancestor() {
    let (w, _a1, a2) = two_revisions();
    w.home
        .jj(&w.repo, &["new", "main", &a2, "-m", "Merge auth"]);
    let merge = w.home.commit(&w.repo, "@");
    w.home.jj(&w.repo, &["new"]);
    w.push_main(&merge);
    w.kk(&["ls"]).expect_ok();
    assert_landed(&w, "auth", &a2, &merge, "ancestor");
    // Being an ancestor needs no merge test.
    assert!(w.landing_tests().is_empty());
}

#[test]
fn a_fast_forward_lands_at_the_tip_itself() {
    let (w, _a1, a2) = two_revisions();
    w.push_main(&a2);
    w.kk(&["ls"]).expect_ok();
    assert_landed(&w, "auth", &a2, &a2, "ancestor");
}

#[test]
fn changes_that_cancel_out_never_land() {
    let w = world();
    w.home.finish(&w.auth, "x.txt", "X1");
    std::fs::remove_file(w.auth.workspace.join("x.txt")).unwrap();
    w.home.jj(&w.auth.workspace, &["commit", "-m", "X2"]);
    w.kk(&["ls"]).expect_ok();
    // Trunk gets an unrelated commit, and then one that changes the same
    // file as X1, in a later fetch.
    w.land(&[("Fix the docs", &[("README.md", Some("new docs\n"))])]);
    w.kk(&["ls"]).expect_ok();
    w.land(&[("Another x", &[("x.txt", Some("not X1\n"))])]);
    w.kk(&["ls"]).expect_ok();
    let row = w.row("auth");
    assert_eq!(row["lifecycle"], "active");
    assert!(w.arrivals(&w.auth.id).is_empty());
    assert_eq!(row["landing_seen"], json!(trunk(&w)));
}

#[test]
fn a_landing_with_a_newer_revision_keeps_the_thread_active_and_moves_only_that() {
    let (w, a1, a2) = two_revisions();
    let [s1]: [String; 1] = w
        .land(&[("Add a (#11)", &[("a.txt", Some("A1\n"))])])
        .try_into()
        .unwrap();
    w.kk(&["ls"]).expect_ok();

    let row = w.row("auth");
    assert_eq!(row["lifecycle"], "active");
    assert_eq!(row["arrived_how"], Value::Null);
    let arrivals = w.arrivals(&w.auth.id);
    assert_eq!(arrivals.len(), 1, "{arrivals:#?}");
    assert_eq!(arrivals[0]["tip"], json!(a1));
    assert_eq!(arrivals[0]["landed_commit"], json!(s1));
    // Only A2 waits to move, onto the trunk commit, as an ordinary update.
    let updates = w.home.base_updates(&w.auth.id);
    assert_eq!(updates.len(), 1, "{updates:#?}");
    assert_eq!(updates[0]["shape"], "move");
    assert_eq!(updates[0]["from_commit"], json!(a1));
    assert_eq!(updates[0]["to_commit"], json!(s1));

    w.home.kk_in(&w.auth.workspace, &["sync"]).expect_ok();
    // A2 now sits on the squash, and A1 is not replayed on top of it.
    assert_eq!(w.parent_of_finished(&w.auth), s1);
    let moved = w.home.commit(&w.auth.workspace, "@-");
    assert_ne!(moved, a2);
    w.kk(&["ls"]).expect_ok();
    let row = w.row("auth");
    assert_eq!(row["lifecycle"], "active");
    assert_eq!(row["synced_base"], json!(s1));
    assert_eq!(row["tip_commit"], json!(moved));
    assert_eq!(
        std::fs::read_to_string(w.auth.workspace.join("b.txt")).unwrap(),
        "A2\n"
    );
}

#[test]
fn a_landed_parents_child_moves_only_its_own_revision_and_its_child_follows() {
    let w = world();
    let a1 = w.home.finish(&w.auth, "a.txt", "A1");
    let tests = w.home.add_child(&w.repo, &w.repo_id, "tests", &w.auth, &a1);
    let b1 = w.home.finish(&tests, "b.txt", "B1");
    let docs = w.home.add_child(&w.repo, &w.repo_id, "docs", &tests, &b1);
    let c1 = w.home.finish(&docs, "c.txt", "C1");
    w.kk(&["ls"]).expect_ok();

    // While `auth` has not landed, `tests` cannot be said to have.
    w.kk(&["close", "tests", "--landed"]).expect_code(4);

    let [s1]: [String; 1] = w
        .land(&[("Add auth (#12)", &[("a.txt", Some("A1\n"))])])
        .try_into()
        .unwrap();
    w.kk(&["ls"]).expect_ok();
    assert_landed(&w, "auth", &a1, &s1, "merge");
    // `tests` now has trunk as its base and waits to move onto it.
    let row = w.row("tests");
    assert_eq!(row["parent_id"], Value::Null);
    assert_eq!(row["lifecycle"], "active");
    assert_eq!(w.row("docs")["parent_id"], json!(tests.id));
    let updates = w.home.base_updates(&tests.id);
    assert_eq!(updates.len(), 1, "{updates:#?}");
    assert_eq!(updates[0]["from_commit"], json!(a1));
    assert_eq!(updates[0]["to_commit"], json!(s1));

    w.home.kk_in(&tests.workspace, &["sync"]).expect_ok();
    let b1_moved = w.home.commit(&tests.workspace, "@-");
    assert_ne!(b1_moved, b1);
    assert_eq!(w.parent_of_finished(&tests), s1);
    let conflict = w.home.jj(
        &w.repo,
        &["log", "--no-graph", "-r", &b1_moved, "-T", "conflict"],
    );
    assert_eq!(conflict, "false");

    // jj rebuilt C1 on the moved B1, so `docs` follows as rewritten.
    w.kk(&["ls"]).expect_ok();
    let updates = w.home.base_updates(&docs.id);
    assert_eq!(updates.len(), 1, "{updates:#?}");
    assert_eq!(updates[0]["shape"], "rewritten");
    w.home.kk_in(&docs.workspace, &["sync"]).expect_ok();
    assert_eq!(w.parent_of_finished(&docs), b1_moved);
    assert_ne!(w.home.commit(&docs.workspace, "@-"), c1);
    assert_eq!(
        std::fs::read_to_string(docs.workspace.join("a.txt")).unwrap(),
        "A1\n"
    );
}

#[test]
fn new_work_in_a_landed_thread_makes_it_active_and_moves_it_onto_trunk() {
    let (w, _a1, a2) = two_revisions();
    let [s1]: [String; 1] = w
        .land(&[(
            "Add auth (#12)",
            &[("a.txt", Some("A1\n")), ("b.txt", Some("A2\n"))],
        )])
        .try_into()
        .unwrap();
    w.kk(&["ls"]).expect_ok();
    assert_landed(&w, "auth", &a2, &s1, "merge");

    let a3 = w.home.finish(&w.auth, "c.txt", "A3");
    w.kk(&["ls"]).expect_ok();
    let row = w.row("auth");
    assert_eq!(row["lifecycle"], "active");
    assert_eq!(row["tip_commit"], json!(a3));
    assert_eq!(w.home.events_of("new_work_after_landing").len(), 1);
    let updates = w.home.base_updates(&w.auth.id);
    assert_eq!(updates.len(), 1, "{updates:#?}");
    assert_eq!(updates[0]["from_commit"], json!(a2));
    assert_eq!(updates[0]["to_commit"], json!(s1));
}

#[test]
fn a_kept_and_closed_thread_is_noticed_too() {
    let (w, _a1, a2) = two_revisions();
    // Closing it as the owner keeps its revisions for you to land.
    w.kk(&["close", "auth", "--keep"]).expect_ok();
    assert_eq!(w.row("auth")["lifecycle"], "closed");
    let [s1]: [String; 1] = w
        .land(&[(
            "Add auth (#12)",
            &[("a.txt", Some("A1\n")), ("b.txt", Some("A2\n"))],
        )])
        .try_into()
        .unwrap();
    w.kk(&["ls"]).expect_ok();
    let row = w.row("auth");
    assert_eq!(row["lifecycle"], "closed");
    assert_eq!(row["arrived_how"], "landed");
    let arrivals = w.arrivals(&w.auth.id);
    let last = arrivals.last().unwrap();
    assert_eq!(last["tip"], json!(a2));
    assert_eq!(last["landed_commit"], json!(s1));
}

/// The jj runs the shim saw whose arguments hold `word`.
fn jj_runs_with(w: &World, word: &str) -> usize {
    w.home
        .jj_calls()
        .iter()
        .filter(|call| {
            call["args"]
                .as_array()
                .unwrap()
                .iter()
                .any(|arg| arg == word)
        })
        .count()
}

/// A hook looks at jj for its own thread only, and never blocks
/// (`13-architecture/op-log-watcher.md`). So the hook of another thread
/// runs no merge test and asks GitHub nothing. The next command does.
#[test]
fn a_hook_runs_no_landing_test_and_the_next_command_does() {
    let (w, _a1, a2) = with_bookmark(true);
    let db = w.home.add_thread(&w.repo, &w.repo_id, "db");
    let agent = w.home.live_agent(&db, "claude-code");
    w.kk(&["ls"]).expect_ok();
    let [s1]: [String; 1] = w
        .land(&[(
            "Add auth (#12)",
            &[("a.txt", Some("A1\n")), ("b.txt", Some("A2\n"))],
        )])
        .try_into()
        .unwrap();
    let merges = jj_runs_with(&w, "new");

    w.home
        .agent_hook(&agent, "UserPromptSubmit", json!({"prompt": "go"}))
        .expect_ok();
    w.home
        .agent_hook(
            &agent,
            "PostToolUse",
            json!({"tool_name": "Bash", "tool_input": {"command": "ls"}}),
        )
        .expect_ok();
    assert_eq!(jj_runs_with(&w, "new"), merges);
    assert!(w.landing_tests().is_empty());
    assert!(w.home.gh_calls().is_empty());
    assert_eq!(w.row("auth")["lifecycle"], "active");
    // Its trunk update still waits for the test, so nothing moved it onto
    // its own squash.
    assert!(w.home.base_updates(&w.auth.id).is_empty());

    w.kk(&["ls"]).expect_ok();
    assert_landed(&w, "auth", &a2, &s1, "merge");
}

/// A landing test that is stuck waits for `kk inbox`. Until then,
/// catch-up does not read jj again on every call only because the thread
/// waits for its test (`13-architecture/op-log-watcher.md#reading-jj`).
#[test]
fn a_stuck_landing_test_does_not_make_every_catch_up_read_jj() {
    let (w, _a1, _a2) = two_revisions();
    w.land(&[(
        "Add auth (#12)",
        &[("a.txt", Some("A1\n")), ("b.txt", Some("A2\n"))],
    )]);
    let now = w.home.now_ms();
    w.home.write_db(|tx| {
        tx.execute(
            "INSERT INTO operations (operation_id, repo_id, thread_id, kind, state, actor,
               plan, error, created_at)
             VALUES ('stuck-test', ?1, ?2, 'check', 'stuck', 'kiki',
               '{\"what\":\"landing_test\"}', 'jj failed', ?3)",
            rusqlite::params![w.repo_id, w.auth.id, now],
        )
        .unwrap();
    });
    w.kk(&["ls"]).expect_ok();
    assert_eq!(w.row("auth")["lifecycle"], "active");
    // `kk ls` reads the chains to show them, but catch-up does not read
    // trunk again: jj's heads did not move.
    let reads = jj_runs_with(&w, "trunk()");
    w.kk(&["ls"]).expect_ok();
    assert_eq!(
        jj_runs_with(&w, "trunk()"),
        reads,
        "catch-up read jj with nothing new"
    );
    // The thread is still not moved onto trunk while its test is stuck.
    assert!(w.home.base_updates(&w.auth.id).is_empty());
}

/// A landing is saved only if the thread's finished tip is still the one
/// that was tested. Here, while `kk ls` runs the merge test of A2, the
/// agent finishes A3 and a second `kk ls` saves it. The first must not
/// call the thread landed with nothing newer: A3 is newer work.
#[test]
fn a_tip_saved_during_the_merge_test_is_not_called_landed() {
    let (w, _a1, a2) = two_revisions();
    let [s1]: [String; 1] = w
        .land(&[(
            "Add auth (#12)",
            &[("a.txt", Some("A1\n")), ("b.txt", Some("A2\n"))],
        )])
        .try_into()
        .unwrap();
    let script = format!(
        "printf 'A3\\n' > c.txt && jj commit -m A3 >/dev/null 2>&1 && cd {repo} && {kk} ls >/dev/null 2>&1",
        repo = w.repo.display(),
        kk = support::KK_TEST,
    );
    w.home.jj_fault(
        "new-tip",
        json!({
            "match": ["--no-edit"],
            "action": "run",
            "argv": ["/bin/sh", "-c", format!("cd {} && {script}", w.auth.workspace.display())],
        }),
    );
    w.kk(&["ls"]).expect_ok();
    w.kk(&["ls"]).expect_ok();

    let a3 = w.home.commit(&w.auth.workspace, "@-");
    let row = w.row("auth");
    assert_eq!(row["tip_commit"], json!(a3));
    assert_eq!(row["lifecycle"], "active", "{row:#}");
    let noticed = w.home.events_of("landing_noticed");
    assert_eq!(noticed.len(), 1, "{noticed:#?}");
    let detail: Value = serde_json::from_str(noticed[0]["detail"].as_str().unwrap()).unwrap();
    assert_eq!(detail["revision"], json!(a2));
    assert_eq!(detail["commit"], json!(s1));
    assert_eq!(detail["newer_work"], json!(true), "{detail:#}");
    assert!(w.home.events_of("new_work_after_landing").is_empty());
    w.assert_no_test_commit();
}

/// `kk close --landed` refuses a thread whose parent closed without landing: the
/// parent's work below it never reached trunk (`07-publishing.md`, step
/// 4). Detection does not test such a child either.
#[test]
fn a_child_of_a_parent_that_closed_without_landing_cannot_land() {
    let w = world();
    let a1 = w.home.finish(&w.auth, "a.txt", "A1");
    let tests = w.home.add_child(&w.repo, &w.repo_id, "tests", &w.auth, &a1);
    w.home.finish(&tests, "b.txt", "B1");
    w.kk(&["ls"]).expect_ok();
    // The parent is kept and closed; its work never reached trunk.
    w.home.write_db(|tx| {
        tx.execute(
            "UPDATE threads SET lifecycle = 'closed', closed_at = 1 WHERE thread_id = ?1",
            [&w.auth.id],
        )
        .unwrap();
    });
    w.land(&[("Fix the docs", &[("README.md", Some("new docs\n"))])]);
    w.kk(&["ls"]).expect_ok();
    let tested: Vec<Value> = w.home.rows(&format!(
        "SELECT 1 FROM operations WHERE kind = 'check' AND thread_id = '{}'",
        tests.id
    ));
    assert!(tested.is_empty(), "{tested:?}");

    let run = w.kk(&["close", "tests", "--landed", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "parent_not_landed");
    assert_eq!(w.row("tests")["lifecycle"], "active");
}

/// A child whose parent landed in S is tested only against S and newer
/// trunk commits. Older ones cannot hold its work, since a merge into
/// them would carry the parent's work too.
#[test]
fn a_landed_parents_child_is_tested_from_the_parents_landing_on() {
    let w = world();
    let a1 = w.home.finish(&w.auth, "a.txt", "A1");
    let tests = w.home.add_child(&w.repo, &w.repo_id, "tests", &w.auth, &a1);
    w.home.finish(&tests, "b.txt", "B1");
    w.kk(&["ls"]).expect_ok();
    // A busy trunk: two other commits, then the squash of `auth`, all in
    // one fetch.
    let [_x1, _x2, s1]: [String; 3] = w
        .land(&[
            ("Other one", &[("x1.txt", Some("x1\n"))]),
            ("Other two", &[("x2.txt", Some("x2\n"))]),
            ("Add auth (#12)", &[("a.txt", Some("A1\n"))]),
        ])
        .try_into()
        .unwrap();
    w.kk(&["ls"]).expect_ok();
    assert_landed(&w, "auth", &a1, &s1, "merge");
    w.kk(&["ls"]).expect_ok();

    // One merge test of B1, into S1 itself, and none into the older two.
    let tested: Vec<Value> = w.home.rows(&format!(
        "SELECT json_extract(plan, '$.commit') AS commit_id FROM operations
             WHERE kind = 'check' AND thread_id = '{}'",
        tests.id
    ));
    assert_eq!(tested, [json!({ "commit_id": s1 })]);
    assert_eq!(w.row("tests")["landing_seen"], json!(s1));
    let updates = w.home.base_updates(&tests.id);
    assert_eq!(updates.len(), 1, "{updates:#?}");
    assert_eq!(updates[0]["to_commit"], json!(s1));
}

/// A landing that trunk no longer holds, as after a force-push, proves
/// nothing. A thread with newer work above the landed revision stays
/// where it is, and none of its revisions leave its folder
/// (`02-invariants.md#kiki-never-guesses`).
#[test]
fn a_landing_that_trunk_drops_moves_nothing() {
    let (w, a1, _a2) = two_revisions();
    w.land(&[("Add a (#11)", &[("a.txt", Some("A1\n"))])]);
    w.kk(&["ls"]).expect_ok();
    let updates = w.home.base_updates(&w.auth.id);
    assert_eq!(updates.len(), 1, "{updates:#?}");
    assert_eq!(updates[0]["from_commit"], json!(a1));

    // Trunk goes back to before the squash.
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
    w.kk(&["ls"]).expect_ok();
    assert!(
        w.home.base_updates(&w.auth.id).is_empty(),
        "{:#?}",
        w.home.base_updates(&w.auth.id)
    );
    w.home.kk_in(&w.auth.workspace, &["sync"]).expect_ok();
    assert_eq!(
        std::fs::read_to_string(w.auth.workspace.join("a.txt")).unwrap(),
        "A1\n"
    );
    assert_eq!(
        std::fs::read_to_string(w.auth.workspace.join("b.txt")).unwrap(),
        "A2\n"
    );
}

/// `auth` with a bookmark and two finished revisions, as in
/// [`two_revisions`], with its bookmark moved to A2 by catch-up. With
/// `push`, the bookmark is pushed to `origin`, as `jj git push` would.
fn with_bookmark(push: bool) -> (World, String, String) {
    let w = world();
    w.home.add_bookmark(&w.repo, &w.auth);
    let a1 = w.home.finish(&w.auth, "a.txt", "A1");
    let a2 = w.home.finish(&w.auth, "b.txt", "A2");
    w.kk(&["ls"]).expect_ok();
    assert_eq!(w.home.commit(&w.repo, "auth"), a2);
    if push {
        w.home.jj(&w.repo, &["git", "push", "--bookmark", "auth"]);
        assert_eq!(w.home.commit(&w.repo, "auth@origin"), a2);
    }
    (w, a1, a2)
}

/// Trunk gets a squash of `auth` in which a reviewer changed the line
/// that A1 wrote, so jj alone cannot see the landing. Returns the squash.
fn reviewed_squash(w: &World) -> String {
    let [s1]: [String; 1] = w
        .land(&[(
            "Add auth (#12)",
            &[
                ("a.txt", Some("A1, as reviewed\n")),
                ("b.txt", Some("A2\n")),
            ],
        )])
        .try_into()
        .unwrap();
    s1
}

/// Gives the fake `gh` these pull requests from `auth`, each a merged one
/// with its head commit and merge commit.
fn merged_prs(w: &World, prs: &[(&str, &str)]) {
    let all: Vec<Value> = prs
        .iter()
        .enumerate()
        .map(|(at, (head, merge))| {
            json!({
                "number": at + 1,
                "url": format!("https://github.com/kiki-test/app/pull/{}", at + 1),
                "state": "MERGED",
                "headRefName": "auth",
                "headRefOid": head,
                "mergeCommit": { "oid": merge },
            })
        })
        .collect();
    let dir = w.home.layout().gh();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("prs.json"), serde_json::to_vec(&all).unwrap()).unwrap();
}

/// How many `jj git push` runs the shim has seen.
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

/// Checks that each `gh` call was the lookup's one read: a list of the
/// merged pull requests from `auth`. Returns how many there were.
fn lookups(w: &World) -> usize {
    let calls = w.home.gh_calls();
    for call in &calls {
        let args: Vec<&str> = call["args"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(
            &args[..2],
            ["pr", "list"],
            "gh was asked to write: {args:?}"
        );
        assert!(
            args.windows(2).any(|pair| pair == ["--head", "auth"]),
            "{args:?}"
        );
        assert!(
            args.windows(2).any(|pair| pair == ["--state", "merged"]),
            "{args:?}"
        );
    }
    calls.len()
}

#[test]
fn a_merged_pull_request_with_the_tip_as_its_head_lands_a_pushed_thread() {
    let (w, _a1, a2) = with_bookmark(true);
    let s1 = reviewed_squash(&w);
    merged_prs(&w, &[(&a2, &s1)]);
    let pushed = pushes(&w);
    w.kk(&["ls"]).expect_ok();

    assert_landed(&w, "auth", &a2, &s1, "github");
    let noticed = w.home.events_of("landing_noticed");
    assert_eq!(noticed.len(), 1, "{noticed:#?}");
    let detail: Value = serde_json::from_str(noticed[0]["detail"].as_str().unwrap()).unwrap();
    assert_eq!(detail["by"], "github");
    // One read, and nothing written: no `gh` write and no push.
    assert_eq!(lookups(&w), 1);
    assert_eq!(pushes(&w), pushed);
    w.assert_no_test_commit();
    // Trunk did not move, so a second look asks nothing.
    w.kk(&["ls"]).expect_ok();
    assert_eq!(lookups(&w), 1);
}

#[test]
fn a_bookmark_that_was_never_pushed_is_never_looked_up() {
    let (w, _a1, a2) = with_bookmark(false);
    let s1 = reviewed_squash(&w);
    merged_prs(&w, &[(&a2, &s1)]);
    w.kk(&["ls"]).expect_ok();
    assert_eq!(w.row("auth")["lifecycle"], "active");
    assert!(w.arrivals(&w.auth.id).is_empty());
    assert!(w.home.gh_calls().is_empty());
}

#[test]
fn lookup_false_turns_the_lookup_off() {
    let (w, _a1, a2) = with_bookmark(true);
    w.home.write_config("[github]\nlookup = false\n");
    let s1 = reviewed_squash(&w);
    merged_prs(&w, &[(&a2, &s1)]);
    w.kk(&["ls"]).expect_ok();
    let row = w.row("auth");
    assert_eq!(row["lifecycle"], "active");
    assert_eq!(row["landing_seen"], json!(s1));
    assert!(w.arrivals(&w.auth.id).is_empty());
    assert!(w.home.gh_calls().is_empty());
}

#[test]
fn a_merged_pull_request_lands_nothing_unless_its_head_is_a_finished_revision_and_its_merge_is_on_trunk()
 {
    let (w, _a1, a2) = with_bookmark(true);
    let s1 = reviewed_squash(&w);
    // A commit that is not on trunk: one in the main folder, never pushed.
    w.home.jj(&w.repo, &["new", "main", "-m", "Not fetched"]);
    let elsewhere = w.home.commit(&w.repo, "@");
    merged_prs(
        &w,
        &[
            // An older copy of the branch, not a finished revision.
            (&elsewhere, &s1),
            // The tip, but merged where this Mac has not fetched.
            (&a2, &elsewhere),
            // A merge commit that jj does not know at all.
            (&a2, "0123456789abcdef0123456789abcdef01234567"),
        ],
    );
    w.kk(&["ls"]).expect_ok();
    let row = w.row("auth");
    assert_eq!(row["lifecycle"], "active");
    assert_eq!(row["landing_seen"], json!(s1));
    assert!(w.arrivals(&w.auth.id).is_empty());
    assert_eq!(lookups(&w), 1);
}

#[test]
fn when_gh_is_offline_the_lookup_waits_for_the_next_time_trunk_moves() {
    let (w, _a1, a2) = with_bookmark(true);
    let s1 = reviewed_squash(&w);
    merged_prs(&w, &[(&a2, &s1)]);
    let offline = w.home.layout().gh().join("offline");
    std::fs::create_dir_all(offline.parent().unwrap()).unwrap();
    std::fs::write(&offline, "").unwrap();

    let run = w.kk(&["ls"]);
    run.expect_ok();
    assert!(
        run.stderr
            .contains("could not ask GitHub whether auth was merged"),
        "{}",
        run.stderr
    );
    let row = w.row("auth");
    assert_eq!(row["lifecycle"], "active");
    assert_eq!(row["landing_seen"], json!(s1));
    assert_eq!(lookups(&w), 1);
    // Back online, but trunk has not moved, so kiki does not ask again.
    std::fs::remove_file(&offline).unwrap();
    w.kk(&["ls"]).expect_ok();
    assert_eq!(lookups(&w), 1);
    assert_eq!(w.row("auth")["lifecycle"], "active");

    // Trunk moves, and the lookup finds the merged pull request.
    w.land(&[("Fix the docs", &[("README.md", Some("new docs\n"))])]);
    w.kk(&["ls"]).expect_ok();
    assert_landed(&w, "auth", &a2, &s1, "github");
    assert_eq!(lookups(&w), 2);
}

/// A teammate's squash that comes in by a real `jj git fetch`, from a
/// second clone, is noticed like one made on this Mac.
#[test]
fn a_squash_fetched_from_another_clone_lands_the_thread() {
    let (w, _a1, a2) = two_revisions();
    let s1 = w.home.land_from_another_clone(
        &w.repo,
        "Add auth (#12)",
        &[("a.txt", "A1\n"), ("b.txt", "A2\n")],
    );
    assert_eq!(trunk(&w), s1);
    w.kk(&["ls"]).expect_ok();
    assert_landed(&w, "auth", &a2, &s1, "merge");
    w.assert_no_test_commit();
}

/// A diverged thread has no one chain of work to test, so detection
/// skips it. Once the chain is straight again, the next command tests
/// it and notices the landing.
#[test]
fn a_diverged_thread_is_not_tested_until_its_chain_is_straight() {
    let w = world();
    let a1 = w.home.finish(&w.auth, "a.txt", "A1");
    // A revision off trunk, then a finished merge of it into the thread.
    w.home.jj(&w.repo, &["new", "main", "-m", "Side work"]);
    std::fs::write(w.repo.join("side.txt"), "side\n").unwrap();
    w.home.jj(&w.repo, &["new"]);
    let side = w.home.commit(&w.repo, "@-");
    w.home
        .jj(&w.auth.workspace, &["new", &a1, &side, "-m", "Merge side"]);
    std::fs::write(w.auth.workspace.join("m.txt"), "m\n").unwrap();
    w.home.jj(&w.auth.workspace, &["new"]);
    let merge = w.home.commit(&w.auth.workspace, "@-");
    let [s1]: [String; 1] = w
        .land(&[("Add a (#3)", &[("a.txt", Some("A1\n"))])])
        .try_into()
        .unwrap();

    w.kk(&["ls"]).expect_ok();
    let row = w.row("auth");
    assert!(row["diverged"].is_string(), "{row:#}");
    assert_eq!(row["lifecycle"], "active");
    assert!(w.landing_tests().is_empty());

    // Straight again: the merge is gone, and A1 is the tip.
    w.home.jj(&w.auth.workspace, &["new", &a1]);
    w.home.jj(&w.auth.workspace, &["abandon", &merge]);
    w.kk(&["ls"]).expect_ok();
    assert_landed(&w, "auth", &a1, &s1, "merge");
}

/// `gh` signed out, then missing: each time the lookup warns and waits
/// for trunk to move, like no network does. kiki never guesses a landing.
#[test]
fn when_gh_is_signed_out_or_missing_the_lookup_waits() {
    let (w, _a1, a2) = with_bookmark(true);
    let s1 = reviewed_squash(&w);
    merged_prs(&w, &[(&a2, &s1)]);
    let signed_out = w.home.layout().gh().join("signed-out");
    std::fs::write(&signed_out, "").unwrap();

    let run = w.kk(&["ls"]);
    run.expect_ok();
    assert!(
        run.stderr
            .contains("could not ask GitHub whether auth was merged"),
        "{}",
        run.stderr
    );
    assert_eq!(w.row("auth")["lifecycle"], "active");
    assert_eq!(lookups(&w), 1);

    // Trunk moves while `gh` is not installed at all.
    std::fs::remove_file(&signed_out).unwrap();
    let gh = w.home.layout().program("gh");
    std::fs::remove_file(&gh).unwrap();
    w.land(&[("Fix the docs", &[("README.md", Some("new docs\n"))])]);
    let run = w.kk(&["ls"]);
    run.expect_ok();
    assert!(
        run.stderr
            .contains("could not ask GitHub whether auth was merged"),
        "{}",
        run.stderr
    );
    assert_eq!(w.row("auth")["lifecycle"], "active");
    assert_eq!(lookups(&w), 1);

    // `gh` is back, and trunk moves again: the lookup finds the merge.
    std::os::unix::fs::symlink(support::KK_TEST, &gh).unwrap();
    w.land(&[("Fix the docs again", &[("README.md", Some("newer docs\n"))])]);
    w.kk(&["ls"]).expect_ok();
    assert_landed(&w, "auth", &a2, &s1, "github");
    assert_eq!(lookups(&w), 2);
}

/// Runs `kk ls` with a stop point, and checks that it killed itself there.
fn killed_at(w: &World, point: &str) {
    w.home.stop_at(point);
    let run = w.kk(&["ls"]);
    assert_eq!(run.signal, Some(libc::SIGKILL), "{point}: {run:?}");
    std::fs::remove_file(w.home.layout().stop_at()).ok();
}

#[test]
fn a_crash_in_the_last_merge_test_does_not_skip_the_lookup() {
    let (w, _a1, a2) = with_bookmark(true);
    let s1 = reviewed_squash(&w);
    merged_prs(&w, &[(&a2, &s1)]);
    // The merge test of the squash is cut short, before the lookup.
    killed_at(&w, "check.finish:before");
    assert!(w.home.gh_calls().is_empty());
    assert_eq!(w.row("auth")["landing_seen"], Value::Null);
    w.kk(&["ls"]).expect_ok();
    assert_landed(&w, "auth", &a2, &s1, "github");
    assert_eq!(lookups(&w), 1);
    w.assert_no_test_commit();
}

/// What a second catch-up could change.
fn snapshot(w: &World) -> Value {
    json!({
        "threads": w.home.rows("SELECT thread_id, lifecycle, arrived_how, synced_base,
            landing_seen FROM threads ORDER BY thread_id"),
        "arrivals": w.home.rows("SELECT * FROM arrivals ORDER BY arrival_id"),
        "operations": w.home.rows("SELECT operation_id, state FROM operations ORDER BY operation_id"),
        "updates": w.home.rows("SELECT * FROM base_updates ORDER BY update_id"),
        "events": w.home.events().len(),
        "op_heads": w.home.op_heads(&w.repo),
    })
}

/// A crash at `points`, one run each, then a plain `kk ls` finishes or
/// undoes the cut-short test, tests again, and notices the landing. A
/// second `kk ls` changes nothing.
fn crash_then_land(points: &[&str]) {
    let (w, _a1, a2) = two_revisions();
    let [s1]: [String; 1] = w
        .land(&[(
            "Add auth (#12)",
            &[("a.txt", Some("A1\n")), ("b.txt", Some("A2\n"))],
        )])
        .try_into()
        .unwrap();
    for point in points {
        killed_at(&w, point);
    }
    let point = points.last().unwrap();
    w.kk(&["ls"]).expect_ok();
    assert_landed(&w, "auth", &a2, &s1, "merge");
    w.assert_no_test_commit();
    let open = w
        .home
        .rows("SELECT 1 FROM operations WHERE state NOT IN ('done','undone')");
    assert!(open.is_empty(), "{point}: {open:?}");
    assert_eq!(w.home.events_of("landing_noticed").len(), 1, "{point}");
    let before = snapshot(&w);
    w.kk(&["ls"]).expect_ok();
    assert_eq!(
        snapshot(&w),
        before,
        "{point}: a second catch-up changed something"
    );
}

/// The first stop that leaves a test to be undone at `point`.
fn to_undo_at(point: &str) -> &'static str {
    if point.starts_with("check.abandon.") {
        "check.abandon:before"
    } else {
        "check.merge:after"
    }
}

macro_rules! crash_tests {
    ($($name:ident: $point:expr,)*) => {
        $(
            #[test]
            fn $name() {
                let point: &str = $point;
                if point.contains(".undo") || point.contains("undone") {
                    crash_then_land(&[to_undo_at(point), point]);
                } else {
                    crash_then_land(&[point]);
                }
            }
        )*

        /// The tests above name every stop point of the landing test, so
        /// none is left out (`14-testing.md#crash-tests`).
        #[test]
        fn the_crash_tests_cover_every_stop_point() {
            let mut covered: Vec<String> = vec![$($point.to_string()),*];
            let mut wanted = forward_stop_points(&LANDING_TEST);
            wanted.extend(undo_stop_points(&LANDING_TEST));
            covered.sort();
            wanted.sort();
            assert_eq!(covered, wanted);
        }
    };
}

crash_tests! {
    crash_before_the_merge: "check.merge:before",
    crash_after_the_merge: "check.merge:after",
    crash_before_the_abandon: "check.abandon:before",
    crash_after_the_abandon: "check.abandon:after",
    crash_before_the_finish: "check.finish:before",
    crash_before_undoing_the_merge: "check.merge.undo:before",
    crash_after_undoing_the_merge: "check.merge.undo:after",
    crash_before_undoing_the_abandon: "check.abandon.undo:before",
    crash_after_undoing_the_abandon: "check.abandon.undo:after",
    crash_before_marking_it_undone: "check.undone:before",
}
