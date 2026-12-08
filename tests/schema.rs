//! End-to-end tests of the state database's tables, rules, and
//! migrations, as `docs/reference/book/13-architecture/schema.md` lists
//! them.

use crate::support;

use kiki::store::SCHEMA_VERSION;
use support::Home;

/// Every table in the schema chapter.
const TABLES: &[&str] = &[
    "meta",
    "repos",
    "threads",
    "sessions",
    "base_updates",
    "notes",
    "wakes",
    "arrivals",
    "arrival_checks",
    "operations",
    "operation_steps",
    "events",
    "trash",
    "jj_seen",
    "rex_server",
    "account_limits",
    "hook_trust",
    "repair_findings",
];

/// Every named index and trigger in the schema chapter.
const RULES: &[(&str, &str)] = &[
    ("index", "one_repo_per_path"),
    ("index", "one_open_slug"),
    ("index", "one_open_path"),
    ("index", "one_open_bookmark"),
    ("index", "one_live_session"),
    ("index", "one_row_per_process"),
    ("index", "one_waiting_update"),
    ("index", "one_open_update"),
    ("index", "one_open_wake"),
    ("index", "one_open_arrival"),
    ("index", "one_running_operation"),
    ("index", "one_running_check"),
    ("index", "one_stuck_operation"),
    ("index", "one_started_step"),
    ("index", "one_rex_server"),
    ("trigger", "events_keep"),
    ("trigger", "events_fixed"),
];

/// Writes the database that kiki's first migration made, with one extra
/// row to show that the upgrade keeps what was there.
fn version_1_database(home: &Home) {
    std::fs::create_dir_all(home.state_dir()).unwrap();
    let conn = rusqlite::Connection::open(home.database()).unwrap();
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT;
         INSERT INTO meta VALUES ('schema_version', '1');
         INSERT INTO meta VALUES ('kept', 'from version 1');",
    )
    .unwrap();
}

fn names(home: &Home, kind: &str) -> Vec<String> {
    home.rows(&format!(
        "SELECT name FROM sqlite_schema WHERE type = '{kind}' AND name NOT LIKE 'sqlite_%' ORDER BY name"
    ))
    .into_iter()
    .map(|row| row["name"].as_str().unwrap().to_string())
    .collect()
}

#[test]
fn upgrading_a_version_1_database_keeps_a_copy_and_adds_every_table() {
    let home = Home::new();
    version_1_database(&home);

    home.kk(&["ls", "--json"]).expect_ok();

    assert_eq!(home.schema_version(), SCHEMA_VERSION.to_string());
    let kept = home.rows("SELECT value FROM meta WHERE key = 'kept'");
    assert_eq!(kept[0]["value"], "from version 1");

    let mut tables = names(&home, "table");
    let mut expected: Vec<String> = TABLES.iter().map(|name| name.to_string()).collect();
    tables.sort();
    expected.sort();
    assert_eq!(tables, expected);
    for (kind, name) in RULES {
        assert!(
            names(&home, kind).contains(&name.to_string()),
            "{kind} {name} is missing"
        );
    }
    // Every table is STRICT: a column accepts only its own type.
    let loose = home.rows(
        "SELECT name FROM pragma_table_list WHERE schema = 'main' AND type = 'table'
         AND name NOT LIKE 'sqlite_%' AND strict = 0",
    );
    assert!(loose.is_empty(), "tables that are not STRICT: {loose:?}");

    // The copy taken before step 2 is the version-1 database, whole.
    let copy = home.state_dir().join("state.db.before-2");
    assert_eq!(support::saved_version(&copy), "1");
    let conn = rusqlite::Connection::open(&copy).unwrap();
    let copied: i64 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_schema WHERE type = 'table'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(copied, 1, "the copy has only the meta table");

    // A new home needs no copy: there was nothing to keep.
    let fresh = Home::new();
    fresh.kk(&["ls", "--json"]).expect_ok();
    assert!(!fresh.state_dir().join("state.db.before-2").exists());
}

#[test]
fn a_crash_during_the_migration_leaves_the_old_version_whole() {
    // Killed after the steps ran but before they were saved.
    let home = Home::new();
    version_1_database(&home);
    home.stop_at("store.migrate:before");
    let killed = home.kk(&["ls", "--json"]);
    assert_eq!(killed.signal, Some(libc::SIGKILL), "{killed:?}");
    assert_eq!(home.schema_version(), "1");
    assert!(!names(&home, "table").contains(&"threads".to_string()));

    // The next command migrates, and a third finds nothing to do.
    home.kk(&["ls", "--json"]).expect_ok();
    assert_eq!(home.schema_version(), SCHEMA_VERSION.to_string());
    home.kk(&["ls", "--json"]).expect_ok();

    // Killed just after the save: the work is done and stays done.
    let home = Home::new();
    version_1_database(&home);
    home.stop_at("store.migrate:after");
    assert_eq!(home.kk(&["ls", "--json"]).signal, Some(libc::SIGKILL));
    assert_eq!(home.schema_version(), SCHEMA_VERSION.to_string());
    home.kk(&["ls", "--json"]).expect_ok();
    assert_eq!(names(&home, "table").len(), TABLES.len());
}

