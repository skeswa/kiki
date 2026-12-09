//! Notes, end to end: the note half of "Notes and wakes" in
//! `docs/reference/book/14-testing.md`, and the note rows of the crash
//! table in `docs/reference/book/05-cascade.md#when-something-crashes`.
//!
//! A note may be given more than once. The agent is a stand-in
//! ([`Home::live_agent`]) whose hooks the test sends through the real
//! `kk hook`. What each harness does with a hook's answer comes from its
//! documentation, as the book reads it; none of it is proven against the
//! real programs yet.

use crate::support;

use std::path::PathBuf;

use serde_json::{Value, json};
use support::{Home, LiveAgent, Thread, context};

/// A repo `app` with `auth` on trunk, which finished A1, and its child
/// `tests` on A1, which finished B1. A folder counts as quiet at once.
struct World {
    home: Home,
    repo: PathBuf,
    auth: Thread,
    tests: Thread,
    a1: String,
}

fn world() -> World {
    let (home, (repo, auth, tests, a1)) = Home::prepared("notes", |home| {
        let repo = std::fs::canonicalize(home.repo("app")).unwrap();
        let repo_id = home.register(&repo);
        let auth = home.add_thread(&repo, &repo_id, "auth");
        let a1 = home.finish(&auth, "a1.txt", "A1");
        let tests = home.add_child(&repo, &repo_id, "tests", &auth, &a1);
        home.finish(&tests, "b1.txt", "B1");
        home.write_config("[update]\nquiet_period = \"0s\"\n");
        (repo, auth, tests, a1)
    });
    World {
        home,
        repo,
        auth,
        tests,
        a1,
    }
}

impl World {
    /// `tests` changes the line of `a1.txt` that `auth` then changes too,
    /// so the next update of `tests` leaves a conflict. Returns A2.
    fn conflicting_a2(&self) -> String {
        std::fs::write(self.tests.workspace.join("a1.txt"), "tests' line\n").unwrap();
        self.home.jj(&self.tests.workspace, &["commit", "-m", "B2"]);
        std::fs::write(self.auth.workspace.join("a1.txt"), "auth's line\n").unwrap();
        self.home.jj(&self.auth.workspace, &["commit", "-m", "A2"]);
        self.home.commit(&self.auth.workspace, "@-")
    }

    /// The notes of `tests`, oldest first.
    fn notes(&self) -> Vec<Value> {
        self.home.rows(&format!(
            "SELECT kind, cause, attempts, given_session, given_at IS NOT NULL AS given,
                    seen_at IS NOT NULL AS seen, gave_up_at IS NOT NULL AS gave_up
             FROM notes WHERE thread_id = '{}' ORDER BY created_at, rowid",
            self.tests.id
        ))
    }
}

fn prompt(home: &Home, agent: &LiveAgent) -> support::Run {
    home.agent_hook(agent, "UserPromptSubmit", json!({"prompt": "go on"}))
}

fn batch(home: &Home, agent: &LiveAgent) -> support::Run {
    home.agent_hook(
        agent,
        "PostToolBatch",
        json!({"tool_calls": [{"tool_name": "Edit", "tool_input": {"file_path": "x"}}]}),
    )
}

fn stop(home: &Home, agent: &LiveAgent, continued: bool) -> support::Run {
    home.agent_hook(
        agent,
        "Stop",
        json!({
            "stop_hook_active": continued,
            "last_assistant_message": "done",
            "background_tasks": [],
        }),
    )
}

fn session_start(home: &Home, agent: &LiveAgent, source: &str) -> support::Run {
    home.agent_hook(agent, "SessionStart", json!({ "source": source }))
}

/// The session row's turn, as kiki recorded it.
fn turn(home: &Home, agent: &LiveAgent) -> Value {
    home.rows(&format!(
        "SELECT turn FROM sessions WHERE session_id = '{}'",
        agent.session_id
    ))[0]["turn"]
        .clone()
}

