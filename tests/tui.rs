//! The TUI that bare `kk` opens. See `docs/reference/book/10-interface/spec.md`
//! and the "Commands and output" table in `docs/reference/book/14-testing.md`.
//!
//! Each test runs the real `kk` on the scripted screen: it draws with
//! ratatui's test backend, types the keys the test wrote down, and prints
//! the screens. So the tests see what a person would, with the real
//! database, files, and jj behind it. One test also runs the shipped `kk`
//! on a real pseudo-terminal.

mod support;

use std::path::{Path, PathBuf};

use serde_json::json;
use support::Home;

/// A home with one registered repo, `kestrel`.
fn setup() -> (Home, PathBuf, String) {
    let home = Home::new();
    let repo = home.repo("kestrel");
    let repo_id = home.register(&repo);
    (home, std::fs::canonicalize(repo).unwrap(), repo_id)
}

/// Gives a thread an agent run. A `planned` run counts as live, so its
/// `turn` decides what the agent shows, and no process is needed.
fn agent(home: &Home, thread: &str, state: &str, turn: Option<&str>, end: Option<&str>) {
    let now = home.now_ms();
    home.write_db(|tx| {
        tx.execute(
            "INSERT INTO sessions (session_id, thread_id, attempt, reason, state, turn,
               end_reason, last_hook_at, deadline, created_at)
             VALUES (?1, ?2, 1, 'new', ?3, ?4, ?5, ?6, ?7, ?6)",
            rusqlite::params![
                kiki::store::new_id(),
                thread,
                state,
                turn,
                end,
                now - 120_000,
                now + 3_600_000,
            ],
        )
        .unwrap();
    });
}

fn set(home: &Home, thread: &str, change: &str) {
    home.write_db(|tx| {
        tx.execute(
            &format!("UPDATE threads SET {change} WHERE thread_id = ?1"),
            [thread],
        )
        .unwrap();
    });
}

/// The line of `screen` that names `thread`.
fn line_of<'a>(screen: &'a str, thread: &str) -> &'a str {
    // The tree comes first. A thread may also have a line in the attention
    // list below it, such as a row-only test thread with no folder.
    screen
        .lines()
        .take_while(|line| !line.starts_with("─ needs you"))
        .find(|line| line.contains(&format!(" {thread} ")) || line.ends_with(thread))
        .unwrap_or_else(|| panic!("no line for {thread} in:\n{screen}"))
}

/// What one thread's row must say: its base glyph, its agent glyph, and
/// its words. Narrow screens keep the words only for a problem.
struct Expect {
    name: &'static str,
    base: &'static str,
    agent: &'static str,
    words: &'static str,
    problem: bool,
}

fn every_state(home: &Home, repo: &Path, repo_id: &str) -> Vec<Expect> {
    let now = home.now_ms();
    // A row is enough for most states, and much faster than a workspace.
    let thread = |name: &str| support::Thread {
        id: home.add_thread_row(repo_id, name, "active"),
        slug: name.to_string(),
        workspace: PathBuf::new(),
    };

    let calm = thread("calm");
    let busy = thread("busy");
    agent(home, &busy.id, "planned", Some("working"), None);
    let done = thread("done-turn");
    agent(home, &done.id, "planned", Some("finished"), None);
    let waiting = thread("waiting");
    agent(home, &waiting.id, "planned", Some("blocked"), None);
    let fresh = thread("fresh");
    agent(home, &fresh.id, "planned", Some("idle"), None);
    let crashed = thread("crashed");
    agent(home, &crashed.id, "ended", None, Some("crashed"));
    let tangled = thread("tangled");
    set(home, &tangled.id, "conflicted = 1");
    let split = thread("split");
    set(home, &split.id, "diverged = 'two heads'");
    let behind = thread("behind-one");
    set(home, &behind.id, &format!("parent_id = '{}'", calm.id));
    home.write_db(|tx| {
        tx.execute(
            "INSERT INTO base_updates (update_id, thread_id, shape, from_commit, to_commit,
               state, created_at)
             VALUES ('u1', ?1, 'move', 'a', 'b', 'waiting', ?2)",
            rusqlite::params![behind.id, now],
        )
        .unwrap();
    });
    let helper = thread("helper-one");
    set(
        home,
        &helper.id,
        &format!("parent_id = '{0}', created_by = '{0}', pinned = 1", busy.id),
    );
    let messy = home.add_thread(repo, repo_id, "messy");
    std::fs::write(messy.workspace.join("notes.txt"), "draft\n").unwrap();
    home.jj(&messy.workspace, &["status"]);
    let old = thread("old-idea");
    set(
        home,
        &old.id,
        &format!("touched_at = {}", now - 30 * 86_400_000),
    );
    let proposed = thread("pitched");
    set(home, &proposed.id, "lifecycle = 'proposed'");
    let landed = thread("merged-in");
    set(
        home,
        &landed.id,
        "lifecycle = 'arrived', arrived_how = 'landed'",
    );
    home.add_thread_row(repo_id, "broken", "failed");
    home.add_thread_row(repo_id, "starting", "creating");

    let expect = |name, base, agent, words, problem| Expect {
        name,
        base,
        agent,
        words,
        problem,
    };
    vec![
        expect("calm", "──", "·", "stopped", false),
        expect("busy", "──", "●", "working", false),
        expect("done-turn", "──", "✓", "finished", false),
        expect("waiting", "──", "◐", "blocked", true),
        expect("fresh", "──", "○", "idle", false),
        expect("crashed", "──", "◐", "blocked: agent crashed", true),
        expect("tangled", "✗", "·", "conflicted", true),
        expect("split", "!", "·", "diverged", true),
        expect("behind-one", "↻", "·", "behind calm", false),
        expect("helper-one", "──", "·", "stopped   helper, pinned", false),
        expect("messy", "──", "·", "unfinished, 1 file", false),
        expect("old-idea", "──", "·", "stale", false),
        expect("pitched", "──", "⇡", "proposed", false),
        expect("merged-in", "──", "⤓", "landed", false),
        expect("broken", "──", "!", "failed: kk inbox", true),
        expect("starting", "──", "…", "creating", false),
    ]
}

