//! Moving children onto trunk after their parent lands. See "Landing on
//! trunk" and "A worked example" in `docs/reference/book/07-publishing.md`,
//! and "Trunk" in `docs/reference/book/05-cascade.md`.
//!
//! When a parent lands, its child has trunk as its base. Only the child's
//! own revisions move, first onto the trunk commit that holds the parent's
//! work, and then further with trunk, unless the child is pinned. The move
//! is an ordinary base update: save, move, prove, and a note. It comes at a
//! safe moment for trunk updates, so never between two steps of a turn.
//!
//! Each test builds a real jj history in a scratch repo. It lands work by
//! pushing to the test's own `origin`, as a squash merge on GitHub and a
//! fetch would. No test runs `gh`.

use crate::support;

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};
use support::{Home, LiveAgent, Run, Thread, context, wait_for};

/// A repo `app` with the root thread `auth`, which finished A1 (adds
/// `a.txt`), and its child `tests` on A1, which finished B1 (adds `b.txt`).
/// A folder counts as quiet at once, so a thread with no harness moves as
/// soon as the watcher's step looks at it.
struct World {
    home: Home,
    repo: PathBuf,
    repo_id: String,
    auth: Thread,
    tests: Thread,
    a1: String,
    b1: String,
}

fn world() -> World {
    let (home, (repo, repo_id, auth, tests, a1, b1)) = Home::prepared("onto_trunk", |home| {
        home.write_config("[update]\nquiet_period = \"0s\"\n");
        let repo = std::fs::canonicalize(home.repo("app")).unwrap();
        let repo_id = home.register(&repo);
        let auth = home.add_thread(&repo, &repo_id, "auth");
        let a1 = home.finish(&auth, "a.txt", "A1");
        let tests = home.add_child(&repo, &repo_id, "tests", &auth, &a1);
        let b1 = home.finish(&tests, "b.txt", "B1");
        (repo, repo_id, auth, tests, a1, b1)
    });
    let w = World {
        home,
        repo,
        repo_id,
        auth,
        tests,
        a1,
        b1,
    };
    w.kk(&["ls"]).expect_ok();
    w
}

impl World {
    fn kk(&self, args: &[&str]) -> Run {
        self.home.kk_in(&self.repo, args)
    }

    fn row(&self, slug: &str) -> Value {
        self.home
            .rows(&format!("SELECT * FROM threads WHERE slug = '{slug}'"))
            .pop()
            .unwrap_or_else(|| panic!("no thread {slug}"))
    }

