//! `kk close` without gates, and the cleanup it runs. See
//! `docs/reference/book/03-threads.md#closing-a-thread` and
//! `docs/reference/book/03-threads.md#cleanup-and-trash`.

use std::path::Path;
use std::time::Duration;

use serde_json::json;

use super::support::{process_exists, wait_for};
use super::{SOON, read, world};

/// A harness that keeps running when its terminal closes. It writes the
/// file `ignoring` in the home folder once it does.
fn ignore_hangup(w: &super::World) {
    let marker = w.home.path().join("ignoring");
    w.home.harness_script(
        "default",
        json!({ "steps": [
            { "do": "ignore_hangup" },
            { "do": "write", "path": marker, "text": "" },
        ] }),
    );
}

#[test]
fn closing_a_thread_with_no_changes_puts_the_whole_folder_in_the_trash() {
    let w = world();
    w.new_thread("login");
    let folder = w.folder("login");
    // Ignored files go to the trash with their folder.
    w.write("login", ".env", "SECRET=1\n");
    w.write("login", "target/out.bin", "built\n");

    let run = w.kk(&["close", "login", "--json"]);
    run.expect_ok();
    let shown = run.json();
    assert_eq!(shown["lifecycle"], "closed");
    assert_eq!(shown["how"], "no_changes");

    // The folder is gone from its place, and whole in the trash.
    assert!(!folder.exists());
    let trash = w.trash();
    assert_eq!(trash.len(), 1);
    assert_eq!(trash[0]["state"], "held");
    let moved = Path::new(trash[0]["trash_path"].as_str().unwrap());
    assert_eq!(read(&moved.join(".env")), "SECRET=1\n");
    assert_eq!(read(&moved.join("target/out.bin")), "built\n");
    assert!(moved.join("src/app.txt").is_file());
    assert_eq!(shown["trash_path"], json!(moved));
    // Seven days on the fake clock.
    assert_eq!(
        trash[0]["delete_after"].as_i64().unwrap() - trash[0]["moved_at"].as_i64().unwrap(),
        7 * 86_400_000
    );
    // The record lists every file, and ignored ones by name only.
    let record: serde_json::Value =
        serde_json::from_str(trash[0]["file_record"].as_str().unwrap()).unwrap();
    assert!(
        record["files"]["src/app.txt"]["fnv1a"].is_string(),
        "{record}"
    );
    let ignored = record["ignored"].as_array().unwrap();
    assert!(ignored.contains(&json!(".env")), "{record}");
    assert!(ignored.contains(&json!("target/")), "{record}");

    // jj forgot the workspace, and the bookmark is gone. The row stays.
    assert!(!w.workspaces().contains(&"app-kiki-login".to_string()));
    assert!(!w.bookmarks().contains("login "), "{}", w.bookmarks());
    let row = w.thread("login");
    assert_eq!(row["lifecycle"], "closed");
    assert!(row["closed_at"].is_i64());

    // The agent and its whole Rex session were ended.
    assert!(w.live_sessions("login").is_empty());
    assert_eq!(w.rex_calls("session.destroy"), 1);
    assert_eq!(w.home.events_of("thread_closed").len(), 1);

    // A second close finds nothing to do.
    w.kk(&["close", "login"]).expect_code(4);
}

#[test]
fn unfinished_work_is_refused_then_kept_with_the_unfinished_flag() {
    let w = world();
    w.new_thread("login");
    w.write("login", "src/app.txt", "half done\n");

    let refused = w.kk(&["close", "login", "--json"]);
    refused.expect_code(4);
    let error = &refused.json()["error"];
    assert_eq!(error["reason"], "unfinished");
    assert!(error["message"].as_str().unwrap().contains("src/app.txt"));
    let next = error["next"].to_string();
    assert!(next.contains("kk done"), "{next}");
    assert!(next.contains("--unfinished"), "{next}");
    assert!(w.folder("login").exists());

    let run = w.kk(&["close", "login", "--unfinished", "--json"]);
    run.expect_ok();
    let shown = run.json();
    assert_eq!(shown["how"], "unfinished_only");
    // The unfinished revision stays in jj, as its own revision.
    let commit = shown["unfinished"][0]["commit"].as_str().unwrap();
    assert!(w.commit_exists(commit));
    let text = w.home.jj(
        &w.repo,
        &[
            "--ignore-working-copy",
            "file",
            "show",
            "-r",
            commit,
            "src/app.txt",
        ],
    );
    assert_eq!(text, "half done\n");
}