#[test]
fn bare_kk_with_no_terminal_or_for_an_agent_prints_kk_ls() {
    let (home, repo, repo_id) = setup();
    home.add_thread(&repo, &repo_id, "offline-sync");

    // No terminal: the same as `kk ls`, text and JSON.
    let ls = home.kk_in(&repo, &["ls"]);
    ls.expect_ok();
    let bare = home.kk_in(&repo, &[]);
    bare.expect_ok();
    assert_eq!(bare.stdout, ls.stdout);
    assert!(bare.stdout.contains("offline-sync"), "{}", bare.stdout);
    let json = home.kk_in(&repo, &["--json"]);
    json.expect_ok();
    assert_eq!(json.json(), home.kk_in(&repo, &["ls", "--json"]).json());

    // The shipped `kk`, with no terminal, does the same.
    let _watching = home.try_lock("watch.lock");
    let mut shipped = home.command(support::KK);
    shipped.current_dir(&repo);
    let shipped = support::Run::of(shipped);
    shipped.expect_ok();
    assert_eq!(shipped.stdout, ls.stdout);
    drop(_watching);

    // At a terminal, an agent and `--json` still get `kk ls`.
    std::fs::create_dir_all(home.layout().screen()).unwrap();
    std::fs::write(home.layout().screen().join("script"), "snap\nkey q\n").unwrap();
    let agent = home.kk_env(&repo, &[], &[("KIKI_THREAD", "some-thread")]);
    agent.expect_ok();
    assert!(!agent.stdout.contains("--- screen ---"));
    assert!(agent.stdout.contains("offline-sync"), "{}", agent.stdout);
    let json = home.kk_in(&repo, &["--json"]);
    assert!(json.json()["repos"].is_array());
}

#[test]
fn with_no_registered_repo_it_names_kk_init_and_quits() {
    let home = Home::new();
    std::fs::create_dir_all(home.layout().screen()).unwrap();
    std::fs::write(home.layout().screen().join("script"), "snap\nkey q\n").unwrap();
    let run = home.kk(&[]);
    run.expect_ok();
    assert!(!run.stdout.contains("--- screen ---"), "{}", run.stdout);
    assert!(run.stdout.contains("kk init"), "{}", run.stdout);
}

#[test]
fn the_tree_shows_children_under_parents_with_the_header_details_and_keys() {
    let (home, repo, repo_id) = setup();
    let sync = home.add_thread(&repo, &repo_id, "offline-sync");
    let retry = home.add_thread(&repo, &repo_id, "sync-retry");
    let screen = home.add_thread(&repo, &repo_id, "sync-screen");
    let login = home.add_thread(&repo, &repo_id, "fix-login");
    for child in [&retry, &screen] {
        set(&home, &child.id, &format!("parent_id = '{}'", sync.id));
    }
    agent(&home, &sync.id, "planned", Some("working"), None);
    agent(&home, &login.id, "planned", Some("blocked"), None);

    // Started from sync-screen's folder, that row is the current thread.
    let shown = home.kk_on_screen(&screen.workspace, "size 100 24\nsnap\nkey q\n");
    shown.run.expect_ok();
    let text = shown.last();
    println!("{text}");
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines[0].starts_with(" kestrel   4 threads   2 of 5 agents live"));
    assert!(lines[0].ends_with("watcher not running"));
    assert!(lines[1].starts_with("─ threads ─"));
    assert!(lines[2].starts_with("    trunk  "));
    // Children sit under their parent, in the order they were made, and
    // the current thread starts selected.
    assert!(lines[3].starts_with("    ├─ offline-sync"), "{}", lines[3]);
    assert!(lines[4].starts_with("    │  ├─ sync-retry"), "{}", lines[4]);
    assert!(
        lines[5].starts_with(" >▸ │  └─ sync-screen"),
        "{}",
        lines[5]
    );
    assert!(lines[6].starts_with("    └─ fix-login"), "{}", lines[6]);
    assert!(lines[3].contains("── ●  working") && lines[3].ends_with("claude-code"));
    assert!(lines[6].contains("── ◐  blocked"));
    // The attention list names the blocked agent. Its run says nothing of
    // an error, so it waits on a permission prompt.
    assert!(lines[7].starts_with("─ needs you (1) ─"));
    assert!(
        lines[8].contains("◐  fix-login") && lines[8].contains("waiting on a permission prompt"),
        "{}",
        lines[8]
    );
    // The details are the selected thread's.
    assert!(lines[9].starts_with("─ sync-screen ─"));
    assert!(lines[10].contains("base offline-sync ("));
    assert!(lines[11].contains("autonomous, reviewed   claude-code   ~/kestrel-kiki-sync-screen"));
    assert!(lines[12].contains("active, agent stopped"));
    assert!(
        lines[14].starts_with(" enter show  n new  N child  p prompt  x close  a approve"),
        "{}",
        lines[14]
    );
    assert!(lines[14].contains("? help  q quit"));

    // Moving the selection changes the details. A working agent shows the
    // time since its last hook, the clue to a hung agent.
    let moved = home.kk_on_screen(
        &repo,
        "size 100 24\nkey j\nkey down\nkey up\nkey k\nkey k\nsnap\nkey q\n",
    );
    let text = moved.last();
    assert!(line_of(text, "offline-sync").starts_with(" >"), "{text}");
    assert!(text.contains("─ offline-sync ─"));
    assert!(
        text.contains("agent working   last hook 2 min ago"),
        "{text}"
    );
}

#[test]
fn every_state_is_readable_from_glyphs_and_words_at_40_and_200_columns_with_or_without_color() {
    let (home, repo, repo_id) = setup();
    let states = every_state(&home, &repo, &repo_id);
    let script = "size 200 40\nsnap\ncolors\nsize 40 40\nsnap\ncolors\nkey q\n";

    let colored = home.kk_on_screen(&repo, script);
    colored.run.expect_ok();
    let plain = home.kk_on_screen_env(&repo, script, &[("NO_COLOR", "1")]);
    plain.run.expect_ok();

    // Color adds nothing that the text does not say.
    assert_eq!(colored.screens, plain.screens);
    assert!(colored.colors.iter().all(|colors| !colors.is_empty()));
    assert!(plain.colors.iter().all(Vec::is_empty), "{:?}", plain.colors);

    let wide = &plain.screens[0];
    let narrow = &plain.screens[1];
    println!("{wide}\n{narrow}");
    for state in &states {
        let glyphs = format!("{:<2} {}", state.base, state.agent);
        let row = line_of(wide, state.name);
        assert!(
            row.contains(&format!("{glyphs}  {}", state.words)),
            "{}: {row}",
            state.name
        );
        // At 40 columns the glyphs stay, and only problems keep words.
        let row = line_of(narrow, state.name);
        assert!(row.contains(&glyphs), "{}: {row}", state.name);
        let word = state.words.split(':').next().unwrap();
        assert_eq!(row.contains(word), state.problem, "{}: {row}", state.name);
    }
    // Each glyph is its own state; no two states differ by color alone.
    assert!(!wide.contains("old-closed"));
}

