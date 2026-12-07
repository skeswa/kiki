//! End-to-end tests of catch-up's look at jj: `jj_seen`, its
//! compare-and-swap counter, and several operation heads. See
//! `docs/reference/book/13-architecture/op-log-watcher.md` and the rows
//! under "Catch-up and the watcher" in `docs/reference/book/14-testing.md`.

mod support;

use std::path::Path;
use std::process::Stdio;

use serde_json::{Value, json};
use support::{Home, KK_TEST};

fn trunk(home: &Home, repo: &Path) -> String {
    home.jj(
        repo,
        &["log", "--no-graph", "-r", "trunk()", "-T", "commit_id"],
    )
}

/// Makes a new commit on trunk and pushes it, so `main@origin` moves.
fn move_trunk(home: &Home, repo: &Path, file: &str) {
    std::fs::write(repo.join(file), "new\n").unwrap();
    home.jj(repo, &["commit", "-m", &format!("add {file}")]);
    home.jj(repo, &["bookmark", "set", "main", "-r", "@-"]);
    home.jj(repo, &["git", "push", "--bookmark", "main"]);
}

fn events_of(home: &Home, kind: &str) -> Vec<Value> {
    home.events()
        .into_iter()
        .filter(|event| event["kind"] == kind)
        .collect()
}

fn seen(home: &Home) -> Value {
    home.rows("SELECT counter, op_heads, trunk, problem FROM jj_seen")
        .pop()
        .unwrap_or(Value::Null)
}

#[test]
fn looking_reads_one_operation_and_changes_nothing() {
    let home = Home::new();
    let repo = home.repo("app");
    let repo_id = home.register(&repo);
    let expected = trunk(&home, &repo);
    // An edit that jj has not saved yet. Looking must not save it.
    std::fs::write(repo.join("src/app.txt"), "one\nTWO\nthree\n").unwrap();
    let heads = home.op_heads(&repo);
    let calls = home.jj_calls().len();

    let run = home.kk(&["ls", "--json"]);
    run.expect_ok();
    assert_eq!(
        run.json(),
        json!({ "repos": [{
            "repo_id": repo_id,
            "path": std::fs::canonicalize(&repo).unwrap(),
            "trunk": expected,
            "live_agents": 0,
            "live_agents_limit": 5,
            "threads": [],
        }] })
    );
    // kk ran jj once, naming one exact operation, without a snapshot.
    let reads: Vec<Value> = home.jj_calls()[calls..].to_vec();
    assert_eq!(reads.len(), 1, "{reads:#?}");
    let args = reads[0]["args"].as_array().unwrap();
    assert!(
        args.contains(&json!(format!("--at-op={}", heads[0]))),
        "{args:?}"
    );
    assert!(args.contains(&json!("--ignore-working-copy")), "{args:?}");

    // No new jj operation, and the file is as it was.
    assert_eq!(home.op_heads(&repo), heads);
    assert_eq!(
        std::fs::read_to_string(repo.join("src/app.txt")).unwrap(),
        "one\nTWO\nthree\n"
    );

    // With the heads unchanged, the next catch-up runs no jj at all.
    let calls = home.jj_calls().len();
    home.kk(&["ls", "--json"]).expect_ok();
    assert_eq!(home.jj_calls().len(), calls);
    assert_eq!(home.op_heads(&repo), heads);
    assert!(home.events().is_empty(), "{:#?}", home.events());
}

