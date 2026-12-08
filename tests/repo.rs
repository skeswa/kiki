//! Fast end-to-end tests of `kk init` and `kk repo`.
//!
//! The rules are in `docs/reference/book/09-commands.md#kk-init`,
//! `docs/reference/book/09-commands.md#kk-repo`, and
//! `docs/reference/book/09-commands.md#confirmation`.

use crate::support;

use serde_json::json;
use support::Home;

#[test]
fn init_registers_the_repo_once_and_writes_nothing_in_it() {
    let home = Home::new();
    let repo = home.repo("shop");
    let heads_before = home.op_heads(&repo);

    let first = home.kk_in(&repo, &["init"]);
    first.expect_ok();
    let trunk = home.jj(
        &repo,
        &["log", "--no-graph", "-r", "main@origin", "-T", "commit_id"],
    );
    assert_eq!(
        first.stdout,
        format!(
            "shop  ~/shop  trunk {} (main@origin)\nNext: kk new -m \"what to do\"\n",
            &trunk[..8]
        ),
    );

    // jj's operation log did not move: kiki read trunk without saving the
    // files on disk, and wrote nothing in the repo.
    assert_eq!(home.op_heads(&repo), heads_before);

    // A second run, even from a folder inside the repo, changes nothing.
    let second = home.kk_in(&repo.join("src"), &["init", "--json"]);
    second.expect_ok();
    let answer = second.json();
    assert_eq!(answer["registered"], json!(false));
    assert_eq!(answer["repo"]["trunk"], json!(trunk));
    assert_eq!(answer["repo"]["trunk_bookmarks"], json!(["main@origin"]));
    let root = std::fs::canonicalize(&repo).unwrap();
    assert_eq!(answer["repo"]["path"], json!(root));

    let rows = home.rows("SELECT repo_id, root_path, unregistered_at FROM repos");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["root_path"], json!(root));
    assert_eq!(answer["repo"]["repo_id"], rows[0]["repo_id"]);
    let registered: Vec<_> = home
        .events()
        .into_iter()
        .filter(|event| event["kind"] == "repo_registered")
        .collect();
    assert_eq!(registered.len(), 1);
    assert_eq!(registered[0]["actor"], json!("owner"));

    // `kk ls` knows trunk at once.
    let listed = home.kk(&["ls", "--json"]);
    listed.expect_ok();
    assert_eq!(listed.json()["repos"][0]["trunk"], json!(trunk));
}

#[test]
fn init_refuses_a_folder_that_is_not_a_jj_repository() {
    let home = Home::new();
    let plain = home.path().join("plain");
    std::fs::create_dir_all(&plain).unwrap();

    let run = home.kk_in(&plain, &["init", "--json"]);
    run.expect_code(4);
    let error = &run.json()["error"];
    assert_eq!(error["reason"], json!("not_a_repo"));
    assert_eq!(error["next"], json!(["jj git init --colocate"]));
    assert!(home.rows("SELECT * FROM repos").is_empty());
}

#[test]
fn init_needs_jj_installed() {
    let home = Home::new();
    let repo = home.repo("shop");
    let plain = home.path().join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    std::fs::remove_file(home.layout().program("jj")).unwrap();

    // In a repository and outside one, a missing jj is code 5.
    let inside = home.kk_in(&repo, &["init"]);
    inside.expect_code(5);
    assert!(inside.stderr.contains("jj is not installed"));
    home.kk_in(&plain, &["init"]).expect_code(5);
}

#[test]
fn init_refuses_a_repo_whose_trunk_is_the_empty_root() {
    let home = Home::new();
    home.jj(home.path(), &["git", "init", "--colocate", "fresh"]);
    let fresh = home.path().join("fresh");

    let run = home.kk_in(&fresh, &["init"]);
    run.expect_code(4);
    assert!(run.stderr.contains("root commit"), "{}", run.stderr);
    assert!(run.stderr.contains("revset-aliases"), "{}", run.stderr);
    assert!(home.rows("SELECT * FROM repos").is_empty());
}

#[test]
fn init_in_a_workspace_names_the_main_folder() {
    let home = Home::new();
    let repo = home.repo("shop");
    home.jj(&repo, &["workspace", "add", "../shop-extra"]);

    let run = home.kk_in(&home.path().join("shop-extra"), &["init"]);
    run.expect_code(4);
    let main = std::fs::canonicalize(&repo).unwrap();
    assert!(
        run.stderr
            .contains(&format!("cd {} && kk init", main.display())),
        "{}",
        run.stderr
    );
}