#[test]
fn a_batch_update_with_a_conflict_gives_one_note_that_says_how_to_fix_it() {
    let w = world();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    let a2 = w.conflicting_a2();

    let note = context(&batch(&w.home, &agent)).expect("the note in the batch hook's answer");
    assert!(
        note.contains(&format!(
            "The base of this thread moved from auth {} to auth {}.",
            &w.a1[..8],
            &a2[..8]
        )),
        "{note}"
    );
    assert!(
        note.contains("These files changed on disk: a1.txt."),
        "{note}"
    );
    assert!(note.contains("Conflicts: a1.txt."), "{note}");
    let conflicted = w.home.jj(
        &w.tests.workspace,
        &[
            "log",
            "--no-graph",
            "-r",
            "conflicts() & ::@ ~ @",
            "-T",
            "commit_id",
        ],
    );
    assert!(
        note.contains(&format!("jj squash --into {}", &conflicted.trim()[..8])),
        "{note}"
    );
    assert_eq!(note.matches("[kiki note").count(), 1, "{note}");
    // One note for each base that left conflicts.
    assert_eq!(
        w.notes(),
        [json!({"kind": "conflict", "cause": a2, "attempts": 1,
                "given_session": agent.session_id, "given": 1, "seen": 0, "gave_up": 0})]
    );

    // The next hook of the session shows that the agent went on: the note
    // is seen and not given again, not even at `Stop`.
    assert_eq!(context(&batch(&w.home, &agent)), None);
    assert_eq!(w.notes()[0]["seen"], 1);
    assert_eq!(context(&stop(&w.home, &agent, false)), None);
    assert_eq!(w.notes()[0]["attempts"], 1);
}

#[test]
fn a_note_comes_again_after_a_clear_and_after_the_harness_crashes_and_restarts() {
    let w = world();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    let a2 = w.home.finish(&w.auth, "a2.txt", "A2");
    let given = context(&batch(&w.home, &agent)).expect("the note");
    assert!(given.contains(&format!("to auth {}", &a2[..8])), "{given}");

    // `/clear` starts a new conversation in the same process. It gets the
    // unseen note again, after the session-start text.
    let cleared = context(&session_start(&w.home, &agent, "clear")).expect("the start text");
    assert!(cleared.starts_with("This session runs in the kiki thread tests."));
    assert!(cleared.contains(&given), "{cleared}");
    assert_eq!(w.notes()[0]["attempts"], 2);

    // The harness dies before any later hook. Catch-up sees the run end.
    let old_session = agent.session_id.clone();
    drop(agent);
    w.home.kk_in(&w.repo, &["ls"]).expect_ok();
    let ended = w.home.rows(&format!(
        "SELECT state FROM sessions WHERE session_id = '{old_session}'"
    ));
    assert_eq!(ended[0]["state"], "ended");

    // The next run's session start gives the note again.
    let again = w.home.live_agent(&w.tests, "claude-code");
    let started = context(&session_start(&w.home, &again, "startup")).expect("the start text");
    assert!(started.contains(&given), "{started}");
    assert_eq!(w.notes()[0]["given_session"], json!(again.session_id));
    assert_eq!(w.notes()[0]["attempts"], 3);
    // Its first prompt shows that the agent went on.
    assert_eq!(context(&prompt(&w.home, &again)), None);
    assert_eq!(w.notes()[0]["seen"], 1);
}

