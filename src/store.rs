//! The state database. This is the only module that opens it.
//!
//! Kiki keeps all of its own records in one [SQLite](https://www.sqlite.org/)
//! file, `state.db`, in the state folder. The tables and the rules for writing
//! them are in `docs/reference/book/13-architecture/schema.md`.

use std::fs::DirBuilder;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rusqlite::{Connection, ErrorCode, OptionalExtension, TransactionBehavior};

use crate::failure::Failure;

/// The schema version that this build of kiki reads and writes.
pub const SCHEMA_VERSION: i64 = MIGRATIONS.len() as i64;

/// Each step that changes the tables, oldest first. Step `n` here moves the
/// database from version `n` to version `n + 1`. Steps only go forward, and a
/// released step is never edited; a change gets a new step instead.
const MIGRATIONS: &[&str] = &[
    // 1: the `meta` table, which holds `schema_version`.
    "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT;",
];

/// How long a command waits for another program's write to finish before it
/// gives up. Hooks will use a shorter wait when they exist.
const COMMAND_BUSY_TIMEOUT: Duration = Duration::from_secs(5);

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
    pub fn open(state_dir: &Path) -> Result<Store, Failure> {
        create_private_dir(state_dir)?;
        let path = state_dir.join("state.db");
        let conn = Connection::open(&path).map_err(db("open it"))?;

        // These settings, and why each is needed, are listed in the schema
        // chapter under "One database".
        conn.busy_timeout(COMMAND_BUSY_TIMEOUT)
            .map_err(db("set its busy timeout"))?;
        use_wal(&conn)?;
        // A saved row survives a power cut. `fullfsync` is the macOS setting
        // that makes the disk itself flush; other systems ignore it.
        conn.pragma_update(None, "synchronous", "FULL")
            .map_err(db("set synchronous"))?;
        conn.pragma_update(None, "fullfsync", "ON")
            .map_err(db("set fullfsync"))?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(db("turn on foreign keys"))?;

        let mut store = Store { conn };
        store.migrate(&path)?;
        Ok(store)
    }

    /// The schema version saved in the file. A file with no `meta` table is
    /// version 0: it is new and empty.
    pub fn schema_version(&self) -> Result<i64, Failure> {
        read_version(&self.conn)
    }

    fn migrate(&mut self, path: &Path) -> Result<(), Failure> {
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
        tx.commit().map_err(db("commit the migration"))?;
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
fn use_wal(conn: &Connection) -> Result<(), Failure> {
    let read_mode = |sql: &str| conn.query_row(sql, [], |row| row.get::<_, String>(0));
    if read_mode("PRAGMA journal_mode")
        .map_err(db("read its journal mode"))?
        .eq_ignore_ascii_case("wal")
    {
        return Ok(());
    }

    let deadline = Instant::now() + COMMAND_BUSY_TIMEOUT;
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