#[test]
fn a_trunk_move_is_one_event_even_when_callers_race() {
    let home = Home::new();
    let repo = home.repo("app");
    home.register(&repo);
    home.kk(&["ls"]).expect_ok();
    assert_eq!(seen(&home)["counter"], 1);

    // A second `kk ls` runs in the middle of the first: after the first
    // noted the counter, while it reads jj. The second saves first.
    move_trunk(&home, &repo, "t1.txt");
    let t1 = trunk(&home, &repo);
    home.jj_fault(
        "race",
        json!({ "match": ["trunk()"], "action": "run", "argv": [KK_TEST, "ls"] }),
    );
    home.kk(&["ls"]).expect_ok();
    let moved = events_of(&home, "trunk_moved");
    assert_eq!(moved.len(), 1, "{moved:#?}");
    // The first caller lost the compare-and-swap, looked again, found the
    // heads already saved, and saved nothing more.
    assert_eq!(seen(&home)["counter"], 2);
    assert_eq!(seen(&home)["trunk"], json!(t1));

    // Eight callers at once still make one event.
    move_trunk(&home, &repo, "t2.txt");
    let t2 = trunk(&home, &repo);
    let children: Vec<_> = (0..8)
        .map(|_| {
            let mut command = home.command(KK_TEST);
            command
                .args(["ls", "--json"])
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    for child in children {
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{output:?}");
        let listed: Value = serde_json::from_slice(&output.stdout).unwrap();
        // A caller that gave up after three tries still printed a trunk.
        assert!(listed["repos"][0]["trunk"].is_string(), "{listed}");
    }
    let moved = events_of(&home, "trunk_moved");
    assert_eq!(moved.len(), 2, "{moved:#?}");
    assert_eq!(
        moved[1]["detail"],
        json!(format!(r#"{{"from":"{t1}","to":"{t2}"}}"#))
    );
    assert_eq!(seen(&home)["trunk"], json!(t2));
}

#[test]
fn two_operation_heads_are_joined_once_under_the_repo_lock() {
    let home = Home::new();
    let repo = home.repo("app");
    let repo_id = home.register(&repo);
    home.kk(&["ls"]).expect_ok();

    // A jj command run at an older operation leaves a second head, as two
    // jj commands at once can.
    let older = home.jj(
        &repo,
        &["op", "log", "--no-graph", "-n2", "-T", r#"id ++ "\n""#],
    );
    let older = older.lines().nth(1).unwrap();
    home.jj(
        &repo,
        &[
            &format!("--at-op={older}"),
            "--ignore-working-copy",
            "describe",
            "-m",
            "a second head",
        ],
    );
    let two = home.op_heads(&repo);
    assert_eq!(two.len(), 2);

    // While another program holds the repo lock, catch-up skips the repo.
    let lock = home
        .try_lock(&format!("repo-{repo_id}.lock"))
        .expect("take the repo lock");
    let calls = home.jj_calls().len();
    let run = home.kk(&["ls"]);
    run.expect_ok();
    assert!(run.stderr.contains("repo lock"), "{}", run.stderr);
    assert_eq!(home.jj_calls().len(), calls);
    assert_eq!(home.op_heads(&repo), two);
    drop(lock);

    // Now one ordinary jj command joins the heads, and kiki reads again.
    let run = home.kk(&["ls", "--json"]);
    run.expect_ok();
    assert!(run.stderr.is_empty(), "{}", run.stderr);
    let joins: Vec<Value> = home.jj_calls()[calls..]
        .iter()
        .filter(|call| call["args"].as_array().unwrap().contains(&json!("op")))
        .cloned()
        .collect();
    assert_eq!(joins.len(), 1, "{joins:#?}");
    let one = home.op_heads(&repo);
    assert_eq!(one.len(), 1);
    let joined = events_of(&home, "operation_heads_joined");
    assert_eq!(joined.len(), 1);
    let detail: Value = serde_json::from_str(joined[0]["detail"].as_str().unwrap()).unwrap();
    assert_eq!(detail, json!({ "heads": two, "head": one[0] }));
    assert_eq!(run.json()["repos"][0]["trunk"], json!(trunk(&home, &repo)));
    assert_eq!(seen(&home)["op_heads"], json!(json!(one).to_string()));

    // Nothing is left to join.
    let calls = home.jj_calls().len();
    home.kk(&["ls"]).expect_ok();
    assert_eq!(home.jj_calls().len(), calls);
}

#[test]
fn an_unexpected_heads_folder_is_reported_and_left_alone() {
    let home = Home::new();
    let repo = home.repo("app");
    home.register(&repo);
    home.kk(&["ls"]).expect_ok();
    let stray = repo.join(".jj/repo/op_heads/heads/notes.txt");
    std::fs::write(&stray, "").unwrap();

    let calls = home.jj_calls().len();
    for _ in 0..2 {
        let run = home.kk(&["ls"]);
        run.expect_ok();
        assert!(
            run.stderr.contains("skipped") && run.stderr.contains("notes.txt"),
            "{}",
            run.stderr
        );
    }
    // No jj ran on a folder kiki could not understand, the reason is
    // saved, and the problem is one event however often it is seen.
    assert_eq!(home.jj_calls().len(), calls);
    assert!(
        seen(&home)["problem"]
            .as_str()
            .unwrap()
            .contains("notes.txt")
    );
    assert_eq!(events_of(&home, "repo_unreadable").len(), 1);

    std::fs::remove_file(&stray).unwrap();
    let run = home.kk(&["ls"]);
    run.expect_ok();
    assert!(run.stderr.is_empty(), "{}", run.stderr);
    assert_eq!(seen(&home)["problem"], Value::Null);
    assert_eq!(events_of(&home, "repo_readable").len(), 1);
}