#[test]
fn the_theme_changes_colors_and_nothing_else() {
    let (home, repo, repo_id) = setup();
    let busy = home.add_thread_row(&repo_id, "busy", "active");
    agent(&home, &busy, "planned", Some("working"), None);
    let tangled = home.add_thread_row(&repo_id, "tangled", "active");
    set(&home, &tangled, "conflicted = 1");
    home.add_thread_row(&repo_id, "pitched", "proposed");
    let script = "size 120 30\nsnap\ncolors\nkey q\n";
    let mut seen = Vec::new();
    for theme in ["soft-dark", "soft-light", "high-contrast"] {
        home.write_config(&format!("[ui]\ntheme = \"{theme}\"\n"));
        let shown = home.kk_on_screen(&repo, script);
        shown.run.expect_ok();
        seen.push((shown.screens, shown.colors));
    }
    assert_eq!(seen[0].0, seen[1].0);
    assert_eq!(seen[1].0, seen[2].0);
    assert_ne!(seen[0].1, seen[1].1);
    assert_ne!(seen[1].1, seen[2].1);
    assert_ne!(seen[0].1, seen[2].1);
}

#[test]
fn z_shows_closed_threads_as_kk_ls_all_does() {
    let (home, repo, repo_id) = setup();
    home.add_thread(&repo, &repo_id, "kept");
    let gone = home.add_thread(&repo, &repo_id, "gone");
    set(&home, &gone.id, "lifecycle = 'closed'");
    // A closed thread's folder is in the trash, not in its old place.
    std::fs::remove_dir_all(&gone.workspace).unwrap();

    let shown = home.kk_on_screen(&repo, "size 90 20\nsnap\nkey z\nsnap\nkey z\nsnap\nkey q\n");
    shown.run.expect_ok();
    assert!(!shown.screens[0].contains("gone"));
    assert!(line_of(&shown.screens[1], "gone").contains("── □  closed"));
    assert!(shown.screens[1].contains("2 threads"));
    assert!(!shown.screens[2].contains("gone"));
    assert!(home.kk_in(&repo, &["ls", "--all"]).stdout.contains("gone"));
    assert!(!home.kk_in(&repo, &["ls"]).stdout.contains("gone"));
}

#[test]
fn narrow_and_short_screens_drop_parts_cut_names_and_scroll() {
    let (home, repo, repo_id) = setup();
    for name in [
        "sync-retry-network",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
    ] {
        home.add_thread_row(&repo_id, name, "active");
    }
    let blocked = home.add_thread_row(&repo_id, "eight", "active");
    agent(&home, &blocked, "planned", Some("blocked"), None);

    let shown = home.kk_on_screen(
        &repo,
        "size 70 30\nsnap\nsize 50 30\nsnap\nsize 30 30\nsnap\n\
         size 50 10\nsnap\nkey down\nkey down\nkey down\nkey down\nkey down\nkey down\nkey down\nsnap\nkey q\n",
    );
    shown.run.expect_ok();
    let [medium, small, tiny, short, scrolled] = shown.screens.as_slice() else {
        panic!("five screens: {:?}", shown.screens);
    };
    // 60 to 79: no harness and no details.
    assert!(!medium.contains("claude-code"), "{medium}");
    assert!(!medium.contains("─ sync-retry-network ─"));
    assert!(line_of(medium, "two").contains("stopped"));
    // 40 to 59: a short header, names cut in the middle, words only for a
    // problem.
    assert!(small.starts_with(" kestrel  1/5 live\n"), "{small}");
    assert!(small.contains("sync-…network"), "{small}");
    assert!(!small.contains("stopped"));
    assert!(line_of(small, "eight").contains("◐  blocked"));
    assert!(small.contains(" ? keys   q quit"));
    // Under 40: only the attention list.
    assert!(tiny.starts_with("─ needs you (1) ─"), "{tiny}");
    assert!(tiny.contains("◐ eight   prompt"), "{tiny}");
    assert!(!tiny.contains("two"));
    // On a short screen the attention list keeps its line and the tree
    // scrolls to keep the selected row in sight.
    assert!(short.contains("◐ eight   prompt"), "{short}");
    assert!(short.contains(" >  ├─ sync-…network"), "{short}");
    assert!(!short.contains("└─ eight"), "{short}");
    assert!(scrolled.contains(" >  └─ eight"), "{scrolled}");
    assert!(!scrolled.contains("sync-…network"), "{scrolled}");
    assert!(scrolled.contains("◐ eight   prompt"));
}

#[test]
fn help_lists_every_key_with_its_command() {
    let (home, repo, repo_id) = setup();
    home.add_thread(&repo, &repo_id, "one");
    let shown = home.kk_on_screen(&repo, "size 100 30\nkey ?\nsnap\nkey esc\nsnap\nkey q\n");
    shown.run.expect_ok();
    let help = &shown.screens[0];
    for (key, command) in [
        ("enter", "kk switch"),
        ("n ", "kk new --base trunk"),
        ("N ", "kk new --base <thread>"),
        ("p ", "kk prompt"),
        ("a ", "kk approve"),
        ("x ", "kk close"),
        ("o ", "kk resume"),
        ("s ", "kk resume"),
        ("f ", "kk inbox"),
        ("e ", "kk events --thread"),
        ("z ", "kk ls --all"),
    ] {
        assert!(
            help.lines()
                .any(|line| line.contains(&format!("│ {key}")) && line.contains(command)),
            "{key} {command}:\n{help}"
        );
    }
    assert!(!shown.screens[1].contains("╭ keys"));
}

#[test]
fn n_makes_a_thread_on_trunk_as_kk_new_does_and_a_refusal_keeps_the_form() {
    let (home, repo, _) = setup();
    home.kk_in(&repo, &["new", "first", "--json"]).expect_ok();

    let shown = home.kk_on_screen(
        &repo,
        "size 100 24\nkey n\ntype first\nkey enter\nsnap\n\
         key backspace\nkey backspace\nkey backspace\nkey backspace\nkey backspace\n\
         type second\nkey tab\ntype Fix the login page\nsnap\nkey enter\nsnap\nkey q\n",
    );
    shown.run.expect_ok();
    let [refused, filled, made] = shown.screens.as_slice() else {
        panic!("three screens: {:?}", shown.screens);
    };
    // The name is taken, so kiki refuses as `kk new first` would, and the
    // form stays open with the reason and the text.
    let direct = home.kk_in(&repo, &["new", "first"]);
    let reason = direct
        .stderr
        .lines()
        .next()
        .unwrap()
        .trim_start_matches("kk: ");
    assert!(refused.contains("╭ new thread on trunk"), "{refused}");
    assert!(refused.contains("name    first"), "{refused}");
    assert!(
        refused.contains(&reason[..30.min(reason.len())]),
        "{reason}\n{refused}"
    );
    assert!(filled.contains("> prompt  Fix the login page"), "{filled}");
    // Enter runs `kk new second -m ...`: a thread with an agent.
    assert!(!made.contains("╭ new thread"), "{made}");
    assert!(made.contains("second"), "{made}");
    let row = home
        .rows("SELECT slug, lifecycle, rex_session FROM threads WHERE slug = 'second'")
        .pop()
        .expect("the thread second");
    assert_eq!(row["lifecycle"], "active");
    assert!(row["rex_session"].is_string());
    let selected = line_of(made, "second");
    assert!(selected.starts_with(" >"), "{made}");
    assert_eq!(home.harness_starts().len(), 2);
    assert!(
        home.harness_log()
            .iter()
            .any(|entry| entry.to_string().contains("Fix the login page")),
        "{:?}",
        home.harness_log()
    );
}

