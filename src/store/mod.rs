//! The state database. This is the only module that opens it.
//!
//! Kiki keeps all of its own records in one [SQLite](https://www.sqlite.org/)
//! file, `state.db`, in the state folder. The tables and the rules for writing
//! them are in `docs/reference/book/13-architecture/schema.md`.

use std::fs::DirBuilder;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rusqlite::{Connection, ErrorCode, OptionalExtension, Transaction, TransactionBehavior};

use crate::failure::Failure;
use crate::outside::StopPoints;

/// The schema version that this build of kiki reads and writes.
pub const SCHEMA_VERSION: i64 = MIGRATIONS.len() as i64;

/// Each step that changes the tables, oldest first. Step `n` here moves the
/// database from version `n` to version `n + 1`. Steps only go forward, and a
/// released step is never edited; a change gets a new step instead.
const MIGRATIONS: &[&str] = &[
    // 1: the `meta` table, which holds `schema_version`.
    "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT;",
    // 2: every other table in the schema chapter.
    include_str!("schema_v2.sql"),
    // 3: Codex hook trust and when each launch was claimed (D-0035), and
    // `repair_findings`, the deep repair checks that `kk watch` saves
    // (D-0037). Neither had shipped, so they share one step.
    concat!(
        include_str!("schema_v3_hook_trust.sql"),
        include_str!("repair_findings.sql")
    ),
];

/// How long a command waits for another program's write to finish before it
/// gives up.
const COMMAND_BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// How long a hook waits instead. An agent waits for its hooks, so a hook
/// that finds the database busy gives up quickly and lets the next one catch
/// up. See `docs/reference/book/13-architecture/harness-adapter.md#hooks-never-block`.
pub const HOOK_BUSY_TIMEOUT: Duration = Duration::from_millis(200);

/// An open state database, brought up to this build's schema version.
pub struct Store {
    conn: Connection,
}

impl Store {
    /// Opens `state.db` in `state_dir`, creating both if needed, and applies
    /// any migrations this build has that the file does not.
    ///
    /// Refuses with exit code 1 if the file was written by a newer kiki,
    /// because this build cannot know what the newer tables mean.
    ///
    /// `stops` lets the test program kill this process partway through a
    /// migration. The shipped `kk` passes stop points that do nothing.
    pub fn open(state_dir: &Path, stops: &dyn StopPoints) -> Result<Store, Failure> {
        let (conn, path) = connect(state_dir, COMMAND_BUSY_TIMEOUT)?;
        let mut store = Store { conn };
        store.migrate(&path, stops)?;
        Ok(store)
    }

    /// Opens the database for a hook, which waits less and never migrates.
    ///
    /// Returns `None` when the file is missing or has another schema
    /// version. The schema chapter says a hook then exits 0 and lets the
    /// agent go on, so the next command can migrate.
    pub fn open_for_hook(state_dir: &Path) -> Result<Option<Store>, Failure> {
        if !state_dir.join("state.db").is_file() {
            return Ok(None);
        }
        let (conn, _) = connect(state_dir, HOOK_BUSY_TIMEOUT)?;
        let store = Store { conn };
        if store.schema_version()? != SCHEMA_VERSION {
            return Ok(None);
        }
        Ok(Some(store))
    }

    /// The schema version saved in the file. A file with no `meta` table is
    /// version 0: it is new and empty.
    pub fn schema_version(&self) -> Result<i64, Failure> {
        read_version(&self.conn)
    }

    /// Runs `change` in one short write transaction and saves it.
    ///
    /// The transaction starts with `BEGIN IMMEDIATE`, which takes the write
    /// lock at once. It first checks that the file still has this build's
    /// schema version. An old watcher that outlived an upgrade then stops
    /// instead of writing to tables it does not know. If `change` fails,
    /// nothing it did is saved.
    ///
    /// Do not run another program or take a file lock inside `change`. The
    /// lock order in `docs/reference/book/13-architecture/crates.md#locks`
    /// puts the database last.
    pub fn write<T>(
        &mut self,
        change: impl FnOnce(&Transaction<'_>) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db("take the write lock"))?;
        let found = read_version(&tx)?;
        if found != SCHEMA_VERSION {
            return Err(Failure::failed(
                "schema_changed",
                format!(
                    "the state database is at schema version {found}, but this kk writes only version {SCHEMA_VERSION}"
                ),
            ));
        }
        let value = change(&tx)?;
        tx.commit().map_err(db("save a change"))?;
        Ok(value)
    }

    /// The open connection, for reads. Writes go through [`Store::write`].
    pub fn reader(&self) -> &Connection {
        &self.conn
    }

    /// A number that changes when another connection saves a change.
    /// This connection's own writes leave it alone, so the watcher can
    /// tell its own writes from everyone else's.
    /// <https://www.sqlite.org/pragma.html#pragma_data_version>
    pub fn data_version(&self) -> Result<i64, Failure> {
        self.conn
            .query_row("PRAGMA data_version", [], |row| row.get(0))
            .map_err(db("read its data version"))
    }
}

/// Reads one value from the `meta` table.
pub fn meta(conn: &Connection, key: &str) -> Result<Option<String>, Failure> {
    conn.query_row("SELECT value FROM meta WHERE key = ?1", [key], |row| {
        row.get(0)
    })
    .optional()
    .map_err(db("read the meta table"))
}

/// Saves one value in the `meta` table, inside a write.
pub fn set_meta(tx: &Transaction<'_>, key: &str, value: &str) -> Result<(), Failure> {
    tx.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        [key, value],
    )
    .map_err(db("save to the meta table"))?;
    Ok(())
}