#[test]
fn an_unsaved_file_is_refused_even_with_the_unfinished_flag() {
    let w = world();
    w.new_thread("login");
    let big = vec![b'x'; 2 * 1024 * 1024];
    std::fs::write(w.folder("login").join("dump.bin"), &big).unwrap();

    let run = w.kk(&["close", "login", "--unfinished", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "unsaved_files");
    assert!(run.stderr.is_empty() || !run.stderr.contains("panicked"));
    assert!(w.folder("login").join("dump.bin").is_file());
    assert_eq!(w.thread("login")["lifecycle"], "active");
    assert!(w.trash().is_empty());
}

#[test]
fn finished_work_on_trunk_is_kept_after_the_owner_says_yes() {
    let w = world();
    w.new_thread("login");
    let tip = w.finish_revision("login", "src/login.txt", "login page\n");

    // With no terminal, kiki asks nothing and names the flag.
    let refused = w.kk(&["close", "login", "--json"]);
    refused.expect_code(3);
    assert!(
        refused.json()["error"]["message"]
            .as_str()
            .unwrap()
            .contains("--keep")
    );
    assert_eq!(w.thread("login")["lifecycle"], "active");

    let mut terminal = w.home.kk_at_terminal(&w.repo, &["close", "login"]);
    let screen = terminal.wait_for("Close it?");
    assert!(screen.contains(&tip[..8]), "{screen}");
    assert!(screen.contains("bookmark login"), "{screen}");
    assert!(screen.contains("  end     1 agent, 1 terminal"), "{screen}");
    terminal.type_line("y");
    let run = terminal.finish();
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stderr.contains("nothing was proposed or landed"),
        "{}",
        run.stderr
    );

    // The revision and the bookmark stay; the folder is in the trash.
    let row = w.thread("login");
    assert_eq!(row["lifecycle"], "closed");
    assert_eq!(row["tip_commit"], json!(tip));
    assert!(w.commit_exists(&tip));
    // The kept bookmark now points at the kept work, not at the base.
    assert!(
        w.bookmarks().contains(&format!("login {tip}")),
        "{}",
        w.bookmarks()
    );
    assert!(!w.folder("login").exists());
}

#[test]
fn keep_closes_finished_work_without_asking() {
    let w = world();
    w.new_thread("login");
    let tip = w.finish_revision("login", "src/login.txt", "login page\n");
    let run = w.kk(&["close", "login", "--keep", "--json"]);
    run.expect_ok();
    assert_eq!(run.json()["how"], "kept");
    assert_eq!(run.json()["kept"], json!([tip]));
    assert_eq!(run.json()["bookmark"], "login");
    assert!(
        w.bookmarks().contains(&format!("login {tip}")),
        "{}",
        w.bookmarks()
    );
    assert_eq!(w.thread("login")["bookmark_commit"], json!(tip));
}

#[test]
fn a_kept_bookmark_that_someone_moved_is_left_where_they_put_it() {
    let w = world();
    w.new_thread("login");
    let tip = w.finish_revision("login", "src/login.txt", "login page\n");
    let trunk = w.home.jj(
        &w.repo,
        &["log", "--no-graph", "-r", "main", "-T", "commit_id"],
    );
    w.home.jj(
        &w.repo,
        &[
            "bookmark",
            "set",
            "login",
            "-r",
            "root()",
            "--allow-backwards",
        ],
    );
    w.kk(&["close", "login", "--keep", "--json"]).expect_ok();
    let listed = w.bookmarks();
    assert!(!listed.contains(&format!("login {tip}")), "{listed}");
    assert!(!listed.contains(&format!("login {trunk}")), "{listed}");
}