#[test]
fn x_shows_the_plan_on_a_card_esc_changes_nothing_and_y_closes() {
    let (home, repo, _) = setup();
    home.kk_in(&repo, &["new", "with-work"]).expect_ok();
    let folder = std::fs::canonicalize(home.path())
        .unwrap()
        .join("kestrel-kiki-with-work");
    std::fs::write(folder.join("feature.txt"), "done\n").unwrap();
    home.jj(&folder, &["commit", "-m", "Add the feature"]);

    // The plan on the card is the one `kk close` prints before it asks.
    let shown = home.kk_on_screen(&repo, "size 100 30\nkey x\nsnap\nkey esc\nsnap\nkey q\n");
    shown.run.expect_ok();
    let card = &shown.screens[0];
    assert!(card.contains("╭ close with-work"), "{card}");
    assert!(
        card.contains("1 finished revision(s) that are not on trunk"),
        "{card}"
    );
    assert!(card.contains("y close it      esc keep working"), "{card}");
    assert!(!shown.screens[1].contains("╭ close"));
    assert_eq!(lifecycle(&home, "with-work"), "active");

    // `y` closes it, like answering yes to `kk close`.
    let shown = home.kk_on_screen(&repo, "size 100 30\nkey x\nkey y\nsnap\nkey q\n");
    shown.run.expect_ok();
    assert_eq!(lifecycle(&home, "with-work"), "closed");
    assert!(
        shown.last().contains("kept      1 finished revision(s)"),
        "{}",
        shown.last()
    );
}

#[test]
fn x_closes_a_thread_with_no_work_at_once_and_o_reopens_it() {
    let (home, repo, _) = setup();
    home.kk_in(&repo, &["new", "empty"]).expect_ok();

    // A thread with no work closes at once, with no card.
    let shown = home.kk_on_screen(&repo, "size 100 30\nkey x\nsnap\nkey q\n");
    shown.run.expect_ok();
    assert_eq!(lifecycle(&home, "empty"), "closed");
    assert!(
        shown.last().contains("closed    it had no changes"),
        "{}",
        shown.last()
    );
    assert!(!shown.last().contains("empty  "), "{}", shown.last());

    // `o` on the closed thread, shown with `z`, reopens it as `kk resume` does.
    let shown = home.kk_on_screen(&repo, "size 100 30\nkey z\nkey o\nsnap\nkey q\n");
    shown.run.expect_ok();
    assert!(shown.last().contains("reopened  empty"), "{}", shown.last());
    assert_eq!(lifecycle(&home, "empty"), "active");
}

fn lifecycle(home: &Home, slug: &str) -> String {
    home.db()
        .query_row(
            "SELECT lifecycle FROM threads WHERE slug = ?1",
            [slug],
            |row| row.get(0),
        )
        .unwrap()
}

#[test]
fn enter_e_and_f_run_kk_switch_kk_events_and_kk_inbox() {
    let (home, repo, _) = setup();
    home.kk_in(&repo, &["new", "login", "--json"]).expect_ok();
    std::fs::write(
        home.layout().rex().join("viewers.json"),
        json!([{ "client_id": "client:1", "kind": "app", "name": "Rex" }]).to_string(),
    )
    .unwrap();

    let shown = home.kk_on_screen(
        &repo,
        "size 100 30\nkey enter\nsnap\nkey e\nsnap\nkey esc\nkey f\nsnap\nkey q\n",
    );
    shown.run.expect_ok();
    let [switched, events, repair] = shown.screens.as_slice() else {
        panic!("three screens: {:?}", shown.screens);
    };
    // Enter asked the one viewer to show the thread, as `kk switch` does.
    let performs: Vec<_> = home
        .rex_requests()
        .into_iter()
        .filter(|request| request["method"] == "client.perform")
        .collect();
    assert_eq!(performs.len(), 1);
    assert_eq!(performs[0]["payload"]["action"], "select_session");
    assert!(
        switched.contains("kestrel/login") || switched.contains("login"),
        "{switched}"
    );
    // `e` shows the same lines as `kk events --thread login`.
    let printed = home.kk_in(&repo, &["events", "--thread", "login"]);
    let first = printed.stdout.lines().next().unwrap();
    assert!(events.contains("╭ events of login"), "{events}");
    assert!(events.contains(&first[..60]), "{first}\n{events}");
    // `f` with nothing to repair says what `kk inbox login` says.
    assert!(repair.contains("nothing waits for you"), "{repair}");
    let direct = home.kk_in(&repo, &["inbox", "login"]);
    assert!(direct.stdout.contains("nothing waits for you"));
}

#[test]
fn enter_on_a_closed_thread_names_kk_reopen() {
    let (home, repo, repo_id) = setup();
    let gone = home.add_thread(&repo, &repo_id, "gone");
    set(&home, &gone.id, "lifecycle = 'closed'");
    // A closed thread's folder is in the trash, not in its old place.
    std::fs::remove_dir_all(&gone.workspace).unwrap();
    let shown = home.kk_on_screen(&repo, "size 100 24\nkey z\nkey enter\nsnap\nkey q\n");
    shown.run.expect_ok();
    assert!(
        shown
            .last()
            .contains("gone is closed, so it has no terminals"),
        "{}",
        shown.last()
    );
    assert!(shown.last().contains("try: kk resume gone"));
    let direct = home.kk_in(&repo, &["switch", "gone"]);
    direct.expect_code(4);
    assert!(direct.stderr.contains("kk resume gone"));
}

#[test]
fn the_shipped_kk_opens_the_tui_on_a_real_terminal_and_q_quits() {
    let (home, repo, repo_id) = setup();
    home.add_thread(&repo, &repo_id, "offline-sync");
    // The shipped kk would start a real watcher; holding its lock stops that.
    let _watching = home.try_lock("watch.lock");
    let mut command = home.command(support::KK);
    command.current_dir(&repo);
    let mut terminal = support::Terminal::whole(command, 100, 24);
    terminal.wait_for("offline-sync");
    terminal.type_keys("q");
    let run = terminal.finish();
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(run.stderr.contains("watcher running"), "{}", run.stderr);
}