/// One saved event, as `kk events --json` prints it. A notification
/// command gets the same object.
#[derive(Debug, Clone)]
pub struct SavedEvent {
    pub seq: i64,
    pub at: i64,
    pub repo_id: Option<String>,
    pub thread_id: Option<String>,
    pub actor: String,
    pub kind: String,
    pub level: String,
    pub detail: serde_json::Value,
}

impl SavedEvent {
    /// The columns [`SavedEvent::from_row`] reads, in order, from `events`
    /// named `e`.
    pub const COLUMNS: &'static str =
        "e.seq, e.at, e.repo_id, e.thread_id, e.actor, e.kind, e.level, e.detail";

    /// Reads the first eight columns of a row selected with
    /// [`SavedEvent::COLUMNS`].
    pub fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SavedEvent> {
        Ok(SavedEvent {
            seq: row.get(0)?,
            at: row.get(1)?,
            repo_id: row.get(2)?,
            thread_id: row.get(3)?,
            actor: row.get(4)?,
            kind: row.get(5)?,
            level: row.get(6)?,
            detail: serde_json::from_str(&row.get::<_, String>(7)?)
                .unwrap_or(serde_json::Value::Null),
        })
    }

    /// The object `kk events --json` prints.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "seq": self.seq,
            "time": crate::outside::clock::utc_text(self.at),
            "repo_id": self.repo_id,
            "thread_id": self.thread_id,
            "actor": self.actor,
            "kind": self.kind,
            "detail": self.detail,
        })
    }
}

/// A new id for a row, as text. Ids are [UUIDs] of version 7, which begin
/// with the time they were made, so newer ids sort after older ones.
///
/// [UUIDs]: https://www.rfc-editor.org/rfc/rfc9562#name-uuid-version-7
pub fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

/// One line of the event list, as `docs/reference/book/13-architecture/schema.md#events`
/// describes it. Save it with [`record_event`] in the same transaction as the
/// change it describes.
#[derive(Debug, Clone)]
pub struct Event<'a> {
    /// When it happened, in milliseconds since 1970, from the clock.
    pub at: i64,
    pub repo_id: Option<&'a str>,
    pub thread_id: Option<&'a str>,
    /// `owner`, a thread id, or `kiki`.
    pub actor: &'a str,
    pub kind: &'a str,
    /// `loud`, `soft`, or `silent`: how strongly to notify.
    pub level: &'a str,
    pub detail: serde_json::Value,
}

/// Adds `event` to the event list and returns its `seq` number.
pub fn record_event(tx: &Transaction<'_>, event: &Event<'_>) -> Result<i64, Failure> {
    tx.execute(
        "INSERT INTO events (at, repo_id, thread_id, actor, kind, level, detail)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        rusqlite::params![
            event.at,
            event.repo_id,
            event.thread_id,
            event.actor,
            event.kind,
            event.level,
            event.detail.to_string(),
        ],
    )
    .map_err(db("record an event"))?;
    Ok(tx.last_insert_rowid())
}

/// Opens `state.db` with the settings that every caller needs.
fn connect(state_dir: &Path, busy_timeout: Duration) -> Result<(Connection, PathBuf), Failure> {
    create_private_dir(state_dir)?;
    let path = state_dir.join("state.db");
    let conn = Connection::open(&path).map_err(db("open it"))?;

    // These settings, and why each is needed, are listed in the schema
    // chapter under "One database".
    conn.busy_timeout(busy_timeout)
        .map_err(db("set its busy timeout"))?;
    use_wal(&conn, busy_timeout)?;
    // A saved row survives a power cut. `fullfsync` is the macOS setting
    // that makes the disk itself flush; other systems ignore it.
    conn.pragma_update(None, "synchronous", "FULL")
        .map_err(db("set synchronous"))?;
    conn.pragma_update(None, "fullfsync", "ON")
        .map_err(db("set fullfsync"))?;
    conn.pragma_update(None, "foreign_keys", "ON")
        .map_err(db("turn on foreign keys"))?;
    Ok((conn, path))
}