#[test]
fn after_three_tries_the_note_is_not_given_and_the_owner_is_told() {
    let w = world();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    w.home.finish(&w.auth, "a2.txt", "A2");

    // Three batch hooks each take the note and die before they print it.
    for attempt in 1..=3 {
        w.home.stop_at("note.give:before");
        let killed = batch(&w.home, &agent);
        assert_eq!(killed.signal, Some(libc::SIGKILL), "{killed:?}");
        assert!(killed.stdout.is_empty());
        let row = &w.notes()[0];
        assert_eq!(
            (row["attempts"].clone(), row["given"].clone()),
            (json!(attempt), json!(0))
        );
    }
    assert_eq!(w.home.base_updates(&w.tests.id)[0]["state"], "done");

    // The fourth chance gives nothing, and raises a loud event, which the
    // watcher turns into a notification (tests/watch.rs).
    assert_eq!(context(&batch(&w.home, &agent)), None);
    assert_eq!(w.notes()[0]["gave_up"], 1);
    let failed = w.home.events_of("delivery_failed");
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_eq!(failed[0]["level"], "loud");
    let detail: Value = serde_json::from_str(failed[0]["detail"].as_str().unwrap()).unwrap();
    assert_eq!(detail["attempts"], 3);
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    assert_eq!(w.home.events_of("delivery_failed").len(), 1);

    // `kk status` still shows it.
    let status = w.home.kk_in(&w.repo, &["status", "tests"]);
    status.expect_ok();
    assert!(
        status
            .stdout
            .contains("waiting   0 messages and 1 note (1 not delivered after every try"),
        "{}",
        status.stdout
    );
    let json = w.home.kk_in(&w.repo, &["status", "tests", "--json"]).json();
    assert_eq!(json["notes_waiting"], 1);
}

/// An update at `Stop` leaves a conflict in an autonomous thread run by
/// `harness`: the turn goes on with the note. One test for each harness,
/// so they run in parallel.
fn stop_with_conflicts_continues_the_turn(harness: &str) {
    let w = world();
    let agent = w.home.live_agent(&w.tests, harness);
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    w.conflicting_a2();

    let run = stop(&w.home, &agent, false);
    let note = context(&run).unwrap_or_else(|| panic!("{harness}: the note"));
    assert!(note.contains("Conflicts: a1.txt."), "{harness}: {note}");
    let out: Value = serde_json::from_str(&run.stdout).unwrap();
    match harness {
        // Claude Code: text at `Stop` continues the turn.
        "claude-code" => assert_eq!(out["hookSpecificOutput"]["hookEventName"], "Stop"),
        // Codex: a block continues it, and the reason is the prompt.
        _ => assert_eq!(out["decision"], "block"),
    }
    // Kiki recorded the turn as working before the text went out, so
    // the agent never looks idle.
    assert_eq!(turn(&w.home, &agent), "working", "{harness}");
    assert_eq!(w.home.events_of("turn_continued").len(), 1, "{harness}");
    // The owner hears of the conflict at once, loudly.
    let loud = w.home.events_of("conflicted");
    assert_eq!(loud.len(), 1, "{harness}");
    assert_eq!(loud[0]["level"], "loud");

    // The continued turn ends again: the note was seen, nothing more
    // is said, and kiki knows it continued the turn itself.
    assert_eq!(context(&stop(&w.home, &agent, true)), None, "{harness}");
    assert_eq!(w.notes()[0]["seen"], 1, "{harness}");
    assert!(w.home.events_of("turn_continued_elsewhere").is_empty());
}

#[test]
fn an_update_at_claude_codes_stop_with_conflicts_continues_the_turn_with_its_note() {
    stop_with_conflicts_continues_the_turn("claude-code");
}

#[test]
fn an_update_at_codexs_stop_with_conflicts_continues_the_turn_with_its_note() {
    stop_with_conflicts_continues_the_turn("codex");
}