#[test]
fn s_n_and_tab_act_like_kk_resume_kk_new_base_and_the_attention_list() {
    let (home, repo, repo_id) = setup();
    home.kk_in(&repo, &["new", "login"]).expect_ok();
    home.add_thread_row(&repo_id, "stuck", "failed");
    // A failed create whose folder went to the trash.
    std::fs::remove_dir(home.path().join("stuck-folder")).unwrap();
    let starts = home.harness_starts().len();

    let shown = home.kk_on_screen(
        &repo,
        "size 100 30\nkey s\nsnap\nkey N\ntype kid\nkey enter\nsnap\nkey esc\n\
         key tab\nsnap\nkey f\nsnap\nkey tab\nsnap\nkey q\n",
    );
    shown.run.expect_ok();
    let [restarted, child, focused, repaired, back] = shown.screens.as_slice() else {
        panic!("five screens: {:?}", shown.screens);
    };
    // `s` restarts the agent, as `kk resume login` does.
    assert!(
        restarted.contains(" restarted login under account default"),
        "{restarted}"
    );
    // ...and `N` below starts one more, for the new child.
    assert_eq!(home.harness_starts().len(), starts + 2);
    let direct = home.kk_in(&repo, &["resume", "login"]);
    assert_eq!(
        direct.stdout.trim(),
        "restarted login under account default"
    );

    // `N` runs `kk new kid --base login`: a child of login, drawn under it.
    let kid = home.rows("SELECT parent_id FROM threads WHERE slug = 'kid'");
    let login = home.rows("SELECT thread_id FROM threads WHERE slug = 'login'");
    assert_eq!(kid[0]["parent_id"], login[0]["thread_id"]);
    assert!(line_of(child, "kid").contains("└─ kid"), "{child}");

    // Tab moves the keys to the attention list; the details follow, and
    // `f` repairs that line's thread, as `kk inbox stuck` does.
    assert!(
        focused.contains(" > !  stuck          creating it failed                 0s   f: repair"),
        "{focused}"
    );
    assert!(focused.contains("─ stuck ─"), "{focused}");
    assert!(!line_of(focused, "login").starts_with(" >"), "{focused}");
    let direct = home.kk_in(&repo, &["inbox", "stuck"]);
    let first = direct.stdout.lines().next().unwrap();
    assert_eq!(first, "stuck: creating it failed");
    assert!(repaired.contains(&format!(" {first}")), "{repaired}");
    // The new child stayed selected in the tree.
    assert!(line_of(back, "kid").starts_with(" >"), "{back}");
}

#[test]
fn f_shows_the_repair_choices_on_a_card_and_a_number_takes_one() {
    let (home, repo, repo_id) = setup();
    // A thread whose folder is gone: `kk inbox` offers to make it again
    // or to close it.
    home.add_thread_row(&repo_id, "lost", "active");
    std::fs::remove_dir(home.path().join("lost-folder")).unwrap();
    let listed = home.kk_in(&repo, &["inbox"]);
    listed.expect_ok();

    let shown = home.kk_on_screen(
        &repo,
        "size 100 30\nkey f\nsnap\nkey esc\nsnap\nkey f\nkey 2\nsnap\nkey q\n",
    );
    shown.run.expect_ok();
    let [card, left, taken] = shown.screens.as_slice() else {
        panic!("three screens: {:?}", shown.screens);
    };
    assert!(card.contains("╭ repair lost"), "{card}");
    assert!(
        card.contains("1 recreate") && card.contains("2 close"),
        "{card}"
    );
    assert!(card.contains("its folder"), "{card}");
    // The card holds what `kk inbox` lists, apart from the long path.
    for line in listed.stdout.lines().skip(1) {
        assert!(card.contains(&line.trim()[..40]), "{line}\n{card}");
    }
    // Esc leaves it as it was.
    assert!(!left.contains("╭ repair"), "{left}");
    assert!(left.contains("lost"));
    // `2` runs `kk inbox lost --choose close`.
    assert!(taken.contains(" close: "), "{taken}");
    assert_eq!(lifecycle(&home, "lost"), "closed");
}

#[test]
fn when_the_plan_changes_after_y_nothing_is_done_and_the_new_plan_is_shown() {
    let (home, repo, _) = setup();
    home.kk_in(&repo, &["new", "with-work"]).expect_ok();
    let folder = std::fs::canonicalize(home.path())
        .unwrap()
        .join("kestrel-kiki-with-work");
    std::fs::write(folder.join("feature.txt"), "done\n").unwrap();
    home.jj(&folder, &["commit", "-m", "Add the feature"]);

    // The plan names the day the trash is emptied, so two days passing
    // while the card is open changes it.
    let later = home.now_ms() + 2 * 86_400_000;
    let shown = home.kk_on_screen(
        &repo,
        &format!("size 100 30\nkey x\nsnap\nclock {later}\nkey y\nsnap\nkey y\nsnap\nkey q\n"),
    );
    shown.run.expect_ok();
    let [first, changed, closed] = shown.screens.as_slice() else {
        panic!("three screens: {:?}", shown.screens);
    };
    assert!(first.contains("(until 2026-12-08)"), "{first}");
    assert!(
        changed.contains("The plan changed while you read it"),
        "{changed}"
    );
    assert!(changed.contains("(until 2026-12-10)"), "{changed}");
    assert!(!closed.contains("╭ close"), "{closed}");
    assert!(
        closed.contains("kept      1 finished revision(s)"),
        "{closed}"
    );
    assert_eq!(lifecycle(&home, "with-work"), "closed");
}

#[test]
fn outside_any_repo_it_shows_every_registered_repo_under_its_own_heading() {
    let (home, _, kestrel) = setup();
    let heron = home.repo("heron");
    let heron_id = home.register(&heron);
    home.add_thread_row(&kestrel, "nest", "active");
    home.add_thread_row(&heron_id, "wings", "active");

    let shown = home.kk_on_screen(home.path(), "size 100 24\nsnap\nkey q\n");
    shown.run.expect_ok();
    let text = shown.last();
    assert!(text.starts_with(" 2 repos   2 threads"), "{text}");
    let kestrel_at = text.find(" kestrel   0 of 5 agents live").expect(text);
    let heron_at = text.find(" heron   0 of 5 agents live").expect(text);
    let nest_at = text.find("nest").unwrap();
    let wings_at = text.find("wings").unwrap();
    assert!(
        kestrel_at < nest_at && nest_at < heron_at && heron_at < wings_at,
        "{text}"
    );
}

/// Records an attention event `ago_ms` before now, as kiki would have
/// raised it. `thread` is `None` for one that belongs to no thread.
fn event(home: &Home, thread: Option<&str>, kind: &str, ago_ms: i64, detail: serde_json::Value) {
    let at = home.now_ms() - ago_ms;
    home.write_db(|tx| {
        tx.execute(
            "INSERT INTO events (at, repo_id, thread_id, actor, kind, level, detail)
             VALUES (?1, (SELECT repo_id FROM threads WHERE thread_id = ?2), ?2, 'kiki', ?3,
               'loud', ?4)",
            rusqlite::params![at, thread, kind, detail.to_string()],
        )
        .unwrap();
    });
}