#[test]
fn close_refuses_while_the_agent_is_working() {
    let w = world();
    w.home.harness_script(
        "default",
        json!({ "steps": [{ "do": "prompt" }, { "do": "wait_file", "path": "never" }] }),
    );
    w.new_thread("login");
    let session = w.live_sessions("login")[0]["harness_session_id"]
        .as_str()
        .unwrap()
        .to_string();
    w.home.send_prompt(&session, "work on it");
    wait_for("the turn to start", SOON, || {
        (w.live_sessions("login")[0]["turn"] == "working").then_some(())
    });

    let run = w.kk(&["close", "login", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "agent_working");
    assert!(w.folder("login").exists());
}

#[test]
fn an_agent_never_closes_its_own_thread_or_one_outside_its_reach() {
    let w = world();
    w.new_thread("login");
    w.new_thread("other");
    let me = w.id("login");
    let own = w.home.kk_env(
        &w.repo,
        &["close", "login", "--json"],
        &[("KIKI_THREAD", &me)],
    );
    own.expect_code(3);
    assert_eq!(own.json()["error"]["reason"], "own_thread");
    let other = w.home.kk_env(
        &w.repo,
        &["close", "other", "--json"],
        &[("KIKI_THREAD", &me)],
    );
    other.expect_code(3);
    assert_eq!(other.json()["error"]["reason"], "not_in_reach");
    // `kk trash` is the owner's.
    w.home
        .kk_env(&w.repo, &["trash", "ls"], &[("KIKI_THREAD", &me)])
        .expect_code(3);
    assert_eq!(w.thread("other")["lifecycle"], "active");
}

#[test]
fn a_harness_that_ignores_the_polite_request_is_ended_by_force() {
    let w = world();
    ignore_hangup(&w);
    w.new_thread("login");
    wait_for("the harness to ignore hang-ups", SOON, || {
        w.home.path().join("ignoring").exists().then_some(())
    });
    let pid = w.live_sessions("login")[0]["pid"].as_i64().unwrap();

    let close = w.home.spawn_kk(&w.repo, &["close", "login", "--json"]);
    // The hang-up did not end it. Once kiki waits, five seconds pass on
    // kiki's clock, then kiki sends SIGTERM.
    let until = w.home.waiting_until(close.id(), "end_wait");
    assert_eq!(w.rex_calls("session.destroy"), 1);
    assert!(process_exists(pid));
    w.home.set_clock(until);
    let run = close.finish();
    run.expect_ok();
    assert!(!process_exists(pid));
    let ended = w.home.events_of("terminals_ended");
    assert_eq!(ended.len(), 1);
    assert_eq!(super::detail(&ended[0])["forced"], "terminate");
    assert!(!w.folder("login").exists());
}

/// Kiki cannot read the harness's start time, so it cannot tell whether
/// the harness still runs. It never signals such a process and never
/// counts it gone, so the cleanup is stuck and the folder stays.
#[test]
fn a_harness_kiki_cannot_read_makes_the_close_stuck_and_moves_nothing() {
    let w = world();
    ignore_hangup(&w);
    w.new_thread("login");
    wait_for("the harness to ignore hang-ups", SOON, || {
        w.home.path().join("ignoring").exists().then_some(())
    });
    let pid = w.live_sessions("login")[0]["pid"].as_i64().unwrap();
    std::fs::write(
        w.home.layout().processes(),
        json!({ "unreadable": [pid] }).to_string(),
    )
    .unwrap();

    let close = w.home.spawn_kk(&w.repo, &["close", "login", "--json"]);
    let until = w.home.waiting_until(close.id(), "end_wait");
    w.home.set_clock(until);
    let run = close.finish();
    run.expect_code(1);
    assert_eq!(run.json()["error"]["reason"], "operation_stuck");

    // Nothing was signaled, nothing moved, and repair lists it.
    assert!(process_exists(pid));
    assert!(w.folder("login").join("README.md").is_file());
    assert!(w.trash().is_empty());
    assert_eq!(w.thread("login")["lifecycle"], "closing");
    assert_eq!(w.home.events_of("operation_stuck").len(), 1);
    let repair = w.kk(&["repair", "--json"]);
    assert_eq!(repair.json()["problems"][0]["kind"], "operation_stuck");
}

#[test]
fn a_process_left_in_the_folder_is_reported_and_the_rename_still_works() {
    let w = world();
    w.new_thread("login");
    let folder = w.folder("login");
    let mut stray = super::support::Stray(
        std::process::Command::new("/bin/sleep")
            .arg("30")
            .current_dir(&folder)
            .spawn()
            .unwrap(),
    );
    let stray = &mut stray.0;

    let run = w.kk(&["close", "login"]);
    run.expect_ok();
    assert!(
        run.stderr.contains(&format!("process {}", stray.id())),
        "{}",
        run.stderr
    );
    // Kiki did not end what it had not listed.
    assert!(stray.try_wait().unwrap().is_none());
    assert!(!folder.exists());
    assert_eq!(w.trash()[0]["state"], "held");
}

#[test]
fn a_trash_on_another_disk_is_refused_and_nothing_moves() {
    let w = world();
    // `/dev` is its own file system on macOS.
    w.home
        .write_config("[paths]\ntrash_dir = \"/dev/kiki-trash\"\n");
    w.new_thread("login");
    let run = w.kk(&["close", "login", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "trash_other_disk");
    assert!(w.folder("login").join("README.md").is_file());
    assert_eq!(w.thread("login")["lifecycle"], "active");
    assert_eq!(w.live_sessions("login").len(), 1);
    assert!(w.trash().is_empty());
}

#[test]
fn an_edit_during_cleanup_stops_it_and_the_thread_is_active_again() {
    let w = world();
    ignore_hangup(&w);
    w.new_thread("login");
    wait_for("the harness to ignore hang-ups", SOON, || {
        w.home.path().join("ignoring").exists().then_some(())
    });
    let close = w.home.spawn_kk(&w.repo, &["close", "login", "--json"]);
    // While kiki waits for the harness to end, a file changes.
    let until = w.home.waiting_until(close.id(), "end_wait");
    w.write("login", "src/late.txt", "written late\n");
    w.home.set_clock(until);
    let run = close.finish();
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "late_edit");

    assert_eq!(w.thread("login")["lifecycle"], "active");
    assert_eq!(
        read(&w.folder("login").join("src/late.txt")),
        "written late\n"
    );
    assert!(w.workspaces().contains(&"app-kiki-login".to_string()));
    let late = w.home.events_of("cleanup_late_edit");
    assert_eq!(late.len(), 1);
    assert_eq!(late[0]["level"], "loud");
    assert!(w.trash().is_empty());
}

/// The cleanup table's row "Unlanded and stale: never cleaned up; listed".
#[test]
fn an_unlanded_thread_untouched_for_22_days_is_stale_and_never_cleaned_up_by_itself() {
    let w = world();
    let made = w.home.add_thread(&w.repo, &w.repo_id, "idea");
    let day = Duration::from_secs(86_400);
    let conditions = || {
        let listed = w.kk(&["ls", "--json"]);
        listed.expect_ok();
        listed.json()["repos"][0]["threads"][0]["conditions"].clone()
    };

    w.home.advance_clock(day * 20);
    assert!(!conditions().as_array().unwrap().contains(&json!("stale")));
    w.home.advance_clock(day * 2);
    assert!(conditions().as_array().unwrap().contains(&json!("stale")));
    let text = w.kk(&["ls"]);
    assert!(
        line_with(&text.stdout, "idea").contains("stale"),
        "{}",
        text.stdout
    );

    // Even the watcher, which does all due work, leaves it alone.
    let _watcher = w.home.start_watcher();
    w.home.advance_clock(day * 30);
    w.kk(&["ls"]).expect_ok();
    assert_eq!(w.thread("idea")["lifecycle"], "active");
    assert!(made.workspace.is_dir());
    assert!(w.trash().is_empty());
}

fn line_with<'a>(text: &'a str, word: &str) -> &'a str {
    text.lines()
        .find(|line| line.contains(word))
        .unwrap_or_else(|| panic!("no {word} in {text}"))
}