impl Store {
    fn migrate(&mut self, path: &Path, stops: &dyn StopPoints) -> Result<(), Failure> {
        let found = read_version(&self.conn)?;
        check_not_newer(found, path)?;
        if found == SCHEMA_VERSION {
            return Ok(());
        }

        // Keep a copy of a database that already holds records, in case a step
        // is wrong. A new, empty file has nothing worth copying.
        if found > 0 {
            let copy = backup_path(path, found + 1);
            self.conn
                .backup(
                    rusqlite::MAIN_DB,
                    &copy,
                    None::<fn(rusqlite::backup::Progress)>,
                )
                .map_err(|error| {
                    Failure::failed(
                        "database",
                        format!(
                            "could not copy the database to {} before migrating: {error}",
                            copy.display()
                        ),
                    )
                })?;
        }

        // `BEGIN IMMEDIATE` takes the write lock at once. Another `kk` that is
        // migrating at the same moment waits here, then reads the new version
        // and finds nothing left to do. A crash before the commit leaves the
        // old version whole.
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db("take the write lock to migrate"))?;
        let found = read_version(&tx)?;
        check_not_newer(found, path)?;
        for step in &MIGRATIONS[found as usize..] {
            tx.execute_batch(step).map_err(db("apply a migration"))?;
        }
        tx.execute(
            "INSERT INTO meta (key, value) VALUES ('schema_version', ?1)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [SCHEMA_VERSION.to_string()],
        )
        .map_err(db("save the schema version"))?;
        // A crash here, with the steps applied but not saved, must leave the
        // old version whole.
        stops.reached("store.migrate:before");
        tx.commit().map_err(db("commit the migration"))?;
        stops.reached("store.migrate:after");
        Ok(())
    }
}

/// Puts the file in write-ahead logging ("WAL") mode, where readers do not
/// wait for a writer. The mode is saved in the file, so this does nothing
/// after the first time.
///
/// The first switch needs a lock that no other connection shares. If several
/// `kk` programs make the database at once, each holds a shared lock and asks
/// for that lock. Waiting could never end, like two people who each hold a
/// door for the other ("deadlock"). So SQLite refuses at once with "database
/// is locked" and ignores the busy timeout. Kiki tries again for as long as the
/// busy timeout would have allowed.
/// deadlock: https://en.wikipedia.org/wiki/Deadlock
fn use_wal(conn: &Connection, busy_timeout: Duration) -> Result<(), Failure> {
    let read_mode = |sql: &str| conn.query_row(sql, [], |row| row.get::<_, String>(0));
    if read_mode("PRAGMA journal_mode")
        .map_err(db("read its journal mode"))?
        .eq_ignore_ascii_case("wal")
    {
        return Ok(());
    }

    let deadline = Instant::now() + busy_timeout;
    let mode = loop {
        match read_mode("PRAGMA journal_mode = WAL") {
            Err(error)
                if error.sqlite_error_code() == Some(ErrorCode::DatabaseBusy)
                    && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(5));
            }
            other => break other.map_err(db("turn on WAL mode"))?,
        }
    };
    if !mode.eq_ignore_ascii_case("wal") {
        return Err(Failure::failed(
            "database",
            format!("the state database could not use WAL mode; it reported {mode}"),
        ));
    }
    Ok(())
}

fn read_version(conn: &Connection) -> Result<i64, Failure> {
    let has_meta: bool = conn
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'meta')",
            [],
            |row| row.get(0),
        )
        .map_err(db("read its tables"))?;
    if !has_meta {
        return Ok(0);
    }
    let value: Option<String> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'schema_version'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("read the schema version"))?;
    match value {
        None => Ok(0),
        Some(text) => text.parse().map_err(|_| {
            Failure::failed(
                "database",
                format!("the saved schema version {text:?} is not a number"),
            )
        }),
    }
}

fn check_not_newer(found: i64, path: &Path) -> Result<(), Failure> {
    if found > SCHEMA_VERSION {
        return Err(Failure::failed(
            "schema_newer",
            format!(
                "{} has schema version {found}, but this kk knows only version {SCHEMA_VERSION}; use a newer kk",
                path.display()
            ),
        ));
    }
    Ok(())
}

/// Turns a SQLite error into a failure that names the step that failed.
fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}

/// `state.db.before-<n>`: the copy taken before migration step `n` runs.
fn backup_path(path: &Path, first_step: i64) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".before-{first_step}"));
    PathBuf::from(name)
}

/// Creates the state folder so that only its owner can open it, because it
/// will hold messages from agents. Folders above it get the usual permissions.
fn create_private_dir(dir: &Path) -> Result<(), Failure> {
    if dir.is_dir() {
        return Ok(());
    }
    let cannot = |error: std::io::Error| {
        Failure::failed(
            "state_dir",
            format!("could not create {}: {error}", dir.display()),
        )
    };
    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent).map_err(cannot)?;
    }
    match DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => Ok(()),
        // Another `kk` made it first, which is fine.
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(cannot(error)),
    }
}