/// Gives a thread an open arrival in `state`, without jj, for the list.
/// Catch-up leaves a `wanted` arrival alone once its checks have failed
/// `tries` times, so only that one is safe without a real tip.
fn arrival(home: &Home, thread: &str, id: &str, state: &str, tries: i64) {
    let now = home.now_ms();
    home.write_db(|tx| {
        tx.execute(
            "INSERT INTO arrivals (arrival_id, thread_id, tip, base, state, approval,
               check_tries, created_at)
             VALUES (?1, ?2, 'c1', 'c0', ?3, 'human', ?4, ?5)",
            rusqlite::params![id, thread, state, tries, now],
        )
        .unwrap();
    });
}

/// The attention list's lines: everything under its rule, up to the
/// details or the keys.
fn attention_of(screen: &str) -> Vec<&str> {
    screen
        .lines()
        .skip_while(|line| !line.starts_with("─ needs you"))
        .skip(1)
        .take_while(|line| !line.starts_with('─') && !line.starts_with(" enter show"))
        .collect()
}

const MINUTE: i64 = 60_000;

#[test]
fn the_attention_list_names_each_cause_newest_first_with_its_age_and_key() {
    let (home, repo, repo_id) = setup();
    let row = |name: &str| home.add_thread_row(&repo_id, name, "active");

    let crashed = row("crashed");
    agent(&home, &crashed, "ended", None, Some("crashed"));
    event(&home, Some(&crashed), "agent_crashed", MINUTE, json!({}));

    let asking = row("asking");
    agent(&home, &asking, "planned", Some("blocked"), None);
    event(&home, Some(&asking), "agent_blocked", 2 * MINUTE, json!({}));

    // A turn that ended with an error gave up.
    let gave_up = row("gave-up");
    agent(&home, &gave_up, "planned", Some("blocked"), None);
    home.write_db(|tx| {
        tx.execute(
            "UPDATE sessions SET stop_error = 'server_error' WHERE thread_id = ?1",
            [&gave_up],
        )
        .unwrap();
    });
    event(
        &home,
        Some(&gave_up),
        "agent_blocked",
        3 * MINUTE,
        json!({}),
    );

    let tangled = row("tangled");
    set(&home, &tangled, "conflicted = 1");
    let conflicts = json!({"conflicts": ["src/queue.ts"]});
    event(&home, Some(&tangled), "conflicted", 6 * MINUTE, conflicts);

    let split = row("split");
    set(&home, &split, "diverged = 'two heads'");
    event(&home, Some(&split), "diverged", 10 * MINUTE, json!({}));

    // Kiki stopped proposing it after its last failed check.
    let failing = row("failing");
    arrival(&home, &failing, "a-2", "wanted", 2);
    let failed = json!({"arrival_id": "a-2", "attempts": 2, "command": "bun test"});
    event(&home, Some(&failing), "gate_failed", 120 * MINUTE, failed);

    // Every try to wake it was used, and no one tried again since.
    let unwoken = row("unwoken");
    agent(&home, &unwoken, "planned", Some("finished"), None);
    home.write_db(|tx| {
        tx.execute(
            "UPDATE sessions SET created_at = created_at - 86400000 WHERE thread_id = ?1",
            [&unwoken],
        )
        .unwrap();
    });
    event(
        &home,
        Some(&unwoken),
        "delivery_failed",
        180 * MINUTE,
        json!({}),
    );

    // The Rex server restarted: one agent ended with it.
    let restarted = row("restarted");
    agent(&home, &restarted, "ended", None, Some("server_restart"));
    event(&home, None, "rex_restarted", 300 * MINUTE, json!({}));

    // The trash's disk has been low for a day, so catch-up says nothing new.
    let (free, total) = (14_000_000_000_u64, 500_000_000_000_u64);
    std::fs::write(
        home.layout().processes(),
        json!({ "disk": { "free": free, "total": total } }).to_string(),
    )
    .unwrap();
    let low = json!({"free": free, "total": total, "text": "nearly full"});
    event(&home, None, "trash_disk_low", 1440 * MINUTE, low);

    // A cause that is gone leaves no line: this agent works again.
    let fine = row("fine");
    agent(&home, &fine, "planned", Some("working"), None);
    event(&home, Some(&fine), "agent_blocked", 4 * MINUTE, json!({}));

    let shown = home.kk_on_screen(&repo, "size 120 50\nsnap\nsize 50 50\nsnap\nkey q\n");
    shown.run.expect_ok();
    let wide = &shown.screens[0];
    println!("{wide}");
    assert!(wide.contains("─ needs you (9) ─"), "{wide}");
    let expected = [
        ("◐  crashed", "agent crashed", "1m", "s: restart"),
        (
            "◐  asking",
            "waiting on a permission prompt",
            "2m",
            "enter: show",
        ),
        ("◐  gave-up", "could not continue", "3m", "p: prompt"),
        (
            "✗  tangled",
            "conflict in src/queue.ts",
            "6m",
            "enter: show",
        ),
        ("!  split", "diverged", "10m", "f: repair"),
        ("◐  failing", "checks failed", "2h", "p: prompt"),
        ("◐  unwoken", "could not continue", "3h", "p: prompt"),
        (
            "·  kiki",
            "Rex restarted, 1 stopped",
            "5h",
            "kk resume --all",
        ),
        (
            "!  kiki",
            "trash disk low, 14 GB free",
            "1d",
            "kk trash empty",
        ),
    ];
    let lines = attention_of(wide);
    assert_eq!(lines.len(), expected.len(), "{wide}");
    for (line, (who, words, age, key)) in lines.iter().zip(expected) {
        let parts: Vec<&str> = line.split("  ").map(str::trim).collect();
        assert!(line.contains(who), "{who}: {line}");
        assert!(parts.contains(&words), "{words}: {line}");
        assert!(parts.contains(&age), "{age}: {line}");
        assert!(line.ends_with(key), "{key}: {line}");
    }

    // A narrow screen keeps a short word for each.
    let narrow = attention_of(&shown.screens[1]);
    assert!(narrow[1].contains("◐ asking   prompt"), "{narrow:?}");
    assert!(narrow[2].contains("◐ gave-up   gave up"), "{narrow:?}");
    assert!(narrow[3].contains("✗ tangled   conflict"), "{narrow:?}");

    // `kk status` lists the same causes in the same order.
    let status = home.kk_in(&repo, &["status", "--json"]);
    status.expect_ok();
    let kinds: Vec<String> = status.json()["attention"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["kind"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        kinds,
        [
            "agent_crashed",
            "agent_blocked",
            "agent_blocked",
            "conflicted",
            "diverged",
            "gate_failed",
            "delivery_failed",
            "rex_restarted",
            "trash_disk_low"
        ]
    );
    let first = &status.json()["attention"][3];
    assert_eq!(first["about"], "src/queue.ts");
    assert!(first["since"].is_string(), "{first}");
}

#[test]
fn p_sends_a_prompt_as_kk_prompt_does_and_the_could_not_continue_line_leaves() {
    let (home, repo, repo_id) = setup();
    let login = home.add_thread_row(&repo_id, "login", "active");
    agent(&home, &login, "planned", Some("finished"), None);
    // The agent's run began 2 minutes ago, and a wake failed after that.
    event(&home, Some(&login), "delivery_failed", MINUTE, json!({}));
    home.add_thread_row(&repo_id, "asleep", "active");

    // From the attention list: tab, then `p` on its line.
    let shown = home.kk_on_screen(
        &repo,
        "size 100 30\nsnap\nkey tab\nkey p\ntype Also cover an empty cart\nsnap\nkey enter\nsnap\nkey q\n",
    );
    shown.run.expect_ok();
    let [before, form, sent] = shown.screens.as_slice() else {
        panic!("three screens: {:?}", shown.screens);
    };
    assert!(
        attention_of(before)[0].contains("could not continue"),
        "{before}"
    );
    assert!(form.contains("╭ prompt login"), "{form}");
    assert!(
        form.contains("> message  Also cover an empty cart"),
        "{form}"
    );
    // Enter ran `kk prompt login -m ...`: the message and its wake are
    // saved, and the person tried again, so the line left the list.
    assert!(!sent.contains("╭ prompt"), "{sent}");
    let notes = home.rows(&format!(
        "SELECT note_id, text FROM notes WHERE thread_id = '{login}' AND kind = 'prompt'"
    ));
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0]["text"], "Also cover an empty cart");
    let id = notes[0]["note_id"].as_str().unwrap();
    assert!(
        sent.contains(&format!(" message {id} saved for login")),
        "{sent}"
    );
    assert_eq!(home.rows("SELECT * FROM wakes").len(), 1);
    assert!(sent.contains("─ needs you (0) ─"), "{sent}");

    // A stopped agent takes no message. Kiki refuses as `kk prompt` does,
    // and the form stays open with the reason and the text.
    let shown = home.kk_on_screen(
        &repo,
        "size 100 30\nkey j\nkey p\ntype hello\nkey enter\nsnap\nkey esc\nsnap\nkey q\n",
    );
    shown.run.expect_ok();
    let [refused, left] = shown.screens.as_slice() else {
        panic!("two screens: {:?}", shown.screens);
    };
    let direct = home.kk_in(&repo, &["prompt", "asleep", "-m", "hello"]);
    direct.expect_code(4);
    assert!(refused.contains("╭ prompt asleep"), "{refused}");
    assert!(refused.contains("> message  hello"), "{refused}");
    assert!(
        refused.contains("asleep's agent is not running"),
        "{refused}"
    );
    assert!(refused.contains("try: kk resume asleep"), "{refused}");
    assert!(direct.stderr.contains("asleep's agent is not running"));
    assert!(!left.contains("╭ prompt"), "{left}");
}