#[test]
fn the_database_enforces_its_own_rules() {
    let home = Home::new();
    home.kk(&["ls", "--json"]).expect_ok();
    let conn = rusqlite::Connection::open(home.database()).unwrap();
    conn.execute_batch("PRAGMA foreign_keys = ON").unwrap();
    let refused = |sql: &str| conn.execute_batch(sql).expect_err(sql).to_string();

    conn.execute_batch(
        "INSERT INTO repos VALUES ('r1', '/code/app', '/code/app/.jj/repo/op_heads/heads', NULL, 1);
         INSERT INTO threads (thread_id, repo_id, slug, lifecycle, mode, permissions, harness,
           workspace_name, workspace_path, synced_base, base_change, touched_at, created_at)
         VALUES ('t1', 'r1', 'login', 'active', 'autonomous', 'reviewed', 'claude-code',
           'login', '/code/app-kiki-login', 'c0', 'k0', 1, 1);",
    )
    .unwrap();
    let thread = |id: &str, slug: &str, lifecycle: &str, path: &str| {
        format!(
            "INSERT INTO threads (thread_id, repo_id, slug, lifecycle, mode, permissions, harness,
               workspace_name, workspace_path, synced_base, base_change, touched_at, created_at)
             VALUES ('{id}', 'r1', '{slug}', '{lifecycle}', 'autonomous', 'reviewed',
               'claude-code', '{slug}', '{path}', 'c0', 'k0', 1, 1);"
        )
    };

    // One open thread per slug and per folder; a closed one frees both.
    assert!(refused(&thread("t2", "login", "active", "/other")).contains("UNIQUE"));
    assert!(refused(&thread("t2", "other", "active", "/CODE/APP-KIKI-LOGIN")).contains("UNIQUE"));
    conn.execute_batch(&thread("t3", "login", "closed", "/code/app-kiki-login"))
        .unwrap();
    // A parent must be a thread in the same repo.
    assert!(
        refused(
            "INSERT INTO threads (thread_id, repo_id, slug, lifecycle, mode, permissions,
               harness, workspace_name, workspace_path, synced_base, base_change, touched_at,
               created_at, parent_id)
             VALUES ('t4', 'r1', 'child', 'active', 'autonomous', 'reviewed', 'claude-code',
               'child', '/child', 'c0', 'k0', 1, 1, 'nobody');"
        )
        .contains("FOREIGN KEY")
    );
    // A column takes only its own type, and a state only its listed values.
    assert!(
        refused("UPDATE threads SET touched_at = 'soon' WHERE thread_id = 't1'")
            .contains("INTEGER")
    );
    assert!(
        refused("UPDATE threads SET lifecycle = 'paused' WHERE thread_id = 't1'").contains("CHECK")
    );

    // One live harness run per thread.
    conn.execute_batch(
        "INSERT INTO sessions (session_id, thread_id, attempt, reason, state, deadline, created_at)
         VALUES ('s1', 't1', 1, 'new', 'planned', 9, 1);",
    )
    .unwrap();
    assert!(
        refused(
            "INSERT INTO sessions (session_id, thread_id, attempt, reason, state, deadline, created_at)
             VALUES ('s2', 't1', 2, 'restart', 'planned', 9, 1);"
        )
        .contains("UNIQUE")
    );
    // A claimed run must name its process.
    assert!(
        refused("UPDATE sessions SET state = 'claimed' WHERE session_id = 's1'").contains("CHECK")
    );

    // One dedicated Rex server at a time.
    conn.execute_batch(
        "INSERT INTO rex_server (start_id, state, created_at) VALUES ('x1', 'starting', 1)",
    )
    .unwrap();
    assert!(
        refused(
            "INSERT INTO rex_server (start_id, state, created_at) VALUES ('x2', 'starting', 1)"
        )
        .contains("UNIQUE")
    );

    // Events are kept as written; only the notification mark may change.
    conn.execute_batch(
        "INSERT INTO events (at, actor, kind, level, detail) VALUES (1, 'kiki', 'test', 'silent', '{}')",
    )
    .unwrap();
    assert!(refused("DELETE FROM events").contains("events are kept"));
    assert!(refused("UPDATE events SET kind = 'other'").contains("events do not change"));
    conn.execute_batch("UPDATE events SET notified_at = 2")
        .unwrap();
    assert!(
        refused("INSERT INTO events (at, actor, kind, level, detail) VALUES (1, 'kiki', 'x', 'silent', 'not json')")
            .contains("CHECK")
    );
}
