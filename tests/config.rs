//! Fast end-to-end tests of the settings file and `kk config`.
//!
//! The rules are in `docs/reference/book/11-configuration.md` and
//! `docs/reference/book/09-commands.md#kk-config`.

use crate::support;

use serde_json::{Value, json};
use support::Home;

/// The "Full example" file in the configuration chapter, which "holds every
/// key with its default value". Reading it from the book keeps this test
/// and the contract in step.
fn book_example() -> String {
    let chapter = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/docs/reference/book/11-configuration.md"
    ))
    .unwrap();
    let section = chapter.split("## Full example").nth(1).unwrap();
    let block = section.split("```toml\n").nth(1).unwrap();
    block.split("```").next().unwrap().to_string()
}

/// `kk config show --json` run in `dir`.
fn show(home: &Home, dir: &std::path::Path) -> Value {
    let run = home.kk_in(dir, &["config", "show", "--json"]);
    run.expect_ok();
    run.json()
}

/// The `settings` list of `kk config show --json`, as key to
/// `(value, source)`.
fn settings(shown: &Value) -> Vec<(String, Value, String)> {
    shown["settings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            (
                entry["key"].as_str().unwrap().to_string(),
                entry["value"].clone(),
                entry["source"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

#[test]
fn with_no_file_every_key_has_its_default() {
    let home = Home::new();

    let path = home.kk(&["config", "path"]);
    path.expect_ok();
    assert_eq!(path.stdout.trim(), home.config_path().to_str().unwrap());

    let get = home.kk(&["config", "get", "limits.live_agents", "--json"]);
    get.expect_ok();
    assert_eq!(
        get.json(),
        json!({ "key": "limits.live_agents", "value": 5, "source": "default" })
    );
    let text = home.kk(&["config", "get", "update.quiet_period"]);
    text.expect_ok();
    assert_eq!(text.stdout, "2s\n");

    let shown = show(&home, home.path());
    assert_eq!(shown["exists"], json!(false));
    assert!(
        settings(&shown)
            .iter()
            .all(|(_, _, source)| source == "default")
    );
    assert_eq!(shown["mistakes"], json!([]));
}

#[test]
fn the_books_full_example_is_read_without_mistakes_and_changes_nothing() {
    let home = Home::new();
    let defaults = settings(&show(&home, home.path()));

    home.write_config(&book_example());
    let shown = show(&home, home.path());
    assert_eq!(shown["mistakes"], json!([]), "{shown:#}");
    let from_file = settings(&shown);
    assert_eq!(from_file.len(), defaults.len());
    for ((key, value, source), (default_key, default, _)) in from_file.iter().zip(&defaults) {
        assert_eq!(key, default_key);
        assert_eq!(value, default, "{key}");
        // The example names every key.
        assert_eq!(source, "user", "{key} is not in the book's example");
    }
    // A command works as with no file at all.
    home.kk(&["ls", "--json"]).expect_ok();
}

#[test]
fn a_repo_table_wins_over_the_rest_of_the_file_in_that_repo_only() {
    let home = Home::new();
    let shop = home.repo("shop");
    let blog = home.repo("blog");
    home.jj(&shop, &["workspace", "add", "../shop-kiki-cart"]);
    home.write_config(
        r#"[limits]
live_agents = 6

[repo."~/shop".limits]
live_agents = 8

[repo."~/shop".arrive.parent]
checks   = ["cargo test", "codex review"]
approval = "human"
"#,
    );

    let get = |dir: &std::path::Path, key: &str| {
        let run = home.kk_in(dir, &["config", "get", key, "--json"]);
        run.expect_ok();
        let answer = run.json();
        (answer["value"].clone(), answer["source"].clone())
    };
    // In the repo, in a folder inside it, and in one of its workspaces.
    for dir in [
        shop.clone(),
        shop.join("src"),
        home.path().join("shop-kiki-cart"),
    ] {
        assert_eq!(get(&dir, "limits.live_agents"), (json!(8), json!("repo")));
        assert_eq!(
            get(&dir, "arrive.parent.checks"),
            (json!(["cargo test", "codex review"]), json!("repo"))
        );
    }
    // Elsewhere, the rest of the file.
    assert_eq!(get(&blog, "limits.live_agents"), (json!(6), json!("user")));
    assert_eq!(
        get(home.path(), "limits.live_agents"),
        (json!(6), json!("user"))
    );
    assert_eq!(
        get(&blog, "arrive.parent.approval"),
        (json!("none"), json!("default"))
    );

    let text = home.kk_in(&shop, &["config", "show"]);
    text.expect_ok();
    assert!(text.stdout.contains("repo  ~/shop\n"), "{}", text.stdout);
    let line = text
        .stdout
        .lines()
        .find(|line| line.starts_with("limits.live_agents "))
        .unwrap();
    assert!(line.ends_with("  repo"), "{line}");
    assert!(line.contains(" 8 "), "{line}");
}

#[test]
fn a_wrong_value_stops_commands_with_code_2_but_not_hooks() {
    let home = Home::new();
    let repo = home.repo("shop");
    home.write_config("[limits]\nlive_agents = \"five\"\n");

    // Every command exits 2, naming the file, the line, and the key.
    for args in [
        vec!["ls"],
        vec!["init"],
        vec!["repo", "ls"],
        vec!["config", "get", "limits.live_agents"],
    ] {
        let run = home.kk_in(&repo, &args);
        run.expect_code(2);
        let file = home.config_path();
        assert!(
            run.stderr
                .contains(&format!("{} line 2: limits.live_agents", file.display())),
            "{args:?}: {}",
            run.stderr
        );
        assert!(run.stderr.contains("must be a whole number, not text"));
    }
    let json = home.kk(&["ls", "--json"]);
    json.expect_code(2);
    assert_eq!(json.json()["error"]["reason"], json!("config_invalid"));
    assert_eq!(json.json()["error"]["next"], json!(["kk config show"]));
    assert!(!home.database().exists());

    // A hook lets the agent go on and does nothing.
    let hook = home.kk_in(&repo, &["hook", "Stop"]);
    hook.expect_ok();
    assert!(hook.stdout.is_empty() && hook.stderr.is_empty());

    // `kk config show` and `kk config path` still work, to find the mistake.
    let shown = show(&home, &repo);
    assert_eq!(
        shown["mistakes"],
        json!([{
            "line": 2,
            "key": "limits.live_agents",
            "message": "limits.live_agents must be a whole number, not text",
            "severity": "error",
        }])
    );
    home.kk(&["config", "path"]).expect_ok();
    let text = home.kk(&["config", "show"]);
    text.expect_ok();
    assert!(
        text.stdout
            .contains("Mistakes in the file:\n  error  line 2: ")
    );
}

#[test]
fn each_kind_of_mistake_names_its_key_and_line() {
    let home = Home::new();
    let cases = [
        (
            "[defaults]\npermissions = \"unchecked\"\n",
            "line 2: defaults.permissions cannot be \"unchecked\"",
        ),
        (
            "[repo.\"/code/shop\".defaults]\npermissions = \"unchecked\"\n",
            "line 2: repo.\"/code/shop\".defaults.permissions cannot be \"unchecked\"",
        ),
        (
            "[harness.claude-code]\nargs = [\"--model\", \"opus\", \"--permission-mode=bypassPermissions\"]\n",
            "line 2: harness.claude-code.args may not set a permission mode",
        ),
        (
            "[harness.codex]\nargs = [\"--yolo\"]\n",
            "line 2: harness.codex.args may not set a permission mode",
        ),
        (
            "[update]\nquiet_period = \"2 seconds\"\n",
            "line 2: update.quiet_period must be a whole number and a unit",
        ),
        (
            "[done]\nask_attempts = 8\n",
            "line 2: done.ask_attempts must be from 0 to 7, not 8",
        ),
        (
            "[cleanup]\ntrash_days = 0\n",
            "line 2: cleanup.trash_days must be from 1",
        ),
        (
            "[arrive.parent]\napproval = \"pr\"\n",
            "line 2: arrive.parent.approval must be \"none\" or \"human\", not \"pr\"",
        ),
        (
            "[harness.codex]\naccounts = [\"Work\"]\n",
            "line 2: harness.codex.accounts may hold only lowercase letters",
        ),
        (
            "[paths]\nworkspaces_root = \"kiki\"\n",
            "line 2: paths.workspaces_root must be a full path",
        ),
        ("limits = 5\n", "line 1: limits must be a table"),
        (
            "[notifications]\nprovider = \"command\"\n",
            "notifications.command must name a program",
        ),
        (
            "[github]\nprs = \"yes\"\n",
            "line 2: github.prs must be true or false, not text",
        ),
        (
            "[limits]\nlive_agents = 5\nlive_agents = 6\n",
            "line 3: the file is not valid TOML",
        ),
    ];
    for (file, expected) in cases {
        home.write_config(file);
        let run = home.kk(&["ls"]);
        run.expect_code(2);
        assert!(
            run.stderr.contains(expected),
            "for {file:?}, wanted {expected:?} in:\n{}",
            run.stderr
        );
    }
}

#[test]
fn unknown_keys_are_warnings_and_repo_only_keys_stay_global() {
    let home = Home::new();
    let repo = home.repo("shop");
    home.write_config(
        r#"[limits]
live_agent = 3

[colours]
x = 1

[repo."~/shop".rex]
bin = "/opt/rex"

[repo."~/shop".paths]
state_dir = "~/elsewhere"
"#,
    );

    let run = home.kk_in(&repo, &["ls", "--json"]);
    run.expect_ok();
    run.json();
    let file = home.config_path().display().to_string();
    for expected in [
        format!("kk: {file} line 2: limits.live_agent is not a setting kiki knows"),
        format!("kk: {file} line 4: colours is not a setting kiki knows"),
        format!("kk: {file} line 8: repo.\"~/shop\".rex.bin cannot be set for one repo"),
        format!("kk: {file} line 11: repo.\"~/shop\".paths.state_dir cannot be set for one repo"),
    ] {
        assert!(run.stderr.contains(&expected), "{}", run.stderr);
    }
    // The ignored values were not used.
    let shown = show(&home, &repo);
    let found = settings(&shown);
    let rex = found.iter().find(|(key, ..)| key == "rex.bin").unwrap();
    assert_eq!((&rex.1, rex.2.as_str()), (&json!("rex"), "default"));
    assert_eq!(shown["mistakes"].as_array().unwrap().len(), 4);
    assert!(home.state_dir().join("state.db").is_file());
}

#[test]
fn a_settings_file_inside_the_repo_is_ignored() {
    let home = Home::new();
    let repo = home.repo("shop");
    std::fs::create_dir_all(repo.join(".kiki")).unwrap();
    for file in [".kiki/config.toml", ".kiki.toml", "kiki.toml"] {
        std::fs::write(repo.join(file), "[limits]\nlive_agents = 99\n").unwrap();
    }
    let run = home.kk_in(&repo, &["config", "get", "limits.live_agents", "--json"]);
    run.expect_ok();
    assert_eq!(run.json()["value"], json!(5));
    assert_eq!(run.json()["source"], json!("default"));
}

#[test]
fn state_dir_moves_the_database() {
    let home = Home::new();
    home.write_config("[paths]\nstate_dir = \"~/kiki-state\"\n");
    home.kk(&["ls"]).expect_ok();
    assert!(home.path().join("kiki-state/state.db").is_file());
    assert!(!home.database().exists());
}

#[test]
fn show_notes_a_pr_approval_that_has_no_effect() {
    let home = Home::new();
    home.write_config("[arrive.trunk]\napproval = \"pr\"\n");
    let shown = show(&home, home.path());
    assert_eq!(
        shown["notes"],
        json!(["arrive.trunk.approval = \"pr\" has no effect while github.prs is false"])
    );
    home.write_config("[arrive.trunk]\napproval = \"pr\"\n[github]\nprs = true\n");
    assert_eq!(show(&home, home.path())["notes"], json!([]));
}

#[test]
fn in_place_checks_are_a_setting_that_takes_only_true_or_false() {
    let home = Home::new();
    let repo = home.repo("shop");
    home.write_config("[arrive.parent]\nin_place = true\n");
    home.kk_in(&repo, &["ls"]).expect_ok();
    let run = home.kk_in(&repo, &["config", "get", "arrive.parent.in_place"]);
    run.expect_ok();
    assert_eq!(run.stdout.trim(), "true");
    home.write_config("[arrive.trunk]\nin_place = \"yes\"\n");
    let run = home.kk_in(&repo, &["ls"]);
    run.expect_code(2);
    assert!(
        run.stderr.contains("arrive.trunk.in_place"),
        "{}",
        run.stderr
    );
}

#[test]
fn get_refuses_an_unknown_key_and_config_is_for_the_owner() {
    let home = Home::new();
    let run = home.kk(&["config", "get", "limits.agents"]);
    run.expect_code(2);
    assert!(run.stderr.contains("limits.agents is not a setting"));

    let agent = [("KIKI_THREAD", "0198c1b2-7a44-7c1e-9f0a-2f1d5f6f3a11")];
    home.kk_env(home.path(), &["config", "show"], &agent)
        .expect_code(3);
}