/// A repo with trunk, a thread `auth`, and its helper `helper`, which
/// `auth`'s agent made and closed. The helper's one revision waits for
/// the owner's approval. `auth` has unfinished work and no agent, so a
/// fold can happen at once. Returns the home, repo, helper, trunk, and tip.
fn waiting_helper() -> (Home, PathBuf, support::Thread, String, String) {
    let (home, repo, repo_id) = setup();
    home.write_config("[update]\nquiet_period = \"0s\"\n[arrive.parent]\napproval = \"human\"\n");
    let trunk = home.commit(&repo, "main");
    let auth = home.add_thread(&repo, &repo_id, "auth");
    home.add_bookmark(&repo, &auth);
    let helper = home.add_child(&repo, &repo_id, "helper", &auth, &trunk);
    set(&home, &helper.id, &format!("created_by = '{}'", auth.id));
    home.add_bookmark(&repo, &helper);
    std::fs::write(auth.workspace.join("wip.txt"), "half done\n").unwrap();
    let tip = home.finish(&helper, "helper.txt", "Add the helper");
    home.kk_env(
        &auth.workspace,
        &["close", "helper"],
        &[("KIKI_THREAD", &auth.id)],
    )
    .expect_ok();
    (home, repo, helper, trunk, tip)
}

fn arrival_row(home: &Home, thread: &str) -> serde_json::Value {
    home.rows(&format!(
        "SELECT * FROM arrivals WHERE thread_id = '{thread}' ORDER BY created_at DESC"
    ))
    .remove(0)
}

#[test]
fn a_opens_the_approval_card_esc_leaves_it_waiting_and_a_approves_as_kk_approve_does() {
    let (home, repo, helper, trunk, tip) = waiting_helper();
    assert_eq!(arrival_row(&home, &helper.id)["state"], "waiting_approval");

    let shown = home.kk_on_screen(
        &repo,
        "size 100 30\nsnap\nkey tab\nkey a\nsnap\nkey esc\nsnap\nkey a\nkey a\nsnap\nkey q\n",
    );
    shown.run.expect_ok();
    let [listed, card, left, approved] = shown.screens.as_slice() else {
        panic!("four screens: {:?}", shown.screens);
    };
    let line = attention_of(listed)[0];
    assert!(line.contains("⇡  helper"), "{line}");
    assert!(line.contains("approval wanted"), "{line}");
    assert!(line.ends_with("a: approve"), "{line}");

    // The card shows the exact tip and how to see the change.
    println!("{card}");
    assert!(card.contains("╭ approve helper"), "{card}");
    assert!(card.contains("into       auth"), "{card}");
    assert!(
        card.contains(&format!("tip        {} (recorded)", &tip[..8])),
        "{card}"
    );
    assert!(card.contains("revisions  1   Add the helper"), "{card}");
    assert!(card.contains("changes    1 file  +1 -0"), "{card}");
    assert!(card.contains("checks     none"), "{card}");
    assert!(
        card.contains(&format!(
            "see it:  jj diff --from {} --to {}",
            &trunk[..8],
            &tip[..8]
        )),
        "{card}"
    );
    assert!(
        card.contains("a approve      r reject with a reason      esc leave it waiting"),
        "{card}"
    );

    // Esc leaves it waiting.
    assert!(!left.contains("╭ approve"), "{left}");
    assert!(attention_of(left)[0].contains("approval wanted"), "{left}");

    // `a` on the card approves that tip: the helper folds into auth, and
    // the line leaves the list.
    assert!(approved.contains("approved; folded"), "{approved}");
    assert!(approved.contains("─ needs you (0) ─"), "{approved}");
    let arrival = arrival_row(&home, &helper.id);
    assert_eq!(arrival["approved_tip"], json!(tip));
    assert_eq!(arrival["state"], "arrived");
    assert_eq!(lifecycle(&home, "helper"), "closed");

    // `a` on a thread that waits for nothing says why, as `kk approve` does.
    let shown = home.kk_on_screen(&repo, "size 100 30\nkey a\nsnap\nkey q\n");
    shown.run.expect_ok();
    let direct = home.kk_in(&repo, &["approve", "auth"]);
    direct.expect_code(4);
    assert!(
        shown
            .last()
            .contains("auth is not waiting for your approval"),
        "{}",
        shown.last()
    );
    assert!(!shown.last().contains("╭ approve"));
}

