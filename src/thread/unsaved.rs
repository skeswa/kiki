//! Unsaved files: files in a thread's folder that jj did not save and that
//! are not ignored. See `docs/reference/book/02-invariants.md#unsaved-files`.
//!
//! A [snapshot](https://docs.jj-vcs.dev/latest/working-copy/) that exits
//! with 0 does not prove that jj saved every file. jj skips a new file
//! above `snapshot.max-new-file-size` (1 MiB by default), prints a warning,
//! and reports success (measured on jj 0.46.0). Like a photocopier that
//! quietly leaves out the oversized page, the copy looks complete. So kiki
//! reads the warning after its own snapshots ([`snapshot`]), keeps the list
//! on the thread's row ([`record`]), and counts each file as unfinished
//! work ([`Unfinished`]).
//!
//! Close, a fold, and automatic cleanup must refuse while one exists, and
//! name it. No flag overrides that. Each calls [`guard`] before it moves
//! anything. `kk close` does. A fold and automatic cleanup are not built
//! yet; when each is, it must call [`guard`] too (issue #29).

use std::os::fd::RawFd;
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};

use crate::failure::Failure;
use crate::operations::Context;
use crate::outside::jj::{self, Unsaved};
use crate::store::{Event, Store, record_event};

/// The `reason` that scripts read when an unsaved file stops an action
/// (`docs/reference/book/09-commands.md#output-for-scripts`).
pub const REASON: &str = "unsaved_files";

/// Takes a snapshot of the workspace folder `root` with `jj status`, and
/// returns the files jj did not save and does not ignore, with paths
/// relative to `root`.
///
/// A snapshot changes the repo, so the caller must hold the thread lock
/// and the repo lock, and pass their open files in `locks`
/// (`docs/reference/book/13-architecture/op-log-watcher.md#reading-jj`).
///
/// It fails, and never answers "none", when jj cannot snapshot the folder,
/// as in a [stale workspace](https://docs.jj-vcs.dev/latest/working-copy/#stale-working-copy),
/// or when jj's warning cannot be read.
pub fn snapshot(cx: &Context<'_>, root: &Path, locks: &[RawFd]) -> Result<Unsaved, Failure> {
    let output = cx
        .outside
        .jj
        .run(root, &["status"], locks)
        .map_err(|error| error.into_failure("jj_failed"))?;
    jj::unsaved_files(root, &output.stdout_text(), &output.stderr_text())
        .map_err(|problem| Failure::outside("jj_unreadable", problem))
}

