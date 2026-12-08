//! Accounts and `kk account`, end to end with the scripted harness, which
//! plays each harness's sign-in report. No test needs a real login. See
//! `docs/reference/book/13-architecture/harness-adapter.md#accounts`,
//! `docs/reference/book/09-commands.md#kk-account`, and the "Accounts"
//! table in `docs/reference/book/14-testing.md`.

use crate::support;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};
use support::{Home, Thread, wait_for};

const SOON: Duration = Duration::from_secs(10);
const TWO: &str = "[harness.claude-code]\naccounts = [\"default\", \"second\"]\n";

struct Setup {
    home: Home,
    repo: PathBuf,
    repo_id: String,
}

fn setup(config: &str) -> Setup {
    let home = Home::new();
    home.write_config(config);
    let repo = home.repo("app");
    let repo_id = home.register(&repo);
    Setup {
        home,
        repo,
        repo_id,
    }
}

impl Setup {
    fn thread(&self, slug: &str) -> Thread {
        self.home.add_thread(&self.repo, &self.repo_id, slug)
    }

    fn folder(&self, harness: &str, account: &str) -> PathBuf {
        self.home
            .state_dir()
            .join("accounts")
            .join(harness)
            .join(account)
    }

    /// Makes an account folder as `kk account login` would leave it, for
    /// tests about something else.
    fn signed_in_folder(&self, harness: &str, account: &str) -> PathBuf {
        let folder = self.folder(harness, account);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// Sets what the fake harness reports for each account folder.
    fn auth(&self, auth: Value) {
        let path = self.home.layout().harness().join("auth.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, auth.to_string()).unwrap();
    }

    fn account_of(&self, thread: &Thread) -> String {
        let rows = self.home.rows(&format!(
            "SELECT t.account AS thread, s.account AS session FROM threads t
             JOIN sessions s ON s.thread_id = t.thread_id
             WHERE t.thread_id = '{}' ORDER BY s.attempt DESC",
            thread.id
        ));
        assert_eq!(rows[0]["thread"], rows[0]["session"]);
        rows[0]["thread"].as_str().unwrap().to_string()
    }

    /// The environment that the thread's harness started with.
    fn harness_env(&self, thread: &Thread) -> Value {
        wait_for("the harness to start", SOON, || {
            self.home
                .harness_starts()
                .into_iter()
                .rev()
                .find(|start| start["thread"] == *thread.id)
        })["env"]
            .clone()
    }

    fn mark(&self, account: &str, until: i64) {
        let now = self.home.now_ms();
        self.home.write_db(|tx| {
            tx.execute(
                "INSERT INTO account_limits (harness, account, seen_at, until)
                 VALUES ('claude-code', ?1, ?2, ?3)",
                rusqlite::params![account, now, until],
            )
            .unwrap();
        });
    }
}

fn is_link_to(link: &Path, target: &Path) -> bool {
    link.symlink_metadata()
        .is_ok_and(|meta| meta.file_type().is_symlink())
        && std::fs::read_link(link).unwrap() == target
}

#[test]
fn two_signed_in_accounts_take_turns_and_each_harness_gets_its_folder() {
    let s = setup(TWO);
    let second = s.signed_in_folder("claude-code", "second");
    let (a, b) = (s.thread("a"), s.thread("b"));

    // The first thread takes the account listed first, since neither has
    // a live agent. The second goes where fewer agents run.
    s.home
        .drive_env(&["start", &a.id], &[("ANTHROPIC_API_KEY", "sk-test")])
        .expect_ok();
    s.home.drive(&["start", &b.id]).expect_ok();
    assert_eq!(s.account_of(&a), "default");
    assert_eq!(s.account_of(&b), "second");

    let env_a = s.harness_env(&a);
    assert!(env_a.get("CLAUDE_CONFIG_DIR").is_none(), "{env_a}");
    // A key where kiki runs would override the folder's login, so the
    // harness never gets it.
    assert!(env_a.get("ANTHROPIC_API_KEY").is_none(), "{env_a}");
    let env_b = s.harness_env(&b);
    assert_eq!(env_b["CLAUDE_CONFIG_DIR"], json!(second));
    // With more than one account listed, Claude Code is told not to ask
    // before a conversation moves between them.
    for env in [&env_a, &env_b] {
        assert_eq!(env["CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG"], "1");
    }

    // The account folder links to your own settings, skills, and
    // conversations, and keeps its plugins and login to itself. Kiki
    // wrote nothing in ~/.claude.
    let own = s.home.path().join(".claude");
    for name in [
        "settings.json",
        "CLAUDE.md",
        "projects",
        "skills",
        "history.jsonl",
    ] {
        assert!(is_link_to(&second.join(name), &own.join(name)), "{name}");
    }
    assert!(second.join("plugins").symlink_metadata().is_err());
    assert!(!own.exists());

    // Both harnesses reported in with the folder they were meant to have.
    wait_for("both sessions to start", SOON, || {
        let rows = s
            .home
            .rows("SELECT * FROM sessions WHERE state = 'running'");
        (rows.len() == 2).then_some(())
    });
    assert!(
        !s.home
            .events()
            .iter()
            .any(|event| event["kind"] == "wrong_account_folder")
    );
}

#[test]
fn with_no_listed_account_signed_in_nothing_starts() {
    let s = setup(TWO);
    s.auth(json!({"default": false}));
    let thread = s.thread("a");

    let run = s.home.drive(&["start", &thread.id]);
    run.expect_code(5);
    assert!(run.stderr.contains("kk account login"), "{}", run.stderr);
    assert!(s.home.rows("SELECT * FROM sessions").is_empty());
    assert!(s.home.rex_starts().is_empty(), "the Rex server started");
    // The account `second` has no folder, so the harness was not even
    // asked about it, and no folder was made.
    assert!(!s.folder("claude-code", "second").exists());
}

#[test]
fn a_limit_mark_keeps_new_work_away_until_every_account_has_one() {
    let s = setup(TWO);
    s.signed_in_folder("claude-code", "second");
    let now = s.home.now_ms();

    // `w` takes `default`, the first listed, when both are free.
    let w = s.thread("w");
    s.home.drive(&["start", &w.id]).expect_ok();
    assert_eq!(s.account_of(&w), "default");

    // `second` now has fewer live agents, but a mark keeps new work away.
    s.mark("second", now + 3_600_000);
    let x = s.thread("x");
    s.home.drive(&["start", &x.id]).expect_ok();
    assert_eq!(s.account_of(&x), "default");

    // With a mark on every signed-in account, the one whose mark ends
    // first is taken.
    s.mark("default", now + 7_200_000);
    let y = s.thread("y");
    s.home.drive(&["start", &y.id]).expect_ok();
    assert_eq!(s.account_of(&y), "second");

    // A mark that has ended counts for nothing, so the account with fewer
    // live agents wins again.
    s.home.advance_clock(Duration::from_secs(3 * 3600));
    let z = s.thread("z");
    s.home.drive(&["start", &z.id]).expect_ok();
    assert_eq!(s.account_of(&z), "second");
}

#[test]
fn an_account_flag_wins_but_must_be_listed_and_signed_in() {
    let s = setup(TWO);
    s.signed_in_folder("claude-code", "second");
    let thread = s.thread("a");

    let run = s.home.drive(&["start", &thread.id, "new", "third"]);
    run.expect_code(2);
    assert!(
        run.stderr.contains("[harness.claude-code] accounts"),
        "{}",
        run.stderr
    );

    s.auth(json!({s.folder("claude-code", "second").display().to_string(): false}));
    s.home
        .drive(&["start", &thread.id, "new", "second"])
        .expect_code(5);

    s.auth(json!({}));
    s.home
        .drive(&["start", &thread.id, "new", "second"])
        .expect_ok();
    assert_eq!(s.account_of(&thread), "second");
}

#[test]
fn account_ls_shows_logins_live_agents_folders_and_limit_marks() {
    let s = setup(TWO);
    let second = s.signed_in_folder("claude-code", "second");
    s.auth(json!({
        "default": {"signed_in": true, "email": "ana@example.com", "expires": "2027-02-11T09:00:00Z"},
        second.display().to_string(): {"signed_in": true, "email": "ana@work.example", "expires": "2027-01-30T17:04:11Z"},
    }));
    let thread = s.thread("a");
    s.home.drive(&["start", &thread.id]).expect_ok();
    let now = s.home.now_ms();
    s.mark("second", now + 5 * 3_600_000);

    let run = s.home.kk(&["account", "ls", "--json"]);
    run.expect_ok();
    let out = run.json();
    let harnesses = out["harnesses"].as_array().unwrap();
    assert_eq!(harnesses[0]["harness"], "claude-code");
    let accounts = &harnesses[0]["accounts"];
    assert_eq!(
        accounts[0],
        json!({
            "name": "default",
            "folder": s.home.path().join(".claude"),
            "signed_in": true,
            "signed_in_as": "ana@example.com",
            "login_ends": "2027-02-11T09:00:00Z",
            "live_agents": 1,
            "limit_seen": null,
            "limit_until": null,
        })
    );
    assert_eq!(accounts[1]["folder"], json!(second));
    assert_eq!(accounts[1]["signed_in_as"], "ana@work.example");
    assert_eq!(accounts[1]["live_agents"], 0);
    assert_eq!(accounts[1]["limit_seen"], "2026-12-01T00:00:00Z");
    assert_eq!(accounts[1]["limit_until"], "2026-12-01T05:00:00Z");
    // Codex's `default` is your own `~/.codex` (D-0035). Its hooks are
    // not trusted yet, and Claude Code has no such field.
    assert_eq!(harnesses[1]["harness"], "codex");
    let codex = &harnesses[1]["accounts"][0];
    assert_eq!(codex["folder"], json!(s.home.path().join(".codex")));
    assert_eq!(codex["signed_in"], true);
    assert_eq!(codex["hooks_trusted"], false);
    assert!(accounts[0].get("hooks_trusted").is_none());

    let run = s
        .home
        .kk_env(s.home.path(), &["account", "ls"], &[("TZ", "UTC")]);
    run.expect_ok();
    let text = run.stdout;
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "claude-code");
    assert!(
        lines[1].starts_with("  default  signed in as ana@example.com "),
        "{text}"
    );
    assert!(
        lines[1].contains("until 2027-02-11  1 live  ~/.claude"),
        "{text}"
    );
    assert!(
        lines[2]
            .contains("until 2027-01-30  0 live  ~/.local/share/kiki/accounts/claude-code/second"),
        "{text}"
    );
    assert!(
        lines[3].ends_with("usage limit seen at 00:00; no new work here until 05:00"),
        "{text}"
    );
    assert_eq!(lines[4], "codex");
    assert!(
        lines[5].contains("default  signed in ")
            && lines[5].contains(" ~/.codex ")
            && lines[5].ends_with("  hooks not trusted"),
        "{text}"
    );

    // Once trusted, the list says so.
    s.home.trust_codex("default");
    let out = s.home.kk(&["account", "ls", "--json"]).json();
    assert_eq!(out["harnesses"][1]["accounts"][0]["hooks_trusted"], true);
    let text = s.home.kk(&["account", "ls"]).stdout;
    let line = text.lines().nth(5).unwrap();
    assert!(line.ends_with("  hooks trusted"), "{text}");

    // Asking is all kiki does: the harness was asked, and no login was
    // read. An agent may not run it.
    s.home
        .kk_env(
            s.home.path(),
            &["account", "ls"],
            &[("KIKI_THREAD", &thread.id)],
        )
        .expect_code(3);
}

#[test]
fn account_login_runs_the_harness_sign_in_in_your_terminal() {
    let s = setup(TWO);

    // It needs you at a terminal, the owner, and a listed name.
    s.home.kk(&["account", "login", "second"]).expect_code(3);
    let run = s
        .home
        .kk_at_terminal(s.home.path(), &["account", "login", "third"])
        .finish();
    run.expect_code(2);
    assert!(
        run.stderr.contains("[harness.claude-code] accounts"),
        "{}",
        run.stderr
    );
    let run = s
        .home
        .kk_at_terminal_env(
            s.home.path(),
            &["account", "login", "second"],
            &[("KIKI_THREAD", "t")],
        )
        .finish();
    run.expect_code(3);
    assert!(!s.folder("claude-code", "second").exists());

    // The harness's own command asks, and you answer in the terminal.
    let mut terminal = s.home.kk_at_terminal_env(
        s.home.path(),
        &["account", "login", "second", "--json"],
        &[("ANTHROPIC_API_KEY", "sk-test")],
    );
    terminal.wait_for("Paste the code");
    terminal.type_line("ana@work.example");
    let run = terminal.finish();
    run.expect_ok();
    let folder = s.folder("claude-code", "second");
    assert_eq!(
        run.json(),
        json!({
            "harness": "claude-code",
            "name": "second",
            "folder": folder,
            "signed_in": true,
            "signed_in_as": "ana@work.example",
            "login_ends": null,
        })
    );
    // The folder and its links were made first, and the sign-in ran
    // pointed at it, at the terminal, without the key that would win over
    // the folder's login.
    assert!(is_link_to(
        &folder.join("settings.json"),
        &s.home.path().join(".claude/settings.json")
    ));
    // It may come to hold a login file, so only you may open it.
    let mode = std::fs::metadata(&folder).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    let login = s
        .home
        .harness_log()
        .into_iter()
        .find(|entry| entry["kind"] == "login")
        .unwrap();
    assert_eq!(login["account"], json!(folder));
    assert_eq!(login["terminal"], true);
    assert_eq!(login["overrides"], json!([]));

    // A sign-in that fails is reported, with code 1.
    let mut terminal = s
        .home
        .kk_at_terminal(s.home.path(), &["account", "login", "default"]);
    terminal.wait_for("Paste the code");
    terminal.type_line("fail");
    terminal.finish().expect_code(1);
}

#[test]
fn codex_login_gets_the_words_after_the_dashes_and_uses_codex_own_folder_for_default() {
    let s = setup("[harness.codex]\naccounts = [\"default\", \"work\"]\n");
    let mut terminal = s.home.kk_at_terminal(
        s.home.path(),
        &[
            "account",
            "login",
            "default",
            "--harness",
            "codex",
            "--",
            "--device-auth",
        ],
    );
    terminal.wait_for("Paste the code");
    terminal.type_line("");
    let run = terminal.finish();
    run.expect_ok();
    assert!(
        run.stdout.contains("default (codex): signed in"),
        "{}",
        run.stdout
    );
    let login = s
        .home
        .harness_log()
        .into_iter()
        .find(|entry| entry["kind"] == "login")
        .unwrap();
    assert_eq!(login["args"], json!(["login", "--device-auth"]));
    // `default` is your own `~/.codex`: `CODEX_HOME` stays unset, and kiki
    // makes no folder for it (D-0035).
    assert_eq!(login["account"], "default");
    assert!(!s.folder("codex", "default").exists());

    // An extra account gets a folder that kiki makes, linked to yours.
    let mut terminal = s.home.kk_at_terminal(
        s.home.path(),
        &["account", "login", "work", "--harness", "codex"],
    );
    terminal.wait_for("Paste the code");
    terminal.type_line("");
    terminal.finish().expect_ok();
    let home = s.folder("codex", "work");
    let login = s
        .home
        .harness_log()
        .into_iter()
        .filter(|entry| entry["kind"] == "login")
        .nth(1)
        .unwrap();
    assert_eq!(login["account"], json!(home));
    assert!(is_link_to(
        &home.join("AGENTS.md"),
        &s.home.path().join(".codex/AGENTS.md")
    ));
}

#[test]
fn a_login_file_that_nobody_may_read_never_stops_kiki() {
    // Kiki must never open a login. A login file that nobody may read
    // proves it: every step works around it.
    let s = setup(TWO);
    let second = s.signed_in_folder("claude-code", "second");
    let login = second.join(".credentials.json");
    std::fs::write(&login, "secret").unwrap();
    std::fs::set_permissions(&login, std::fs::Permissions::from_mode(0o000)).unwrap();

    s.home.kk(&["account", "ls"]).expect_ok();
    let thread = s.thread("a");
    s.home
        .drive(&["start", &thread.id, "new", "second"])
        .expect_ok();
    wait_for("the session to start", SOON, || {
        let rows = s
            .home
            .rows("SELECT * FROM sessions WHERE state = 'running'");
        (rows.len() == 1).then_some(())
    });
    s.home.kk(&["ls"]).expect_ok();

    let meta = std::fs::metadata(&login).unwrap();
    assert_eq!(meta.permissions().mode() & 0o777, 0o000);
    std::fs::set_permissions(&login, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(std::fs::read_to_string(&login).unwrap(), "secret");
}

/// The fake Codex that `kk account trust` started, once it has started.
fn trust_run(home: &Home) -> Value {
    wait_for("the trust run's Codex to start", SOON, || {
        home.harness_starts()
            .into_iter()
            .find(|entry| entry["env"].get("KIKI_TRUST").is_some())
    })
}

#[test]
fn a_codex_thread_needs_trusted_hooks_and_kk_account_trust_records_it() {
    let s = setup("[harness.codex]\naccounts = [\"default\", \"work\"]\n");
    s.signed_in_folder("codex", "work");

    // Without trust, `kk new` refuses before it makes anything, and says
    // what to run.
    let run = s.home.kk_in(
        &s.repo,
        &[
            "new",
            "x",
            "--harness",
            "codex",
            "--account",
            "default",
            "--json",
        ],
    );
    run.expect_code(4);
    let error = &run.json()["error"];
    assert_eq!(error["reason"], "hooks_not_trusted");
    assert!(
        error
            .to_string()
            .contains("kk account trust default --harness codex"),
        "{error}"
    );
    assert!(s.home.rows("SELECT * FROM threads").is_empty());
    assert!(s.home.harness_starts().is_empty());

    // `kk account trust` opens Codex in a Rex terminal with kiki's hooks.
    // Codex does not run them yet.
    let trusting = s
        .home
        .spawn_kk(s.home.path(), &["account", "trust", "default", "--json"]);
    let started = trust_run(&s.home);
    // `default` is your own `~/.codex`, and this Codex is no thread's.
    assert!(started["env"].get("CODEX_HOME").is_none());
    assert!(started["env"].get("KIKI_THREAD").is_none());
    assert_eq!(started["args"][0], "-c");
    assert!(
        s.home
            .harness_log()
            .iter()
            .any(|entry| entry["kind"] == "hooks_untrusted")
    );

    // You trust them with `/hooks`, then `/clear` starts a conversation,
    // whose `SessionStart` hook reports in.
    let session = started["session"].as_str().unwrap();
    s.home.send_prompt(session, "/hooks");
    s.home.send_prompt(session, "/clear");
    let run = trusting.finish();
    run.expect_ok();
    assert_eq!(run.json()["hooks_trusted"], true);
    assert!(run.stderr.contains("/hooks"), "{}", run.stderr);
    // The trust terminal is closed once it has done its job.
    assert!(
        s.home
            .rex_requests()
            .iter()
            .any(|request| request["method"] == "session.destroy")
    );
    let out = s.home.kk(&["account", "ls", "--json"]).json();
    let codex = &out["harnesses"][1]["accounts"];
    assert_eq!(codex[0]["hooks_trusted"], true);
    // Each account trusts on its own.
    assert_eq!(codex[1]["hooks_trusted"], false);

    // Now a Codex thread starts, and its hooks run.
    s.home
        .kk_in(
            &s.repo,
            &[
                "new",
                "x",
                "--harness",
                "codex",
                "--account",
                "default",
                "--json",
            ],
        )
        .expect_ok();
    let run = s.home.kk_in(
        &s.repo,
        &[
            "new",
            "y",
            "--harness",
            "codex",
            "--account",
            "work",
            "--json",
        ],
    );
    run.expect_code(4);
    assert!(
        run.stdout.contains("kk account trust work --harness codex"),
        "{}",
        run.stdout
    );

    // A kiki whose hooks differ, as after an upgrade, has another
    // fingerprint, so the old trust no longer counts.
    s.home.write_db(|tx| {
        tx.execute("UPDATE hook_trust SET definition_hash = 'older-kk'", [])
            .unwrap();
    });
    let run = s.home.kk_in(
        &s.repo,
        &[
            "new",
            "z",
            "--harness",
            "codex",
            "--account",
            "default",
            "--json",
        ],
    );
    run.expect_code(4);
    assert_eq!(run.json()["error"]["reason"], "hooks_not_trusted");

    // Claude Code needs no trust step.
    s.home
        .kk(&["account", "trust", "default", "--harness", "claude-code"])
        .expect_code(2);
}

#[test]
fn a_codex_run_that_never_reports_in_shows_blocked_after_10_seconds() {
    let s = setup("");
    let thread = s.thread("a");
    s.home.write_db(|tx| {
        tx.execute("UPDATE threads SET harness = 'codex'", [])
            .unwrap();
    });
    s.home.trust_codex("default");
    // Codex forgot the trust, as after you revoke it in `/hooks`: kiki
    // still has its record, but the fake Codex runs no hook.
    std::fs::remove_file(s.home.layout().harness().join("codex-trust.json")).unwrap();
    s.home.drive(&["start", &thread.id]).expect_ok();
    wait_for("Codex to start without hooks", SOON, || {
        s.home
            .harness_log()
            .iter()
            .any(|entry| entry["kind"] == "hooks_untrusted")
            .then_some(())
    });

    let agent = |home: &Home| {
        home.kk_in(&s.repo, &["ls", "--json"]).json()["repos"][0]["threads"][0].clone()
    };
    s.home.advance_clock(Duration::from_millis(9_999));
    assert_eq!(agent(&s.home)["agent"], "working");

    s.home.advance_clock(Duration::from_millis(1));
    let row = agent(&s.home);
    assert_eq!(row["agent"], "blocked", "{row}");
    assert_eq!(row["agent_try"], "kk account trust default --harness codex");
    let status = s.home.kk_in(&s.repo, &["status", "--json"]).json();
    let item = status["attention"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["kind"] == "agent_blocked")
        .cloned()
        .unwrap_or_else(|| panic!("no blocked item in {status}"));
    assert_eq!(item["why"], "hooks_not_trusted");
    assert!(
        item["detail"]
            .as_str()
            .unwrap()
            .contains("kk account trust default --harness codex")
    );
}