#[test]
fn only_the_owner_may_init_or_unregister() {
    let home = Home::new();
    let repo = home.repo("shop");
    let agent = [("KIKI_THREAD", "0198c1b2-7a44-7c1e-9f0a-2f1d5f6f3a11")];

    home.kk_env(&repo, &["init"], &agent).expect_code(3);
    home.kk_in(&repo, &["init"]).expect_ok();
    home.kk_env(&repo, &["repo", "unregister"], &agent)
        .expect_code(3);
    home.kk_env(&repo, &["repo", "ls"], &agent).expect_code(3);
}

#[test]
fn repo_ls_lists_every_managed_repo() {
    let home = Home::new();
    let shop = home.repo("shop");
    let blog = home.repo("blog");
    let empty = home.kk(&["repo", "ls", "--json"]);
    empty.expect_ok();
    assert_eq!(empty.json(), json!({ "repos": [] }));

    home.kk_in(&shop, &["init"]).expect_ok();
    home.kk_in(&blog, &["init"]).expect_ok();
    let repo_id =
        home.rows("SELECT repo_id FROM repos WHERE root_path LIKE '%/shop'")[0]["repo_id"]
            .as_str()
            .unwrap()
            .to_string();
    home.add_thread_row(&repo_id, "cart", "active");

    let listed = home.kk(&["repo", "ls", "--json"]);
    listed.expect_ok();
    let repos = listed.json()["repos"].as_array().unwrap().clone();
    let names: Vec<_> = repos.iter().map(|repo| repo["name"].clone()).collect();
    assert_eq!(names.len(), 2);
    assert!(names.contains(&json!("shop")) && names.contains(&json!("blog")));
    for repo in &repos {
        assert_eq!(repo["trunk"].as_str().unwrap().len(), 40);
        let open = if repo["name"] == "shop" { 1 } else { 0 };
        assert_eq!(repo["open_threads"], json!(open));
    }

    let text = home.kk(&["repo", "ls"]);
    text.expect_ok();
    assert!(text.stdout.contains("shop  ~/shop  trunk "));
    assert!(text.stdout.contains("1 open thread\n"));
}

#[test]
fn unregister_with_no_terminal_asks_nothing_and_refuses() {
    let home = Home::new();
    let repo = home.repo("shop");
    home.kk_in(&repo, &["init"]).expect_ok();

    let run = home.kk_in(&repo, &["repo", "unregister", "--json"]);
    run.expect_code(3);
    assert_eq!(run.json()["error"]["reason"], json!("needs_terminal"));
    assert!(!run.stderr.contains("[y/N]"));
    assert_eq!(
        home.rows("SELECT unregistered_at FROM repos")[0]["unregistered_at"],
        json!(null)
    );
}

#[test]
fn unregister_refuses_while_a_thread_is_open() {
    let home = Home::new();
    let repo = home.repo("shop");
    home.kk_in(&repo, &["init"]).expect_ok();
    let repo_id = home.rows("SELECT repo_id FROM repos")[0]["repo_id"]
        .as_str()
        .unwrap()
        .to_string();
    home.add_thread_row(&repo_id, "cart", "proposed");

    // It refuses before it would ask, so even with no terminal the answer
    // is code 4.
    let run = home.kk_in(&repo, &["repo", "unregister"]);
    run.expect_code(4);
    assert!(run.stderr.contains("cart (proposed)"), "{}", run.stderr);
    assert!(run.stderr.contains("kk close <thread>"));
}

#[test]
fn unregister_refuses_while_a_failed_thread_waits_for_repair() {
    let home = Home::new();
    let repo = home.repo("shop");
    home.kk_in(&repo, &["init"]).expect_ok();
    let repo_id = home.rows("SELECT repo_id FROM repos")[0]["repo_id"]
        .as_str()
        .unwrap()
        .to_string();
    // A failed create may have kept a folder with edits; kk inbox
    // decides what becomes of it, so the repo is not forgotten yet.
    home.add_thread_row(&repo_id, "cart", "failed");
    let run = home.kk_in(&repo, &["repo", "unregister"]);
    run.expect_code(4);
    assert!(run.stderr.contains("cart (failed)"), "{}", run.stderr);
    assert!(run.stderr.contains("kk inbox <thread>"), "{}", run.stderr);
    assert_eq!(
        home.rows("SELECT * FROM repos WHERE unregistered_at IS NULL")
            .len(),
        1
    );
}

#[test]
fn unregister_outside_a_managed_repo_is_code_2() {
    let home = Home::new();
    let repo = home.repo("shop");
    let run = home.kk_in(&repo, &["repo", "unregister"]);
    run.expect_code(2);
    assert!(run.stderr.contains("kk repo ls"));
}

