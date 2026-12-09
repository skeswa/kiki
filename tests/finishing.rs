//! Asking for finished work at `Stop`, end to end: the rows of "Finishing
//! and bases" in `docs/reference/book/14-testing.md` that end a turn, and
//! the `outcome` field of `docs/reference/book/09-commands.md#output-for-scripts`.
//!
//! The agent is a stand-in ([`Home::live_agent`]) whose hooks the test
//! sends through the real `kk hook`. That `Stop` text continues a turn
//! comes from each harness's documentation, as the book reads it; neither
//! real program has proven it yet.

use crate::support;

use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Value, json};
use support::{Home, LiveAgent, Thread, context};

/// A repo `app` with `auth` on trunk, which finished A1. Updates need no
/// quiet period.
struct World {
    home: Home,
    repo: PathBuf,
    repo_id: String,
    auth: Thread,
    a1: String,
}

fn world() -> World {
    let (home, (repo, repo_id, auth, a1)) = Home::prepared("finishing", |home| {
        let repo = std::fs::canonicalize(home.repo("app")).unwrap();
        let repo_id = home.register(&repo);
        let auth = home.add_thread(&repo, &repo_id, "auth");
        let a1 = home.finish(&auth, "a1.txt", "A1");
        home.write_config("[update]\nquiet_period = \"0s\"\n");
        (repo, repo_id, auth, a1)
    });
    World {
        home,
        repo,
        repo_id,
        auth,
        a1,
    }
}

impl World {
    /// Adds `tests` on A1, as a plain child of `auth`.
    fn child(&self) -> Thread {
        self.home
            .add_child(&self.repo, &self.repo_id, "tests", &self.auth, &self.a1)
    }

    /// Adds `tests` on A1, as a helper that `auth`'s agent made.
    fn helper(&self) -> Thread {
        let tests = self.child();
        self.home.write_db(|tx| {
            tx.execute(
                "UPDATE threads SET created_by = ?1 WHERE thread_id = ?2",
                [&self.auth.id, &tests.id],
            )
            .unwrap();
        });
        tests
    }

    /// The thread as `kk status --json` shows it.
    fn status(&self, thread: &Thread) -> Value {
        self.home
            .kk_in(&self.repo, &["status", &thread.slug, "--json"])
            .json()
    }

    /// The thread's asks to finish, oldest first.
    fn asks(&self, thread: &Thread) -> Vec<Value> {
        self.home.rows(&format!(
            "SELECT attempts, given_at IS NOT NULL AS given, seen_at IS NOT NULL AS seen
             FROM notes WHERE thread_id = '{}' AND kind = 'finish'
             ORDER BY created_at, rowid",
            thread.id
        ))
    }
}

fn prompt(home: &Home, agent: &LiveAgent) -> support::Run {
    home.agent_hook(agent, "UserPromptSubmit", json!({"prompt": "go on"}))
}

fn stop(home: &Home, agent: &LiveAgent, continued: bool) -> support::Run {
    home.agent_hook(
        agent,
        "Stop",
        json!({
            "stop_hook_active": continued,
            "last_assistant_message": "stopping here",
            "background_tasks": [],
        }),
    )
}

/// The session row's turn, as kiki recorded it.
fn turn(home: &Home, agent: &LiveAgent) -> Value {
    home.rows(&format!(
        "SELECT turn FROM sessions WHERE session_id = '{}'",
        agent.session_id
    ))[0]["turn"]
        .clone()
}