#[test]
fn a_guarded_threads_conflict_note_at_stop_waits_for_the_next_prompt() {
    let w = world();
    w.home.write_db(|tx| {
        tx.execute(
            "UPDATE threads SET mode = 'guarded' WHERE thread_id = ?1",
            [&w.tests.id],
        )
        .unwrap();
    });
    let agent = w.home.live_agent(&w.tests, "claude-code");
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    w.conflicting_a2();

    // The update runs at `Stop` and leaves a conflict, but a guarded
    // thread's turn is not continued (`05-cascade.md#conflicts`).
    assert_eq!(context(&stop(&w.home, &agent, false)), None);
    assert_eq!(turn(&w.home, &agent), "finished");
    assert!(w.home.events_of("turn_continued").is_empty());
    assert_eq!(w.home.base_updates(&w.tests.id)[0]["state"], "done");
    // The owner is told now, and the agent with its next prompt.
    assert_eq!(w.home.events_of("conflicted").len(), 1);
    let note = context(&prompt(&w.home, &agent)).expect("the note");
    assert!(note.contains("Conflicts: a1.txt."), "{note}");
}

#[test]
fn an_update_at_stop_without_conflicts_waits_for_the_next_prompt() {
    let w = world();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    let a2 = w.home.finish(&w.auth, "a2.txt", "A2");
    assert_eq!(context(&stop(&w.home, &agent, false)), None);
    assert_eq!(turn(&w.home, &agent), "finished");
    assert!(w.home.events_of("turn_continued").is_empty());
    let note = context(&prompt(&w.home, &agent)).expect("the note");
    assert!(note.contains(&format!("to auth {}", &a2[..8])), "{note}");
}

#[test]
fn a_hook_killed_after_its_update_loses_nothing_and_stop_gives_the_note() {
    let w = world();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    let a2 = w.home.finish(&w.auth, "a2.txt", "A2");

    // The batch hook moves the files and stores the note, then dies.
    w.home.stop_at("note.take:before");
    let killed = batch(&w.home, &agent);
    assert_eq!(killed.signal, Some(libc::SIGKILL), "{killed:?}");
    assert_eq!(w.home.base_updates(&w.tests.id)[0]["state"], "done");
    assert!(w.tests.workspace.join("a2.txt").is_file());
    assert_eq!(w.notes()[0]["attempts"], 0);

    // The agent never had it, so the end of the turn gives it and
    // continues the turn (D-0033).
    let note = context(&stop(&w.home, &agent, false)).expect("the note at Stop");
    assert!(note.contains(&format!("to auth {}", &a2[..8])), "{note}");
    assert_eq!(turn(&w.home, &agent), "working");
    assert_eq!(context(&stop(&w.home, &agent, true)), None);
    assert_eq!(w.notes()[0]["seen"], 1);
}

#[test]
fn a_note_continues_a_turn_at_most_once_and_then_the_owner_is_told() {
    let w = world();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    w.home.finish(&w.auth, "a2.txt", "A2");

    // A batch hook moves the files and dies before it takes the note.
    w.home.stop_at("note.take:before");
    let killed = batch(&w.home, &agent);
    assert_eq!(killed.signal, Some(libc::SIGKILL), "{killed:?}");

    // The `Stop` hook continues the turn with the note, prints it, and
    // dies before it records that it did.
    w.home.stop_at("note.give:after");
    let printed = stop(&w.home, &agent, false);
    assert_eq!(printed.signal, Some(libc::SIGKILL), "{printed:?}");
    assert!(printed.stdout.contains("[kiki note"), "{printed:?}");
    assert_eq!(w.home.events_of("turn_continued").len(), 1);

    // The agent stops again, and the note still shows as not seen. Kiki
    // does not continue the turn a second time: it gives up on the note
    // and tells the owner loudly (D-0033).
    assert_eq!(context(&stop(&w.home, &agent, true)), None);
    assert_eq!(turn(&w.home, &agent), "finished");
    assert_eq!(w.home.events_of("turn_continued").len(), 1);
    let row = &w.notes()[0];
    assert_eq!(
        (row["seen"].clone(), row["gave_up"].clone()),
        (json!(0), json!(1))
    );
    let failed = w.home.events_of("delivery_failed");
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_eq!(failed[0]["level"], "loud");
    let detail: Value = serde_json::from_str(failed[0]["detail"].as_str().unwrap()).unwrap();
    assert!(
        detail["why"].as_str().unwrap().contains("stopped again"),
        "{detail}"
    );

    // Another continued `Stop` says nothing and raises nothing more.
    assert_eq!(context(&stop(&w.home, &agent, true)), None);
    assert_eq!(w.home.events_of("delivery_failed").len(), 1);
}

