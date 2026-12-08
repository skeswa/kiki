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
        expect("broken", "──", "!", "failed: kk repair", true),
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
    // The attention list names the blocked agent.
    assert!(lines[7].starts_with("─ needs you (1) ─"));
    assert!(lines[8].contains("◐  fix-login") && lines[8].contains("agent blocked"));
    // The details are the selected thread's.
    assert!(lines[9].starts_with("─ sync-screen ─"));
    assert!(lines[10].contains("base offline-sync ("));
    assert!(lines[11].contains("autonomous, reviewed   claude-code   ~/kestrel-kiki-sync-screen"));
    assert!(lines[12].contains("active, agent stopped"));
    assert!(lines[14].starts_with(" enter show  n new  N child  x close"));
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
    assert!(tiny.contains("◐ eight   agent blocked"), "{tiny}");
    assert!(!tiny.contains("two"));
    // On a short screen the attention list keeps its line and the tree
    // scrolls to keep the selected row in sight.
    assert!(short.contains("◐ eight   agent blocked"), "{short}");
    assert!(short.contains(" >  ├─ sync-…network"), "{short}");
    assert!(!short.contains("└─ eight"), "{short}");
    assert!(scrolled.contains(" >  └─ eight"), "{scrolled}");
    assert!(!scrolled.contains("sync-…network"), "{scrolled}");
    assert!(scrolled.contains("◐ eight   agent blocked"));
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
        ("x ", "kk close"),
        ("o ", "kk reopen"),
        ("s ", "kk restart"),
        ("f ", "kk repair"),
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

    // `o` on the closed thread, shown with `z`, reopens it as `kk reopen` does.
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
fn enter_e_and_f_run_kk_switch_kk_events_and_kk_repair() {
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
    // `f` with nothing to repair says what `kk repair login` says.
    assert!(repair.contains("no problems found"), "{repair}");
    let direct = home.kk_in(&repo, &["repair", "login"]);
    assert!(direct.stdout.contains("no problems found"));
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
    assert!(shown.last().contains("try: kk reopen gone"));
    let direct = home.kk_in(&repo, &["switch", "gone"]);
    direct.expect_code(4);
    assert!(direct.stderr.contains("kk reopen gone"));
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
fn s_n_and_tab_act_like_kk_restart_kk_new_base_and_the_attention_list() {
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
    // `s` restarts the agent, as `kk restart login` does.
    assert!(
        restarted.contains(" restarted login under account default"),
        "{restarted}"
    );
    // ...and `N` below starts one more, for the new child.
    assert_eq!(home.harness_starts().len(), starts + 2);
    let direct = home.kk_in(&repo, &["restart", "login"]);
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
    // `f` repairs that line's thread, as `kk repair stuck` does.
    assert!(
        focused.contains(" > !  stuck          creating it failed           f: repair"),
        "{focused}"
    );
    assert!(focused.contains("─ stuck ─"), "{focused}");
    assert!(!line_of(focused, "login").starts_with(" >"), "{focused}");
    let direct = home.kk_in(&repo, &["repair", "stuck"]);
    assert!(
        repaired.contains(&format!(" {}", direct.stdout.trim())),
        "{repaired}"
    );
    // The new child stayed selected in the tree.
    assert!(line_of(back, "kid").starts_with(" >"), "{back}");
}

#[test]
fn f_shows_the_repair_choices_on_a_card_and_a_number_takes_one() {
    let (home, repo, repo_id) = setup();
    // A thread whose folder is gone: `kk repair` offers to make it again
    // or to close it.
    home.add_thread_row(&repo_id, "lost", "active");
    std::fs::remove_dir(home.path().join("lost-folder")).unwrap();
    let listed = home.kk_in(&repo, &["repair"]);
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
    // The card holds what `kk repair` lists, apart from the long path.
    for line in listed.stdout.lines().skip(1) {
        assert!(card.contains(&line.trim()[..40]), "{line}\n{card}");
    }
    // Esc leaves it as it was.
    assert!(!left.contains("╭ repair"), "{left}");
    assert!(left.contains("lost"));
    // `2` runs `kk repair lost --choose close`.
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