    /// Squash-merges `auth`'s A1 on trunk, with `more` commits after it in
    /// the same fetch. Returns the squash and the others.
    fn squash_auth(&self, more: &[support::Landed<'_>]) -> Vec<String> {
        let mut commits: Vec<support::Landed<'_>> =
            vec![("Add auth (#12)", &[("a.txt", Some("A1\n"))])];
        commits.extend_from_slice(more);
        self.home.land(&self.repo, &commits)
    }

    /// The commit that the thread's lowest revision sits on: its finished
    /// revision is `@-`, and this is the one below it.
    fn sits_on(&self, thread: &Thread) -> String {
        self.home.commit(&thread.workspace, "@--")
    }

    /// The thread's own revisions between trunk and `@`, newest first.
    fn own(&self, thread: &Thread) -> Vec<String> {
        self.home
            .jj(
                &thread.workspace,
                &[
                    "log",
                    "--no-graph",
                    "-r",
                    "::@- ~ ::trunk()",
                    "-T",
                    "description.first_line() ++ \"\\n\"",
                ],
            )
            .lines()
            .map(str::to_string)
            .collect()
    }

    fn conflicted(&self, commit: &str) -> bool {
        self.home.jj(
            &self.repo,
            &["log", "--no-graph", "-r", commit, "-T", "conflict"],
        ) == "true"
    }

    /// `kk-test drive due <slug>`: the watcher's step for one thread.
    fn due(&self, slug: &str) -> Value {
        let run = self.home.drive(&["due", slug]);
        run.expect_ok();
        run.json()
    }

    fn notes(&self, thread: &Thread) -> Vec<String> {
        self.home
            .rows(&format!(
                "SELECT text FROM notes WHERE thread_id = '{}' AND kind IN ('update','conflict')
                 ORDER BY created_at",
                thread.id
            ))
            .into_iter()
            .map(|row| row["text"].as_str().unwrap().to_string())
            .collect()
    }
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

fn short(id: &str) -> &str {
    &id[..8]
}

#[test]
fn a_childs_own_revision_moves_onto_the_squash_and_then_follows_trunk() {
    let w = world();
    let [s1]: [String; 1] = w.squash_auth(&[]).try_into().unwrap();
    w.kk(&["ls"]).expect_ok();
    assert_eq!(w.row("auth")["arrived_how"], "landed");
    // `tests` has trunk as its base now, and waits to move onto the squash.
    assert_eq!(w.row("tests")["parent_id"], Value::Null);
    assert_eq!(
        w.home.base_updates(&w.tests.id),
        [json!({"shape": "move", "from_commit": w.a1, "to_commit": s1, "state": "waiting"})]
    );

    let done = w.due("tests");
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(w.sits_on(&w.tests), s1);
    // Only B1 moved: A1 is not replayed on the squash that holds it.
    assert_eq!(w.own(&w.tests), ["B1"]);
    assert!(!w.conflicted(&w.home.commit(&w.tests.workspace, "@-")));
    assert_ne!(w.home.commit(&w.tests.workspace, "@-"), w.b1);
    assert_eq!(read(&w.tests.workspace.join("a.txt")), "A1\n");
    assert_eq!(read(&w.tests.workspace.join("b.txt")), "B1\n");
    let row = w.row("tests");
    assert_eq!(row["synced_base"], json!(s1));
    assert_eq!(row["lifecycle"], "active");

    // No file changed on disk, so its agent needs no note
    // (`05-cascade.md#notes`).
    assert_eq!(w.notes(&w.tests), Vec::<String>::new());

    // From now on, `tests` follows trunk like any root thread.
    let t2 = w.home.move_trunk(&w.repo, "t2.txt");
    w.kk(&["ls"]).expect_ok();
    assert_eq!(w.due("tests")["state"], "done");
    assert_eq!(w.sits_on(&w.tests), t2);
    assert_eq!(w.own(&w.tests), ["B1"]);
}

#[test]
fn a_child_goes_straight_past_a_later_trunk_edit_of_its_parents_line() {
    let w = world();
    // A teammate changes the line that A1 added, in the same fetch. The
    // landing is found at the squash, and `tests` moves to the newest trunk
    // commit in one move. B1 never touched that line, so nothing conflicts.
    let [s1, s2]: [String; 2] = w
        .squash_auth(&[("Reword a (#13)", &[("a.txt", Some("A1, reworded\n"))])])
        .try_into()
        .unwrap();
    w.kk(&["ls"]).expect_ok();
    let landed = w.home.rows(&format!(
        "SELECT landed_commit FROM arrivals WHERE thread_id = '{}' AND state = 'arrived'",
        w.auth.id
    ));
    assert_eq!(landed, [json!({"landed_commit": s1})]);
    assert_eq!(w.due("tests")["state"], "done");
    assert_eq!(w.sits_on(&w.tests), s2);
    assert_eq!(w.own(&w.tests), ["B1"]);
    assert_eq!(read(&w.tests.workspace.join("a.txt")), "A1, reworded\n");
    assert!(w.tests.workspace.join("b.txt").is_file());

    // The note says where the base went, and why.
    let notes = w.notes(&w.tests);
    assert_eq!(notes.len(), 1, "{notes:?}");
    let note = &notes[0];
    assert!(
        note.contains(&format!(
            "moved from auth {} to trunk {}",
            short(&w.a1),
            short(&s2)
        )),
        "{note}"
    );
    assert!(
        note.contains(&format!("auth landed on trunk as {}", short(&s1))),
        "{note}"
    );
    assert!(
        note.contains("These files changed on disk: a.txt."),
        "{note}"
    );
}

#[test]
fn a_pinned_child_moves_to_the_landed_commit_and_no_further() {
    let w = world();
    w.home.write_db(|tx| {
        tx.execute(
            "UPDATE threads SET pinned = 1 WHERE thread_id = ?1",
            [&w.tests.id],
        )
        .unwrap();
    });
    let [s1, _t2]: [String; 2] = w
        .squash_auth(&[("Add t2 (#13)", &[("t2.txt", Some("t2\n"))])])
        .try_into()
        .unwrap();
    w.kk(&["ls"]).expect_ok();
    // A pinned child still leaves its landed parent: first onto the trunk
    // commit that holds the work, and no trunk update brings it further.
    assert_eq!(w.home.base_updates(&w.tests.id)[0]["to_commit"], json!(s1));
    let done = w.due("tests");
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(w.sits_on(&w.tests), s1);
    assert_eq!(w.own(&w.tests), ["B1"]);
    assert!(!w.tests.workspace.join("t2.txt").exists());

    w.home.move_trunk(&w.repo, "t3.txt");
    w.kk(&["ls"]).expect_ok();
    assert_eq!(w.home.base_updates(&w.tests.id).len(), 1);
    assert_eq!(w.due("tests")["state"], "nothing");
    assert_eq!(w.sits_on(&w.tests), s1);
}

#[test]
fn a_behind_child_moves_onto_trunk_when_its_parent_lands_first() {
    let w = world();
    // `auth` finishes A2 while `tests` is busy, so `tests` waits on A1.
    let a2 = w.home.finish(&w.auth, "a2.txt", "A2");
    w.kk(&["ls"]).expect_ok();
    assert_eq!(w.home.base_updates(&w.tests.id)[0]["to_commit"], json!(a2));

    // Both land as one squash before `tests` moved.
    let [s1]: [String; 1] = w
        .home
        .land(
            &w.repo,
            &[(
                "Add auth (#12)",
                &[("a.txt", Some("A1\n")), ("a2.txt", Some("A2\n"))],
            )],
        )
        .try_into()
        .unwrap();
    w.kk(&["ls"]).expect_ok();
    assert_eq!(w.row("auth")["arrived_how"], "landed");
    assert_eq!(
        w.home.base_updates(&w.tests.id),
        [json!({"shape": "move", "from_commit": w.a1, "to_commit": s1, "state": "waiting"})]
    );
    assert_eq!(w.due("tests")["state"], "done");
    assert_eq!(w.sits_on(&w.tests), s1);
    assert_eq!(w.own(&w.tests), ["B1"]);
    assert_eq!(read(&w.tests.workspace.join("a2.txt")), "A2\n");
    // Nothing of `auth` is left beneath it, so it waits for no one.
    let status = w.kk(&["status", "tests", "--json"]);
    status.expect_ok();
    assert!(!status.stdout.contains("behind"), "{}", status.stdout);
}

#[test]
fn a_stack_that_lands_as_one_squash_moves_only_the_top_childs_revision() {
    let w = world();
    let docs = w
        .home
        .add_child(&w.repo, &w.repo_id, "docs", &w.tests, &w.b1);
    w.home.finish(&docs, "c.txt", "C1");
    w.kk(&["ls"]).expect_ok();
    // `auth` and `tests` land together; `docs` did not.
    let [s1, t2]: [String; 2] = w
        .home
        .land(
            &w.repo,
            &[
                (
                    "Add auth and tests (#12)",
                    &[("a.txt", Some("A1\n")), ("b.txt", Some("B1\n"))],
                ),
                ("Add t2 (#13)", &[("t2.txt", Some("t2\n"))]),
            ],
        )
        .try_into()
        .unwrap();
    w.kk(&["ls"]).expect_ok();
    // Parents go first: once `auth` landed, `tests` could be tested, and it
    // landed in the same squash.
    assert_eq!(w.row("auth")["arrived_how"], "landed");
    assert_eq!(w.row("tests")["arrived_how"], "landed");
    assert!(w.home.base_updates(&w.tests.id).is_empty());
    assert_eq!(w.row("docs")["parent_id"], Value::Null);
    let told = w.home.events_of("parent_landed");
    let told: Vec<(String, String)> = told
        .iter()
        .map(|event| {
            let detail: Value = serde_json::from_str(event["detail"].as_str().unwrap()).unwrap();
            (
                event["thread_id"].as_str().unwrap().to_string(),
                detail["parent"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert_eq!(
        told,
        [
            (w.tests.id.clone(), "auth".to_string()),
            (docs.id.clone(), "tests".to_string())
        ]
    );

    assert_eq!(w.due("docs")["state"], "done");
    assert_eq!(w.sits_on(&docs), t2);
    assert_eq!(w.own(&docs), ["C1"]);
    let note = w.notes(&docs).pop().expect("a note, since t2.txt came");
    assert!(
        note.contains(&format!("moved from tests {} to trunk", short(&w.b1))),
        "{note}"
    );
    assert!(
        note.contains(&format!("tests landed on trunk as {}", short(&s1))),
        "{note}"
    );
}

#[test]
fn the_owner_says_the_parent_landed_and_the_child_moves_onto_that_commit() {
    let w = world();
    // The reviewer changed A1's line in the squash, so no test can tell.
    let [s1]: [String; 1] = w
        .home
        .land(
            &w.repo,
            &[("Add auth (#12)", &[("a.txt", Some("A1 (reviewed)\n"))])],
        )
        .try_into()
        .unwrap();
    w.kk(&["ls"]).expect_ok();
    assert_eq!(w.row("auth")["lifecycle"], "active");
    assert_eq!(w.row("tests")["parent_id"], json!(w.auth.id));

    w.kk(&["close", "auth", "--landed", "--as", &s1])
        .expect_ok();
    assert_eq!(w.row("auth")["arrived_how"], "landed");
    assert_eq!(w.row("tests")["parent_id"], Value::Null);
    assert_eq!(w.due("tests")["state"], "done");
    assert_eq!(w.sits_on(&w.tests), s1);
    // Only B1 moved, so the reviewer's line is what `tests` sees, with no
    // conflict.
    assert_eq!(w.own(&w.tests), ["B1"]);
    assert!(!w.conflicted(&w.home.commit(&w.tests.workspace, "@-")));
    assert_eq!(read(&w.tests.workspace.join("a.txt")), "A1 (reviewed)\n");
}

#[test]
fn a_child_in_a_turn_moves_at_its_end_and_the_next_prompt_has_the_note() {
    let w = world();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    let prompt = |agent: &LiveAgent| {
        context(
            &w.home
                .agent_hook(agent, "UserPromptSubmit", json!({"prompt": "go on"})),
        )
    };
    assert_eq!(prompt(&agent), None);
    let [_s1, t2]: [String; 2] = w
        .squash_auth(&[("Add t2 (#13)", &[("t2.txt", Some("t2\n"))])])
        .try_into()
        .unwrap();

    // The batch hook notices the landing, but a move onto trunk waits for
    // the end of the turn (`05-cascade.md#trunk`).
    let edit = json!({"tool_name": "Edit", "tool_input": {"file_path": "x"}});
    let batch = w
        .home
        .agent_hook(&agent, "PostToolBatch", json!({ "tool_calls": [edit] }));
    assert_eq!(context(&batch), None);
    assert_eq!(w.row("auth")["arrived_how"], "landed");
    assert_eq!(w.home.base_updates(&w.tests.id)[0]["state"], "waiting");
    assert_eq!(w.sits_on(&w.tests), w.a1);

    let stop = w.home.agent_hook(
        &agent,
        "Stop",
        json!({
            "stop_hook_active": false,
            "last_assistant_message": "done",
            "background_tasks": [],
        }),
    );
    // No conflict, so the turn ends and the note waits for the next prompt.
    assert_eq!(context(&stop), None);
    assert_eq!(w.home.base_updates(&w.tests.id)[0]["state"], "done");
    assert_eq!(w.sits_on(&w.tests), t2);
    let note = prompt(&agent).expect("the note");
    assert!(note.contains("auth landed on trunk"), "{note}");
    assert!(note.contains("Conflicts: none."), "{note}");
}

#[test]
fn a_child_keeps_every_unsaved_byte_when_it_moves_onto_trunk() {
    let w = world();
    // An edit in `@`, a new file, and a file too big for jj to save.
    std::fs::write(w.tests.workspace.join("b.txt"), "B1, edited\n").unwrap();
    std::fs::write(w.tests.workspace.join("new.txt"), "new\n").unwrap();
    let big: Vec<u8> = (0..2 * 1024 * 1024).map(|at| (at % 251) as u8).collect();
    std::fs::write(w.tests.workspace.join("big.bin"), &big).unwrap();
    let [s1]: [String; 1] = w.squash_auth(&[]).try_into().unwrap();
    w.kk(&["ls"]).expect_ok();

    w.home.kk_in(&w.tests.workspace, &["sync"]).expect_ok();
    assert_eq!(w.sits_on(&w.tests), s1);
    assert_eq!(read(&w.tests.workspace.join("b.txt")), "B1, edited\n");
    assert_eq!(read(&w.tests.workspace.join("new.txt")), "new\n");
    assert_eq!(
        std::fs::read(w.tests.workspace.join("big.bin")).unwrap(),
        big
    );
    assert_eq!(read(&w.tests.workspace.join("a.txt")), "A1\n");
}

#[test]
fn a_child_that_conflicts_with_trunk_is_conflicted_and_its_note_says_how_to_fix_it() {
    let w = world();
    // A teammate added a different `b.txt` on trunk after the squash.
    let [_s1, s2]: [String; 2] = w
        .squash_auth(&[("Add b (#13)", &[("b.txt", Some("from trunk\n"))])])
        .try_into()
        .unwrap();
    w.kk(&["ls"]).expect_ok();
    let done = w.due("tests");
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(done["conflicts"], json!(["b.txt"]));
    assert_eq!(w.sits_on(&w.tests), s2);
    let text = read(&w.tests.workspace.join("b.txt"));
    assert!(text.contains("B1") && text.contains("from trunk"), "{text}");
    let note = w.notes(&w.tests).pop().unwrap();
    assert!(note.contains("Conflicts: b.txt."), "{note}");
    assert!(note.contains("jj squash --into"), "{note}");
    let status = w.kk(&["status", "tests", "--json"]);
    assert!(
        status.json()["conditions"]
            .as_array()
            .unwrap()
            .contains(&json!("conflicted")),
        "{}",
        status.stdout
    );
}

#[test]
fn a_helper_proposed_into_a_parent_that_lands_is_active_again_and_moves_onto_trunk() {
    let w = world();
    w.home
        .write_config("[update]\nquiet_period = \"0s\"\n[arrive.parent]\napproval = \"human\"\n");
    // `tests` asks to fold into `auth`, and waits for the owner.
    w.home.write_db(|tx| {
        tx.execute(
            "UPDATE threads SET created_by = ?1 WHERE thread_id = ?2",
            [&w.auth.id, &w.tests.id],
        )
        .unwrap();
    });
    w.home
        .kk_env(
            &w.auth.workspace,
            &["close", "tests"],
            &[("KIKI_THREAD", &w.auth.id)],
        )
        .expect_ok();
    assert_eq!(w.row("tests")["lifecycle"], "proposed");

    // `auth` lands first, so there is nothing left to fold into.
    let [s1]: [String; 1] = w.squash_auth(&[]).try_into().unwrap();
    w.kk(&["ls"]).expect_ok();
    assert_eq!(w.row("auth")["arrived_how"], "landed");
    let tests = w.row("tests");
    assert_eq!(tests["lifecycle"], "active", "{tests:#}");
    assert_eq!(tests["parent_id"], Value::Null);
    let arrival = w
        .home
        .rows(&format!(
            "SELECT state, reason FROM arrivals WHERE thread_id = '{}'",
            w.tests.id
        ))
        .pop()
        .unwrap();
    assert_eq!(arrival["state"], "returned");
    assert!(
        arrival["reason"].as_str().unwrap().contains("auth"),
        "{arrival}"
    );
    assert_eq!(w.due("tests")["state"], "done");
    assert_eq!(w.sits_on(&w.tests), s1);
    assert_eq!(w.own(&w.tests), ["B1"]);
}

// Crash tests: `kk sync` in `tests` dies at a stop point of its move onto
// trunk. The next catch-up, which also looks for landings, finishes or
// undoes it. Every byte is still there, and `tests` is on A1 or on
// trunk, never between. `tests/update.rs` covers every stop point of an
// update; these cover the ones where the landing's own bookkeeping could
// get in the way.

fn crash_moving_onto_trunk(point: &str) {
    let w = world();
    std::fs::write(w.tests.workspace.join("b.txt"), "B1, edited\n").unwrap();
    // A second trunk commit gives the move a file to bring.
    let [_s1, t2]: [String; 2] = w
        .squash_auth(&[("Add t2 (#13)", &[("t2.txt", Some("t2\n"))])])
        .try_into()
        .unwrap();
    w.kk(&["ls"]).expect_ok();

    w.home.stop_at(point);
    let run = w.home.kk_in(&w.tests.workspace, &["sync"]);
    assert_eq!(run.signal, Some(libc::SIGKILL), "{point}: {run:?}");
    std::fs::remove_file(w.home.layout().stop_at()).ok();

    wait_for(
        &format!("{point}: the update to settle"),
        Duration::from_secs(10),
        || {
            w.kk(&["ls"]).expect_ok();
            w.home
                .rows("SELECT 1 FROM operations WHERE state IN ('running','undoing')")
                .is_empty()
                .then_some(())
        },
    );
    let state = w
        .home
        .rows("SELECT state FROM operations WHERE kind = 'update'")[0]["state"]
        .as_str()
        .unwrap()
        .to_string();
    match state.as_str() {
        "done" => assert_eq!(w.sits_on(&w.tests), t2, "{point}"),
        "undone" => {
            assert_eq!(w.sits_on(&w.tests), w.a1, "{point}");
            let waiting = w.home.base_updates(&w.tests.id);
            assert_eq!(waiting.last().unwrap()["to_commit"], json!(t2), "{point}");
            w.home.kk_in(&w.tests.workspace, &["sync"]).expect_ok();
            assert_eq!(w.sits_on(&w.tests), t2, "{point}");
        }
        other => panic!("{point}: the update is {other}"),
    }
    assert_eq!(
        read(&w.tests.workspace.join("b.txt")),
        "B1, edited\n",
        "{point}"
    );
    assert_eq!(read(&w.tests.workspace.join("a.txt")), "A1\n", "{point}");
    assert_eq!(read(&w.tests.workspace.join("t2.txt")), "t2\n", "{point}");
    assert_eq!(w.own(&w.tests).len(), 1, "{point}");
    // The landing is noticed once, and `tests` is never taken for landed.
    assert_eq!(w.home.events_of("landing_noticed").len(), 1, "{point}");
    assert_eq!(w.row("tests")["arrived_how"], Value::Null, "{point}");
    assert_eq!(w.row("tests")["synced_base"], json!(t2), "{point}");
}

#[test]
fn crash_after_the_save() {
    crash_moving_onto_trunk("update.save:after");
}

#[test]
fn crash_after_the_rebase() {
    crash_moving_onto_trunk("update.rebase:after");
}

#[test]
fn crash_halfway_through_the_swap() {
    crash_moving_onto_trunk("update.swap:half");
}

#[test]
fn crash_before_the_finish() {
    crash_moving_onto_trunk("update.finish:before");
}