/// The row "A renamed folder, bookmark, or Rex label: the same thread".
/// kiki names a thread by its `thread_id`, never by a name someone can
/// change.
#[test]
fn a_renamed_bookmark_rex_label_or_folder_is_still_the_same_thread() {
    let w = world();
    let made = w.new_thread("login");
    let thread_id = made["thread"]["thread_id"]
        .as_str()
        .map(str::to_string)
        .unwrap_or_else(|| w.id("login"));
    let shown_id = |w: &super::World| {
        let listed = w.kk(&["ls", "--json"]);
        listed.expect_ok();
        listed.json()["repos"][0]["threads"][0]["thread_id"].clone()
    };

    // The bookmark.
    w.home
        .jj(&w.repo, &["bookmark", "rename", "login", "login-renamed"]);
    assert_eq!(shown_id(&w), json!(thread_id));
    w.kk(&["status", "login"]).expect_ok();

    // The Rex label.
    let outside = w.home.outside();
    let socket = kiki::thread::rex_server::spec(&w.home.state_dir()).socket;
    let mut rex = outside
        .rex
        .connect(&socket, Duration::from_secs(5))
        .unwrap_or_else(|_| panic!("no fake Rex server"));
    let session = w.thread("login")["rex_session"]
        .as_str()
        .unwrap()
        .to_string();
    rex.call(
        "session.set_label",
        json!({ "session_id": session, "label": "someone else's" }),
    )
    .unwrap();
    drop(rex);
    assert_eq!(shown_id(&w), json!(thread_id));
    w.kk(&["restart", "login"]).expect_ok();
    assert_eq!(w.live_sessions("login").len(), 1);

    // The folder: the thread stays, with its folder reported missing.
    let moved = w.home.path().join("moved-away");
    std::fs::rename(w.folder("login"), &moved).unwrap();
    assert_eq!(shown_id(&w), json!(thread_id));
    let status = w.kk(&["status", "login", "--json"]);
    status.expect_ok();
    assert_eq!(status.json()["thread_id"], json!(thread_id));
    assert_eq!(status.json()["problems"][0]["kind"], "folder_missing");
    std::fs::rename(&moved, w.folder("login")).unwrap();
    // Only the renamed bookmark is left, which kiki shows and leaves alone.
    let problems = w.kk(&["status", "login", "--json"]).json()["problems"].clone();
    assert_eq!(problems.as_array().unwrap().len(), 1, "{problems}");
    assert_eq!(problems[0]["kind"], "bookmark_moved");
}