fn conditions(shown: &Value) -> Vec<String> {
    shown["conditions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|word| word.as_str().unwrap().to_string())
        .collect()
}

#[test]
fn unfinished_work_with_a_child_is_asked_once_then_the_turn_ends_blocked() {
    let w = world();
    let _tests = w.child();
    let agent = w.home.live_agent(&w.auth, "claude-code");
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    // The agent edits two files and runs no jj command, so only the
    // `Stop` hook's own snapshot can see them.
    std::fs::write(w.auth.workspace.join("login.rs"), "fn login() {}\n").unwrap();
    std::fs::write(w.auth.workspace.join("a1.txt"), "changed\n").unwrap();

    // The first `Stop` continues the turn with one note.
    let note = context(&stop(&w.home, &agent, false)).expect("the ask at Stop");
    assert_eq!(note.matches("[kiki note").count(), 1, "{note}");
    assert!(
        note.contains("the thread auth has unfinished work: 2 files (a1.txt, login.rs)"),
        "{note}"
    );
    assert!(
        note.contains("Its child threads use only finished work."),
        "{note}"
    );
    assert!(note.contains("kk done -m"), "{note}");
    assert!(note.contains("or say why it is not finished yet"), "{note}");
    // Kiki records the turn as going on before it answers, and knows the
    // continued turn is its own.
    assert_eq!(turn(&w.home, &agent), "working");
    assert_eq!(w.home.events_of("turn_continued").len(), 1);
    assert_eq!(
        w.asks(&w.auth),
        [json!({"attempts": 1, "given": 1, "seen": 0})]
    );
    // While the agent may be finishing, the thread is not shown as
    // unfinished.
    let asked = w.status(&w.auth);
    assert_eq!(asked["agent"], "working");
    assert!(!conditions(&asked).contains(&"unfinished".to_string()));
    assert_eq!(asked["unfinished_files"], 2);
    let listed = w.home.kk_in(&w.repo, &["ls"]);
    assert!(
        listed.stdout.contains("asked to finish 2 files"),
        "{}",
        listed.stdout
    );

    // The answer ends with a second `Stop`. Kiki lets it end, and the
    // thread shows `unfinished, 2 files`.
    assert_eq!(context(&stop(&w.home, &agent, true)), None);
    let ended = w.status(&w.auth);
    assert!(conditions(&ended).contains(&"unfinished".to_string()));
    assert_eq!(ended["unfinished_files"], 2);
    // It stopped with the work unfinished after being asked: it gave up.
    assert_eq!(ended["outcome"], "blocked");
    assert_eq!(ended["agent"], "blocked");
    let blocked = w.home.events_of("agent_blocked");
    assert_eq!(blocked.len(), 1, "{blocked:?}");
    assert_eq!(blocked[0]["level"], "loud");
    let detail: Value = serde_json::from_str(blocked[0]["detail"].as_str().unwrap()).unwrap();
    assert_eq!(
        detail["why"],
        "asked to finish, it stopped with 2 files of unfinished work"
    );
    assert!(w.home.events_of("continued_elsewhere").is_empty());
    let listed = w.home.kk_in(&w.repo, &["ls"]);
    assert!(
        listed.stdout.contains("2 files unfinished"),
        "{}",
        listed.stdout
    );

    // The next prompt clears the sign, and is asked again.
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    assert_eq!(w.status(&w.auth)["agent"], "working");
    assert!(context(&stop(&w.home, &agent, false)).is_some());
    assert_eq!(w.asks(&w.auth).len(), 2);
}

#[test]
fn a_thread_with_no_child_is_not_asked_but_a_helper_is() {
    let w = world();
    let agent = w.home.live_agent(&w.auth, "claude-code");
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    std::fs::write(w.auth.workspace.join("login.rs"), "fn login() {}\n").unwrap();
    assert_eq!(context(&stop(&w.home, &agent, false)), None);
    assert!(w.asks(&w.auth).is_empty());
    let shown = w.status(&w.auth);
    assert_eq!(shown["outcome"], "done");
    assert_eq!(shown["agent"], "finished");

    // Once it is asked to arrive, its work matters to someone else, so it
    // is asked. (`kk close` refuses unfinished work, so this is rare.)
    w.home.write_db(|tx| {
        tx.execute(
            "UPDATE threads SET lifecycle = 'proposed' WHERE thread_id = ?1",
            [&w.auth.id],
        )
        .unwrap();
    });
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    let note = context(&stop(&w.home, &agent, false)).expect("the ask");
    assert!(
        note.contains("It was asked to arrive, and only finished work arrives."),
        "{note}"
    );
    drop(agent);

    // A helper is asked even with no child of its own.
    let tests = w.helper();
    let helper = w.home.live_agent(&tests, "claude-code");
    assert_eq!(context(&prompt(&w.home, &helper)), None);
    std::fs::write(tests.workspace.join("cart.rs"), "fn cart() {}\n").unwrap();
    let note = context(&stop(&w.home, &helper, false)).expect("the ask");
    assert!(
        note.contains("the thread tests has unfinished work: 1 file (cart.rs)"),
        "{note}"
    );
    assert!(
        note.contains("Its parent thread uses only finished work."),
        "{note}"
    );
}

#[test]
fn an_ask_with_no_hook_since_shows_unfinished_after_ask_timeout() {
    let w = world();
    let tests = w.helper();
    let agent = w.home.live_agent(&tests, "claude-code");
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    std::fs::write(tests.workspace.join("cart.rs"), "fn cart() {}\n").unwrap();
    assert!(context(&stop(&w.home, &agent, false)).is_some());

    w.home.advance_clock(Duration::from_secs(9 * 60));
    let waiting = w.status(&tests);
    assert!(!conditions(&waiting).contains(&"unfinished".to_string()));
    assert_eq!(waiting["agent"], "working");

    w.home.advance_clock(Duration::from_secs(2 * 60));
    let shown = w.status(&tests);
    assert!(conditions(&shown).contains(&"unfinished".to_string()));
    assert_eq!(shown["unfinished_files"], 1);
}

#[test]
fn an_ask_leaves_the_update_waiting_and_the_answer_s_stop_runs_it() {
    let w = world();
    let tests = w.helper();
    let agent = w.home.live_agent(&tests, "claude-code");
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    std::fs::write(tests.workspace.join("cart.rs"), "fn cart() {}\n").unwrap();
    let a2 = w.home.finish(&w.auth, "a2.txt", "A2");

    // `Stop` would be a safe moment, but kiki asks first.
    assert!(context(&stop(&w.home, &agent, false)).is_some());
    assert_eq!(w.home.base_updates(&tests.id)[0]["state"], "waiting");
    assert!(!tests.workspace.join("a2.txt").exists());

    // The agent finishes its work, and its turn ends again. That `Stop`
    // asks nothing and runs the update.
    w.home
        .kk_env(
            &tests.workspace,
            &["done", "-m", "Add the cart"],
            &[("KIKI_THREAD", &tests.id)],
        )
        .expect_ok();
    assert_eq!(context(&stop(&w.home, &agent, true)), None);
    assert_eq!(w.home.base_updates(&tests.id)[0]["state"], "done");
    assert!(tests.workspace.join("a2.txt").is_file());
    let shown = w.status(&tests);
    assert_eq!(shown["outcome"], "done");
    assert_eq!(shown["agent"], "finished");
    assert_eq!(shown["synced_base"], json!(a2));
    assert!(!conditions(&shown).contains(&"unfinished".to_string()));
    assert_eq!(
        w.asks(&tests),
        [json!({"attempts": 1, "given": 1, "seen": 1})]
    );
}

#[test]
fn ask_attempts_counts_asks_for_each_prompt() {
    let w = world();
    let tests = w.helper();
    w.home
        .write_config("[update]\nquiet_period = \"0s\"\n\n[done]\nask_attempts = 2\n");
    let agent = w.home.live_agent(&tests, "claude-code");
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    std::fs::write(tests.workspace.join("cart.rs"), "fn cart() {}\n").unwrap();

    assert!(context(&stop(&w.home, &agent, false)).is_some());
    assert!(context(&stop(&w.home, &agent, true)).is_some());
    assert_eq!(context(&stop(&w.home, &agent, true)), None);
    assert_eq!(w.asks(&tests)[0]["attempts"], 2);
    assert_eq!(w.status(&tests)["outcome"], "blocked");

    // A new prompt may be asked twice again.
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    assert!(context(&stop(&w.home, &agent, false)).is_some());
    assert_eq!(w.asks(&tests).len(), 2);

    // With `ask_attempts = 0`, kiki never asks. The turn it asked in ends
    // as before; in the next one, the agent did not give up.
    w.home
        .write_config("[update]\nquiet_period = \"0s\"\n\n[done]\nask_attempts = 0\n");
    assert_eq!(context(&stop(&w.home, &agent, true)), None);
    assert_eq!(w.status(&tests)["outcome"], "blocked");
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    assert_eq!(context(&stop(&w.home, &agent, false)), None);
    assert_eq!(w.asks(&tests).len(), 2);
    assert_eq!(w.status(&tests)["outcome"], "done");
}

#[test]
fn codex_reading_the_ask_as_a_new_prompt_does_not_loop() {
    let w = world();
    let tests = w.helper();
    let agent = w.home.live_agent(&tests, "codex");
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    std::fs::write(tests.workspace.join("cart.rs"), "fn cart() {}\n").unwrap();

    // Codex continues a turn with `decision: "block"`, and its reason
    // becomes a new prompt.
    let run = stop(&w.home, &agent, false);
    let out: Value = serde_json::from_str(&run.stdout).unwrap();
    assert_eq!(out["decision"], "block");
    let reason = out["reason"].as_str().unwrap();
    assert!(reason.contains("kk done -m"), "{reason}");

    // That prompt keeps the old prompt's count, so the next `Stop` lets the
    // turn end.
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    assert_eq!(context(&stop(&w.home, &agent, true)), None);
    assert_eq!(w.asks(&tests).len(), 1);
    assert_eq!(w.status(&tests)["outcome"], "blocked");
}

/// The parent's newest note about its child's turn.
fn child_result(w: &World) -> String {
    let rows = w.home.rows(&format!(
        "SELECT text FROM notes WHERE thread_id = '{}' AND kind = 'child_result'
         ORDER BY created_at DESC, rowid DESC LIMIT 1",
        w.auth.id
    ));
    rows[0]["text"].as_str().unwrap().to_string()
}

/// The `why` that kiki stored with the thread's outcome.
fn stored_why(w: &World, thread: &Thread) -> Value {
    w.home.rows(&format!(
        "SELECT json_extract(result, '$.why') AS why FROM threads WHERE thread_id = '{}'",
        thread.id
    ))[0]["why"]
        .clone()
}

#[test]
fn a_turn_that_a_harness_error_ends_is_blocked_with_the_error_as_why() {
    let w = world();
    let tests = w.helper();
    let agent = w.home.live_agent(&tests, "claude-code");
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    assert_eq!(context(&stop(&w.home, &agent, false)), None);
    assert_eq!(w.status(&tests)["outcome"], "done");

    // The next turn ends in an error from the model service. Each turn's
    // result is named by its time, so the clock moves on.
    w.home.advance_clock(Duration::from_secs(1));
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    w.home
        .agent_hook(&agent, "StopFailure", json!({"error": "server_error"}))
        .expect_ok();
    assert_eq!(w.status(&tests)["outcome"], "blocked");
    assert_eq!(
        stored_why(&w, &tests),
        "the turn ended with an error: server_error"
    );
    // The parent hears why, and not the last turn's message.
    let note = child_result(&w);
    assert!(
        note.contains("ended its turn: blocked. Why: the turn ended with an error: server_error."),
        "{note}"
    );
    assert!(!note.contains("stopping here"), "{note}");

    // The outcome stays until a turn ends again, even after the next
    // prompt clears the agent's sign.
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    let shown = w.status(&tests);
    assert_eq!(shown["agent"], "working");
    assert_eq!(shown["outcome"], "blocked");
    assert_eq!(context(&stop(&w.home, &agent, false)), None);
    assert_eq!(w.status(&tests)["outcome"], "done");
    assert_eq!(stored_why(&w, &tests), Value::Null);
}

#[test]
fn a_turn_that_ends_at_a_usage_limit_with_no_handoff_is_blocked() {
    let w = world();
    let tests = w.helper();
    let agent = w.home.live_agent(&tests, "claude-code");
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    w.home
        .agent_hook(&agent, "StopFailure", json!({"error": "rate_limit"}))
        .expect_ok();
    assert_eq!(w.status(&tests)["outcome"], "blocked");
    assert_eq!(stored_why(&w, &tests), "the turn ended at a usage limit");
    let note = child_result(&w);
    assert!(
        note.contains("blocked. Why: the turn ended at a usage limit."),
        "{note}"
    );
}

#[test]
fn a_conflict_wins_over_a_harness_error() {
    let w = world();
    let tests = w.child();
    let agent = w.home.live_agent(&tests, "claude-code");
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    w.home.write_db(|tx| {
        tx.execute(
            "UPDATE threads SET conflicted = 1 WHERE thread_id = ?1",
            [&tests.id],
        )
        .unwrap();
    });
    w.home
        .agent_hook(&agent, "StopFailure", json!({"error": "server_error"}))
        .expect_ok();
    // The agent is still `blocked`, but the stored outcome is `conflicted`.
    assert!(child_result(&w).contains("ended its turn: conflicted."));
    assert_eq!(
        w.home.rows(&format!(
            "SELECT json_extract(result, '$.outcome') AS outcome FROM threads
             WHERE thread_id = '{}'",
            tests.id
        ))[0]["outcome"],
        "conflicted"
    );
}

#[test]
fn an_update_that_leaves_a_conflict_at_stop_stores_the_outcome_conflicted() {
    let w = world();
    let tests = w.child();
    w.home.finish(&tests, "b1.txt", "B1");
    let agent = w.home.live_agent(&tests, "claude-code");
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    assert_eq!(context(&stop(&w.home, &agent, false)), None);
    assert_eq!(w.status(&tests)["outcome"], "done");

    // `tests` and `auth` change the same line, so the update conflicts.
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    std::fs::write(tests.workspace.join("a1.txt"), "tests' line\n").unwrap();
    w.home.jj(&tests.workspace, &["commit", "-m", "B2"]);
    std::fs::write(w.auth.workspace.join("a1.txt"), "auth's line\n").unwrap();
    w.home.jj(&w.auth.workspace, &["commit", "-m", "A2"]);

    let note = context(&stop(&w.home, &agent, false)).expect("the conflict note");
    assert!(note.contains("Conflicts: a1.txt."), "{note}");
    let shown = w.status(&tests);
    assert_eq!(shown["outcome"], "conflicted");
    assert_eq!(shown["agent"], "working");
}

#[test]
fn a_stop_hook_killed_while_it_asks_asks_again_at_the_next_stop() {
    for point in ["note.take:before", "note.give:before"] {
        let w = world();
        let tests = w.helper();
        let agent = w.home.live_agent(&tests, "claude-code");
        assert_eq!(context(&prompt(&w.home, &agent)), None);
        std::fs::write(tests.workspace.join("cart.rs"), "fn cart() {}\n").unwrap();

        // The hook stores the ask, then dies before it prints. The harness
        // saw no answer, so the turn ended without the note.
        w.home.stop_at(point);
        let killed = stop(&w.home, &agent, false);
        assert_eq!(killed.signal, Some(libc::SIGKILL), "{point}: {killed:?}");
        assert!(killed.stdout.is_empty());
        assert_eq!(w.asks(&tests)[0]["given"], 0, "{point}");

        // The ask is still open, so the next prompt keeps its count. Its
        // `Stop` gives the note that was never printed (provisional answer
        // to issue #5), and the `Stop` after that lets the turn end.
        assert_eq!(context(&prompt(&w.home, &agent)), None);
        let note = context(&stop(&w.home, &agent, false)).expect("the ask again");
        assert!(note.contains("cart.rs"), "{point}: {note}");
        assert_eq!(context(&stop(&w.home, &agent, true)), None, "{point}");
        assert_eq!(w.asks(&tests).len(), 1, "{point}");
        assert_eq!(w.status(&tests)["outcome"], "blocked", "{point}");
    }
}

/// Sets a file or folder's permission bits.
fn set_mode(path: &std::path::Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// Codex's sandbox lets an agent write only in its own folder
/// (`13-architecture/harness-adapter.md#finishing-work-in-the-sandbox`).
/// The test plays it by making kiki's state folder read-only for the one
/// `kk done` call. The command leaves a request file, and the `Stop` hook,
/// which runs outside the sandbox, carries it out. The request file is in
/// no commit.
#[test]
fn in_a_sandbox_kk_done_leaves_a_request_that_the_stop_hook_carries_out() {
    let w = world();
    let tests = w.helper();
    let agent = w.home.live_agent(&tests, "codex");
    std::fs::write(tests.workspace.join("cart.rs"), "fn cart() {}\n").unwrap();

    let state = w.home.state_dir();
    let db = state.join("state.db");
    set_mode(&db, 0o444);
    set_mode(&state, 0o555);
    let run = w.home.kk_env(
        &tests.workspace,
        &["done", "-m", "Add the cart"],
        &[("KIKI_THREAD", &tests.id)],
    );
    set_mode(&state, 0o755);
    set_mode(&db, 0o644);
    run.expect_ok();
    assert!(run.stdout.contains("when this turn ends"), "{}", run.stdout);
    let request = tests.workspace.join(".kk-request.json");
    assert!(request.is_file());

    let run = stop(&w.home, &agent, false);
    run.expect_ok();
    assert!(!request.exists());
    // The work is finished, so the hook did not ask for it.
    assert!(!run.stdout.contains("kk done -m"), "{}", run.stdout);
    let finished = w.home.jj(
        &tests.workspace,
        &["log", "--no-graph", "-r", "@-", "-T", "description"],
    );
    assert_eq!(finished.trim(), "Add the cart");
    let files = w.home.jj(&tests.workspace, &["file", "list", "-r", "@-"]);
    assert!(files.contains("cart.rs"), "{files}");
    assert!(!files.contains(".kk-request"), "{files}");
    let exclude = std::fs::read_to_string(w.repo.join(".git/info/exclude")).unwrap();
    assert!(exclude.contains("/.kk-request.json*"), "{exclude}");
    assert_eq!(w.home.events_of("done_request").len(), 1);
}

/// Outside a sandbox, the owner's `kk done` that cannot write is an
/// error, not a request.
#[test]
fn the_owners_kk_done_that_cannot_write_leaves_no_request() {
    let w = world();
    let tests = w.helper();
    std::fs::write(tests.workspace.join("cart.rs"), "fn cart() {}\n").unwrap();
    let state = w.home.state_dir();
    let db = state.join("state.db");
    set_mode(&db, 0o444);
    set_mode(&state, 0o555);
    let run = w
        .home
        .kk_in(&tests.workspace, &["done", "-m", "Add the cart"]);
    set_mode(&state, 0o755);
    set_mode(&db, 0o644);
    assert_ne!(run.code, Some(0), "{run:?}");
    assert!(!tests.workspace.join(".kk-request.json").exists());
}