#[test]
fn unregister_at_a_terminal_forgets_the_repo_and_keeps_its_revisions() {
    let home = Home::new();
    let repo = home.repo("shop");
    home.kk_in(&repo, &["init"]).expect_ok();
    let repo_id = home.rows("SELECT repo_id FROM repos")[0]["repo_id"]
        .as_str()
        .unwrap()
        .to_string();
    let closed = home.add_thread_row(&repo_id, "old", "closed");
    home.jj(&repo, &["bookmark", "create", "old", "-r", "main"]);
    let bookmarks = home.jj(&repo, &["bookmark", "list"]);
    home.set_clock(1_800_000_000_000);

    let mut terminal = home.kk_at_terminal(&repo, &["repo", "unregister", "--json"]);
    let screen = terminal.wait_for("Forget it? [y/N]");
    assert!(
        screen.contains("kiki will forget shop (~/shop)."),
        "{screen}"
    );
    assert!(screen.contains("forget  the repo and its 1 closed thread"));
    assert!(screen.contains("keep    every revision and bookmark in jj"));
    terminal.type_line("y");
    let run = terminal.finish();
    run.expect_ok();
    assert_eq!(run.json()["unregistered"]["repo_id"], json!(repo_id));

    // The row stays, marked; the thread's row stays too.
    let rows = home.rows("SELECT unregistered_at FROM repos");
    assert_eq!(rows[0]["unregistered_at"], json!(1_800_000_000_000_i64));
    assert_eq!(
        home.rows(&format!(
            "SELECT lifecycle FROM threads WHERE thread_id = '{closed}'"
        ))[0]["lifecycle"],
        json!("closed")
    );
    let event = home
        .events()
        .into_iter()
        .find(|event| event["kind"] == "repo_unregistered")
        .expect("an event");
    assert_eq!(event["actor"], json!("owner"));

    // Revisions and bookmarks are still in jj.
    assert_eq!(home.jj(&repo, &["bookmark", "list"]), bookmarks);
    let listed = home.kk(&["repo", "ls", "--json"]);
    assert_eq!(listed.json(), json!({ "repos": [] }));

    // The repo can be registered again, as a new row.
    let again = home.kk_in(&repo, &["init", "--json"]);
    again.expect_ok();
    assert_eq!(again.json()["registered"], json!(true));
    assert_ne!(again.json()["repo"]["repo_id"], json!(repo_id));
}

#[test]
fn unregister_answered_no_changes_nothing() {
    let home = Home::new();
    let repo = home.repo("shop");
    home.kk_in(&repo, &["init"]).expect_ok();

    let mut terminal = home.kk_at_terminal(&repo, &["repo", "unregister"]);
    terminal.wait_for("[y/N]");
    terminal.type_line("n");
    let run = terminal.finish();
    run.expect_code(1);
    assert_eq!(
        home.rows("SELECT unregistered_at FROM repos")[0]["unregistered_at"],
        json!(null)
    );
}

#[test]
fn unregister_refuses_when_a_thread_starts_while_the_owner_reads() {
    let home = Home::new();
    let repo = home.repo("shop");
    home.kk_in(&repo, &["init"]).expect_ok();
    let repo_id = home.rows("SELECT repo_id FROM repos")[0]["repo_id"]
        .as_str()
        .unwrap()
        .to_string();

    let mut terminal = home.kk_at_terminal(&repo, &["repo", "unregister"]);
    let screen = terminal.wait_for("[y/N]");
    assert!(screen.contains("its 0 closed threads"), "{screen}");
    // An agent starts a thread before the owner answers.
    home.add_thread_row(&repo_id, "late", "creating");
    terminal.type_line("y");
    let run = terminal.finish();
    run.expect_code(4);
    assert!(run.stderr.contains("late (creating)"), "{}", run.stderr);
    assert_eq!(
        home.rows("SELECT unregistered_at FROM repos")[0]["unregistered_at"],
        json!(null)
    );

    // A thread that closes meanwhile changes the plan too: the answer was
    // about forgetting no threads, and now there is one.
    home.write_db(|tx| {
        tx.execute("UPDATE threads SET lifecycle = 'closed'", [])
            .unwrap();
    });
    let mut terminal = home.kk_at_terminal(&repo, &["repo", "unregister"]);
    terminal.wait_for("its 1 closed thread\n");
    home.add_thread_row(&repo_id, "later", "closed");
    terminal.type_line("yes");
    let run = terminal.finish();
    run.expect_code(4);
    assert!(run.stderr.contains("the plan changed"), "{}", run.stderr);
    assert!(
        run.stderr.contains("its 2 closed threads"),
        "{}",
        run.stderr
    );
}