#[test]
fn r_rejects_with_a_reason_as_kk_approve_reject_does() {
    let (home, repo, helper, _, _) = waiting_helper();
    let shown = home.kk_on_screen(
        &repo,
        "size 100 30\nkey tab\nkey a\nkey r\nkey enter\nsnap\ntype no tests\nsnap\nkey enter\nsnap\nkey q\n",
    );
    shown.run.expect_ok();
    let [empty, typed, rejected] = shown.screens.as_slice() else {
        panic!("three screens: {:?}", shown.screens);
    };
    // A rejection needs a reason, as `--reject` needs `-m`.
    assert!(empty.contains("type a reason first"), "{empty}");
    assert!(typed.contains("> reason  no tests"), "{typed}");
    assert!(typed.contains("enter reject      esc back"), "{typed}");
    assert!(!rejected.contains("╭ approve"), "{rejected}");
    assert!(
        rejected.contains("rejected; helper is active again"),
        "{rejected}"
    );
    assert_eq!(lifecycle(&home, "helper"), "active");
    assert_eq!(arrival_row(&home, &helper.id)["state"], "returned");
    let notes = home.rows(&format!(
        "SELECT text FROM notes WHERE thread_id = '{}' AND kind = 'returned'",
        helper.id
    ));
    assert!(
        notes[0]["text"].as_str().unwrap().contains("no tests"),
        "{notes:?}"
    );
}

#[test]
fn when_the_tip_changes_while_the_card_is_open_nothing_is_approved_and_a_new_card_is_drawn() {
    let (home, repo, helper, _, tip) = waiting_helper();
    // While the person reads the card, the helper finishes more work.
    let jj = home.layout().program("jj");
    let more = format!(
        "run cd {} && echo more > more.txt && {} commit -m 'More work'",
        helper.workspace.display(),
        jj.display()
    );
    let shown = home.kk_on_screen(
        &repo,
        &format!("size 100 30\nkey tab\nkey a\nsnap\n{more}\nkey a\nsnap\nkey a\nsnap\nkey q\n"),
    );
    shown.run.expect_ok();
    let [first, redrawn, approved] = shown.screens.as_slice() else {
        panic!("three screens: {:?}", shown.screens);
    };
    let newer = home.rows(&format!(
        "SELECT tip FROM arrivals WHERE thread_id = '{}'",
        helper.id
    ))[0]["tip"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(newer, tip);
    assert!(
        first.contains(&format!("tip        {}", &tip[..8])),
        "{first}"
    );
    // Kiki refused and changed nothing, then drew the new card.
    println!("{redrawn}");
    assert!(
        redrawn.contains(&format!(
            "the tip of helper changed from {} to {}",
            &tip[..8],
            &newer[..8]
        )),
        "{redrawn}"
    );
    assert!(
        redrawn.contains(&format!("tip        {} (recorded)", &newer[..8])),
        "{redrawn}"
    );
    assert!(
        redrawn.contains("revisions  2   Add the helper"),
        "{redrawn}"
    );
    assert!(redrawn.contains("More work"), "{redrawn}");
    // The second `a` approves the tip the new card shows.
    assert!(approved.contains("approved; folded"), "{approved}");
    assert_eq!(arrival_row(&home, &helper.id)["approved_tip"], json!(newer));
}

#[test]
fn with_the_pr_setting_the_card_shows_the_pull_request_and_has_no_a_key() {
    let (home, repo, helper, _, _) = waiting_helper();
    home.write_db(|tx| {
        tx.execute(
            "UPDATE arrivals SET approval = 'pr', pr_url = 'https://github.com/o/r/pull/7'
             WHERE thread_id = ?1",
            [&helper.id],
        )
        .unwrap();
    });
    let shown = home.kk_on_screen(
        &repo,
        "size 100 30\nkey j\nkey j\nkey a\nsnap\nkey a\nsnap\nkey q\n",
    );
    shown.run.expect_ok();
    let [card, still] = shown.screens.as_slice() else {
        panic!("two screens: {:?}", shown.screens);
    };
    assert!(card.contains("╭ approve helper"), "{card}");
    assert!(
        card.contains("decide on GitHub:  https://github.com/o/r/pull/7"),
        "{card}"
    );
    assert!(!card.contains("a approve"), "{card}");
    // `a` does nothing here: the decision is made on GitHub.
    assert!(still.contains("╭ approve helper"), "{still}");
    assert_eq!(arrival_row(&home, &helper.id)["approved_tip"], json!(null));
}

#[test]
fn x_on_the_owners_own_child_offers_fold_and_keep() {
    let (home, repo, _) = setup();
    home.kk_in(&repo, &["new", "auth"]).expect_ok();
    let base = std::fs::canonicalize(home.path()).unwrap();
    let commit = |slug: &str, file: &str| {
        let folder = base.join(format!("kestrel-kiki-{slug}"));
        std::fs::write(folder.join(file), "done\n").unwrap();
        home.jj(&folder, &["commit", "-m", &format!("Add {file}")]);
    };
    commit("auth", "auth.txt");
    home.kk_in(&repo, &["new", "docs", "--base", "auth"])
        .expect_ok();
    commit("docs", "docs.txt");

    // The card shows both plans, with `f` and `k` in place of `y`.
    let shown = home.kk_on_screen(
        &repo,
        "size 100 30\nkey j\nkey x\nsnap\nkey y\nsnap\nkey k\nsnap\nkey q\n",
    );
    shown.run.expect_ok();
    let card = &shown.screens[0];
    assert!(card.contains("╭ close docs"), "{card}");
    assert!(card.contains("If you keep it instead:"), "{card}");
    assert!(
        card.contains("f fold it      k keep it      esc keep working"),
        "{card}"
    );
    // `y` means nothing on this card.
    assert!(
        shown.screens[1].contains("╭ close docs"),
        "{}",
        shown.screens[1]
    );
    assert_eq!(lifecycle(&home, "docs"), "closed");
    assert!(home.rows("SELECT * FROM arrivals").is_empty());

    // `f` folds a second child, like `kk close --fold`.
    home.kk_in(&repo, &["new", "tests", "--base", "auth"])
        .expect_ok();
    commit("tests", "tests.txt");
    let shown = home.kk_on_screen(&repo, "size 100 30\nkey j\nkey x\nkey f\nsnap\nkey q\n");
    shown.run.expect_ok();
    assert_ne!(lifecycle(&home, "tests"), "active", "{}", shown.last());
    assert_eq!(home.rows("SELECT * FROM arrivals").len(), 1);
}