/// Saves `files` as the thread's unsaved files, in `threads.unsaved`.
/// Returns whether the list changed.
///
/// A change adds a silent `unsaved_files` event, so the event list shows
/// when a file became unsaved and when it stopped being one.
pub fn record(
    tx: &Transaction<'_>,
    thread_id: &str,
    files: &[String],
    now: i64,
) -> Result<bool, Failure> {
    let Some((repo_id, saved)) = tx
        .query_row(
            "SELECT repo_id, unsaved FROM threads WHERE thread_id = ?1",
            [thread_id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()
        .map_err(db("read a thread's unsaved files"))?
    else {
        return Err(no_thread(thread_id));
    };
    let before = parse_column(&saved)?;
    if before == files {
        return Ok(false);
    }
    tx.execute(
        "UPDATE threads SET unsaved = ?1 WHERE thread_id = ?2",
        params![json!(files).to_string(), thread_id],
    )
    .map_err(db("save a thread's unsaved files"))?;
    record_event(
        tx,
        &Event {
            at: now,
            repo_id: Some(&repo_id),
            thread_id: Some(thread_id),
            actor: "kiki",
            kind: "unsaved_files",
            level: "silent",
            detail: json!({ "files": files, "before": before }),
        },
    )?;
    Ok(true)
}

/// A thread's unfinished work, as kiki last saw it: anything with content
/// above its finished tip
/// (`docs/reference/book/appendix-a-glossary.md#unfinished-work`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unfinished {
    /// Files that jj saved above the finished tip: `threads.unfinished`.
    pub saved: i64,
    /// Files that jj did not save: `threads.unsaved`.
    pub unsaved: Vec<String>,
}

impl Unfinished {
    /// Every file of unfinished work.
    ///
    /// The two kinds never overlap: jj's diff shows only files that jj
    /// saved, and an unsaved file is one it did not. So they add up.
    pub fn files(&self) -> i64 {
        self.saved + self.unsaved.len() as i64
    }

    /// Whether there is any unfinished work.
    pub fn any(&self) -> bool {
        self.files() > 0
    }

    /// The two fields of the thread shape that this module owns:
    /// `unfinished_files` and `unsaved_files`
    /// (`docs/reference/book/09-commands.md#output-for-scripts`). The code
    /// that prints a whole thread adds them to its object.
    pub fn shape(&self) -> Value {
        json!({
            "unfinished_files": self.files(),
            "unsaved_files": self.unsaved,
        })
    }
}

/// Reads a thread's unfinished work from its row.
pub fn unfinished(conn: &Connection, thread_id: &str) -> Result<Unfinished, Failure> {
    let (saved, unsaved): (i64, String) = conn
        .query_row(
            "SELECT unfinished, unsaved FROM threads WHERE thread_id = ?1",
            [thread_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(db("read a thread's unfinished work"))?
        .ok_or_else(|| no_thread(thread_id))?;
    Ok(Unfinished {
        saved,
        unsaved: parse_column(&unsaved)?,
    })
}

/// The actions that must not run while a thread has an unsaved file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// `kk close`, with any flag (`docs/reference/book/03-threads.md#closing-a-thread`).
    Close,
    /// Folding a helper into its parent (`docs/reference/book/07-publishing.md`).
    Fold,
    /// Automatic cleanup (`docs/reference/book/03-threads.md#cleanup-and-trash`).
    Cleanup,
}

impl Action {
    fn says(self) -> &'static str {
        match self {
            Action::Close => "kk close",
            Action::Fold => "the fold",
            Action::Cleanup => "cleanup",
        }
    }
}

/// Refuses `action` on thread `name`, whose folder is `root`, if jj left
/// any file unsaved.
///
/// The refusal exits with code 4 and names each file and the three fixes:
/// ignore it, raise jj's limit, or move it
/// (`docs/reference/book/09-commands.md#kk-close`). When jj refused files
/// for their size, its `next` command raises the limit just enough, so the
/// user need not work out the number.
pub fn refuse(action: Action, name: &str, root: &Path, unsaved: &Unsaved) -> Result<(), Failure> {
    let files = &unsaved.paths;
    if files.is_empty() {
        return Ok(());
    }
    let (count, them) = if files.len() == 1 {
        ("1 file".to_string(), "it")
    } else {
        (format!("{} files", files.len()), "them")
    };
    let listed = files
        .iter()
        .map(|file| format!("{file:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    let message = format!(
        "{} refuses: {name} has {count} that jj did not save: {listed}. \
         Add {them} to .gitignore, raise jj's size limit, or move {them} out of {}.",
        action.says(),
        root.display()
    );
    let mut failure = Failure::new(4, REASON, message);
    if let Some(largest) = unsaved.largest {
        failure = failure.with_next(format!(
            "jj config set --repo snapshot.max-new-file-size {largest}"
        ));
    }
    Err(failure)
}

/// Snapshots a thread's folder, saves its unsaved files, and refuses
/// `action` if there are any. Close, a fold, and cleanup each call this
/// before they move anything.
///
/// The list is saved before the refusal, so `kk status` can name the files
/// afterwards. The caller holds the thread lock and the repo lock, as for
/// [`snapshot`], and must not be inside a [`Store::write`].
pub fn guard(
    cx: &Context<'_>,
    store: &mut Store,
    thread_id: &str,
    action: Action,
    locks: &[RawFd],
) -> Result<(), Failure> {
    let (name, root): (String, String) = store
        .reader()
        .query_row(
            "SELECT slug, workspace_path FROM threads WHERE thread_id = ?1",
            [thread_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(db("read a thread's folder"))?
        .ok_or_else(|| no_thread(thread_id))?;
    let root = Path::new(&root);
    let unsaved = snapshot(cx, root, locks)?;
    let now = cx.now();
    store.write(|tx| record(tx, thread_id, &unsaved.paths, now))?;
    refuse(action, &name, root, &unsaved)
}

/// Reads `threads.unsaved`, a JSON list of paths. Anything else is an
/// error, because reading it as "no files" could let a close go ahead.
fn parse_column(text: &str) -> Result<Vec<String>, Failure> {
    serde_json::from_str(text).map_err(|error| {
        Failure::failed(
            "database",
            format!("a thread's list of unsaved files is not a list of paths: {error}"),
        )
    })
}

fn no_thread(thread_id: &str) -> Failure {
    Failure::new(2, "no_thread", format!("there is no thread {thread_id}"))
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
