//! The trash and `kk trash`. See
//! `docs/reference/book/03-threads.md#cleanup-and-trash` and
//! `docs/reference/book/09-commands.md#kk-trash`.

use std::path::PathBuf;
use std::time::Duration;

use serde_json::json;

use super::{World, read, world};

const DAY: Duration = Duration::from_secs(86_400);

/// A closed thread `login` whose folder, with `.env`, is in the trash.
/// Returns the folder's path in the trash.
fn closed(w: &World) -> PathBuf {
    w.new_thread("login");
    w.write("login", ".env", "SECRET=1\n");
    w.kk(&["close", "login"]).expect_ok();
    PathBuf::from(w.trash()[0]["trash_path"].as_str().unwrap())
}

fn short(w: &World) -> String {
    let id = w.trash()[0]["entry_id"].as_str().unwrap().to_string();
    id[id.len() - 8..].to_string()
}

#[test]
fn an_entry_stays_six_days_and_is_gone_after_eight_ignored_files_included() {
    let w = world();
    let moved = closed(&w);

    w.home.advance_clock(DAY * 6);
    w.kk(&["ls"]).expect_ok();
    assert_eq!(w.trash()[0]["state"], "held");
    assert!(moved.join(".env").is_file());
    let listed = w.kk(&["trash", "ls", "--json"]);
    listed.expect_ok();
    assert_eq!(listed.json()["entries"][0]["thread"], "login");

    // Deleting is due work, which only the watcher starts. `kk ls` only
    // looks, so it stays fast.
    w.home.advance_clock(DAY * 2);
    w.kk(&["ls"]).expect_ok();
    assert_eq!(w.trash()[0]["state"], "held");
    assert!(moved.join(".env").is_file());

    let _watcher = w.home.start_watcher();
    assert_eq!(w.trash()[0]["state"], "deleted");
    assert!(!moved.exists());
    assert_eq!(w.home.events_of("trash_deleted").len(), 1);
    let empty = w.kk(&["trash", "ls"]);
    empty.expect_ok();
    assert!(
        empty.stdout.contains("the trash is empty"),
        "{}",
        empty.stdout
    );
}

#[test]
fn a_file_written_after_the_move_keeps_the_entry_as_a_late_edit() {
    let w = world();
    let moved = closed(&w);
    std::fs::write(moved.join("src/app.txt"), "a stray write\n").unwrap();
    // Ignored files may change; they are not compared.
    std::fs::write(moved.join(".env"), "SECRET=2\n").unwrap();

    w.home.advance_clock(DAY * 8);
    let run = w.kk(&["ls"]);
    run.expect_ok();
    assert!(run.stderr.contains("src/app.txt changed"), "{}", run.stderr);
    let entry = &w.trash()[0];
    assert_eq!(entry["state"], "held");
    assert_eq!(entry["late_edit"], "src/app.txt changed");
    assert_eq!(read(&moved.join("src/app.txt")), "a stray write\n");
    let late = w.home.events_of("trash_late_edit");
    assert_eq!(late.len(), 1);
    assert_eq!(late[0]["level"], "loud");

    // Reported once; never deleted by age.
    w.home.advance_clock(DAY * 30);
    w.kk(&["ls"]).expect_ok();
    assert_eq!(w.home.events_of("trash_late_edit").len(), 1);
    assert!(moved.exists());
    let listed = w.kk(&["trash", "ls"]);
    assert!(listed.stdout.contains("late edit"), "{}", listed.stdout);
}

#[test]
fn an_edit_to_only_an_ignored_file_does_not_keep_the_entry() {
    let w = world();
    let moved = closed(&w);
    std::fs::write(moved.join(".env"), "SECRET=2\n").unwrap();
    w.home.advance_clock(DAY * 8);
    let _watcher = w.home.start_watcher();
    assert_eq!(w.trash()[0]["state"], "deleted");
    assert!(!moved.exists());
}