#[test]
fn a_missed_note_at_a_turn_another_hook_continued_waits_for_the_next_prompt() {
    let w = world();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    let a2 = w.home.finish(&w.auth, "a2.txt", "A2");
    w.home.stop_at("note.take:before");
    let killed = batch(&w.home, &agent);
    assert_eq!(killed.signal, Some(libc::SIGKILL), "{killed:?}");

    // Another program's `Stop` hook already continued this turn, so kiki
    // does not continue it again. Kiki never tried this note at a `Stop`,
    // so it does not give up on it either.
    assert_eq!(context(&stop(&w.home, &agent, true)), None);
    assert!(w.home.events_of("turn_continued").is_empty());
    assert!(w.home.events_of("delivery_failed").is_empty());
    let note = context(&prompt(&w.home, &agent)).expect("the note");
    assert!(note.contains(&format!("to auth {}", &a2[..8])), "{note}");
}

#[test]
fn a_hook_killed_after_printing_gives_its_note_again() {
    let w = world();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    w.home.finish(&w.auth, "a2.txt", "A2");

    // The hook printed the note and died before it recorded that.
    w.home.stop_at("note.give:after");
    let killed = batch(&w.home, &agent);
    assert_eq!(killed.signal, Some(libc::SIGKILL), "{killed:?}");
    let out: Value = serde_json::from_str(&killed.stdout).unwrap();
    let printed = out["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(w.notes()[0]["given"], 0);

    // Kiki cannot know that the agent read it, so the next hook gives it
    // again. Reading it twice does no harm.
    assert_eq!(context(&batch(&w.home, &agent)), Some(printed));
    assert_eq!(w.notes()[0]["attempts"], 2);
    assert_eq!(context(&batch(&w.home, &agent)), None);
    assert_eq!(w.notes()[0]["seen"], 1);
}

#[test]
fn codex_gets_a_waiting_note_after_its_next_tool() {
    let w = world();
    let agent = w.home.live_agent(&w.tests, "codex");
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    // The owner moves `tests` by hand in the middle of the turn, so its
    // note waits for the first hook that can carry text.
    let a2 = w.home.finish(&w.auth, "a2.txt", "A2");
    w.home.drive(&["update", "tests", &a2]).expect_ok();
    let tool = json!({"tool_name": "shell", "tool_input": {"command": "ls"}, "tool_response": {}});
    let note = context(&w.home.agent_hook(&agent, "PostToolUse", tool.clone())).expect("the note");
    assert!(note.contains(&format!("to auth {}", &a2[..8])), "{note}");
    assert_eq!(
        context(&w.home.agent_hook(&agent, "PostToolUse", tool)),
        None
    );
    assert_eq!(w.notes()[0]["seen"], 1);
}

#[test]
fn an_agents_own_sync_gives_the_note_it_prints() {
    let w = world();
    let agent = w.home.live_agent(&w.tests, "claude-code");
    assert_eq!(context(&prompt(&w.home, &agent)), None);
    let a2 = w.home.finish(&w.auth, "a2.txt", "A2");
    let sync = w.home.kk_env(
        &w.tests.workspace,
        &["sync"],
        &[("KIKI_THREAD", &w.tests.id)],
    );
    sync.expect_ok();
    assert!(
        sync.stdout.contains(&format!("to auth {}", &a2[..8])),
        "{}",
        sync.stdout
    );
    assert_eq!(w.notes()[0]["given"], 1);
    // The batch hook that follows the agent's command has nothing to add.
    assert_eq!(context(&batch(&w.home, &agent)), None);
    assert_eq!(w.notes()[0]["seen"], 1);
}