/// "A tip that seems to go backward": after `jj edit` of an older
/// revision, the remembered finished tip is above `@`, and close refuses.
#[test]
fn close_refuses_while_the_remembered_tip_is_above_at() {
    let w = world();
    w.new_thread("login");
    let first = w.finish_revision("login", "src/one.txt", "one\n");
    let tip = w.finish_revision("login", "src/two.txt", "two\n");
    w.kk(&["close", "login", "--keep", "--json"]).expect_ok();
    w.kk(&["reopen", "login"]).expect_ok();
    // The reopened agent's first turn ends before the close.
    wait_for("the agent's turn to end", SOON, || {
        w.live_sessions("login")
            .first()
            .filter(|run| run["turn"] == "finished")
            .cloned()
    });

    w.home.jj(&w.folder("login"), &["edit", &first]);
    let run = w.kk(&["close", "login", "--keep", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "tip_above");
    assert_eq!(w.thread("login")["lifecycle"], "active");

    // Back on top of it, the close goes on.
    w.home.jj(&w.folder("login"), &["new", &tip]);
    w.kk(&["close", "login", "--keep", "--json"]).expect_ok();
    assert_eq!(w.thread("login")["lifecycle"], "closed");
}

/// A file written after the last snapshot but before the folder is
/// recorded is not ignored, so it must not be recorded as ignored: it is a
/// late edit, and the close stops.
#[test]
fn a_file_written_while_the_folder_is_recorded_is_a_late_edit() {
    let w = world();
    w.new_thread("login");
    let late = w.folder("login").join("src/late.txt");
    w.home.jj_fault(
        "late",
        json!({"match": ["file", "list"], "action": "write", "when": "before",
               "path": late, "text": "late\n"}),
    );
    let run = w.kk(&["close", "login", "--json"]);
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "late_edit", "{}", run.stdout);
    assert_eq!(w.thread("login")["lifecycle"], "active");
    assert_eq!(read(&late), "late\n");
    assert!(w.trash().is_empty() || w.trash()[0]["state"] != "held");
}