#[test]
fn a_low_disk_warns_once_and_nothing_is_deleted_early() {
    let w = world();
    let moved = closed(&w);
    let disk = |free: u64| {
        std::fs::write(
            w.home.layout().processes(),
            json!({ "disk": { "free": free, "total": 1_000_000_000_000_u64 } }).to_string(),
        )
        .unwrap();
    };
    disk(10_000_000_000);

    let run = w.kk(&["ls"]);
    run.expect_ok();
    assert!(run.stderr.contains("nearly full"), "{}", run.stderr);
    assert!(run.stderr.contains("10 GB free of 1 TB"), "{}", run.stderr);
    let low = w.home.events_of("trash_disk_low");
    assert_eq!(low.len(), 1);
    assert_eq!(low[0]["level"], "loud");
    let status = w.kk(&["status", "--json"]);
    status.expect_ok();
    let attention = status.json()["attention"].clone();
    assert!(
        attention
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["kind"] == "trash_disk_low" && item["thread"].is_null()),
        "{attention}"
    );

    // Said once while it lasts. Even the watcher deletes nothing early.
    w.home.advance_clock(DAY);
    w.kk(&["ls"]).expect_ok();
    let _watcher = w.home.start_watcher();
    assert_eq!(w.home.events_of("trash_disk_low").len(), 1);
    assert_eq!(w.trash()[0]["state"], "held");
    assert!(moved.join(".env").is_file());

    // With room again, the warning leaves the attention list.
    disk(500_000_000_000);
    let run = w.kk(&["status", "--json"]);
    run.expect_ok();
    assert!(!run.stderr.contains("nearly full"), "{}", run.stderr);
    assert!(
        !run.json()["attention"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["kind"] == "trash_disk_low"),
        "{}",
        run.stdout
    );
    assert_eq!(w.home.events_of("trash_disk_ok").len(), 1);
}

#[test]
fn restore_puts_back_the_same_bytes_as_a_plain_folder() {
    let w = world();
    let folder = w.folder("login");
    let moved = closed(&w);
    let short = short(&w);

    // The old path is taken: refused, and the entry stays.
    std::fs::create_dir(&folder).unwrap();
    w.kk(&["trash", "restore", &short]).expect_code(4);
    assert!(moved.is_dir());
    std::fs::remove_dir(&folder).unwrap();

    let run = w.kk(&["trash", "restore", &short, "--json"]);
    run.expect_ok();
    assert!(!moved.exists());
    assert_eq!(read(&folder.join(".env")), "SECRET=1\n");
    assert_eq!(
        read(&folder.join("src/app.txt")),
        read(&w.repo.join("src/app.txt"))
    );
    assert_eq!(w.trash()[0]["state"], "restored");
    // A plain folder: the thread stays closed.
    assert_eq!(w.thread("login")["lifecycle"], "closed");
    w.kk(&["trash", "restore", &short]).expect_code(2);
}

#[test]
fn empty_asks_first_then_deletes_every_entry() {
    let w = world();
    let moved = closed(&w);

    let refused = w.kk(&["trash", "empty"]);
    refused.expect_code(3);
    assert!(moved.exists());

    let mut terminal = w.home.kk_at_terminal(&w.repo, &["trash", "empty"]);
    let screen = terminal.wait_for("Delete them all now?");
    assert!(screen.contains("login"), "{screen}");
    terminal.type_line("y");
    let run = terminal.finish();
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(!moved.exists());
    assert_eq!(w.trash()[0]["state"], "deleted");
}

#[test]
fn an_entry_whose_folder_vanished_is_marked_deleted() {
    let w = world();
    let moved = closed(&w);
    std::fs::remove_dir_all(&moved).unwrap();
    w.kk(&["ls"]).expect_ok();
    assert_eq!(w.trash()[0]["state"], "deleted");
    assert_eq!(w.home.events_of("trash_vanished").len(), 1);
}
