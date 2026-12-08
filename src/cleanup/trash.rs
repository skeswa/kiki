//! The trash: where cleanup puts a thread's folder instead of deleting it.
//! See `docs/reference/book/03-threads.md#cleanup-and-trash` and the
//! `trash` table in `docs/reference/book/13-architecture/schema.md#trash`.
//!
//! Like a recycle bin, a folder waits here for `[cleanup] trash_days` (7
//! days by default) before it is deleted, so a mistake can still be undone.
//! Kiki only renames a folder into the trash, and never copies it. A rename
//! on one disk happens whole or not at all, so a folder is never half in
//! and half out.
//!
//! Just before the rename, kiki records every file and a fingerprint of its
//! bytes (a "hash"). A program that outlived its terminal may still write
//! into the moved folder. So before kiki deletes an entry by age, it
//! compares the folder with that record. If anything differs, it keeps the
//! entry and reports a "late edit" instead.
//!
//! Ignored files, such as `.env`, are recorded by name only, and are left
//! out of that comparison. jj never saved them, so they are deleted with
//! their folder. This is the one limit of
//! `docs/reference/book/02-invariants.md#no-edit-is-lost`.

use std::collections::BTreeSet;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Map, Value, json};

use crate::failure::Failure;
use crate::operations::Context;
use crate::store::{Event, Store, record_event};

/// One day, in milliseconds.
pub const DAY_MS: i64 = 86_400_000;

/// Refuses, with exit code 4, unless a plain rename can move `folder` into
/// `trash_dir`: both must be on one disk. Nothing is made or moved.
///
/// The trash may not exist yet, so its nearest existing folder decides.
pub fn check_same_disk(folder: &Path, trash_dir: &Path) -> Result<(), Failure> {
    let device = |path: &Path| -> Option<u64> {
        path.ancestors()
            .find_map(|dir| std::fs::metadata(dir).ok())
            .map(|meta| meta.dev())
    };
    let (Some(here), Some(there)) = (device(folder), device(trash_dir)) else {
        return Err(Failure::new(
            4,
            "trash_unreachable",
            format!(
                "kiki cannot read where {} or the trash {} is",
                folder.display(),
                trash_dir.display()
            ),
        ));
    };
    if here != there {
        return Err(Failure::new(
            4,
            "trash_other_disk",
            format!(
                "the trash {} is on another disk than {}, and kiki only renames folders into it, \
                 never copies them. Set [paths] trash_dir to a folder on the same disk",
                trash_dir.display(),
                folder.display()
            ),
        )
        .with_next("kk config get paths.trash_dir"));
    }
    Ok(())
}

/// The path a folder gets in the trash: `<trash>/<entry id>-<folder name>`.
pub fn entry_path(trash_dir: &Path, entry_id: &str, folder: &Path) -> PathBuf {
    let name = folder.file_name().map_or_else(
        || "folder".to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    trash_dir.join(format!("{entry_id}-{name}"))
}

/// The record of a folder's files, saved in `trash.file_record`.
///
/// `tracked` lists the files that jj saved, relative to the folder. Those
/// get a size and a hash. Every other file is ignored, so only its path is
/// kept; a folder holding no saved file at all is kept as one path ending
/// in `/`. With `tracked` as `None`, every file gets a hash.
///
/// jj's and Git's own records (`.jj`, `.git`) are left out: jj changes them
/// whenever it likes.
pub fn record(folder: &Path, tracked: Option<&BTreeSet<String>>) -> Value {
    let mut files = Map::new();
    let mut ignored = Vec::new();
    walk(folder, folder, tracked, &mut files, &mut ignored);
    json!({ "files": files, "ignored": ignored })
}

/// Walks one folder. Returns true if it holds a saved file.
fn walk(
    dir: &Path,
    root: &Path,
    tracked: Option<&BTreeSet<String>>,
    files: &mut Map<String, Value>,
    ignored: &mut Vec<String>,
) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    let mut names: Vec<_> = entries.flatten().collect();
    names.sort_by_key(|entry| entry.file_name());
    let mut any_saved = false;
    for entry in names {
        let path = entry.path();
        let name = entry.file_name();
        if dir == root && (name == ".jj" || name == ".git") {
            continue;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let relative = relative(&path, root);
        if kind.is_dir() {
            let mut inner_files = Map::new();
            let mut inner_ignored = Vec::new();
            if walk(&path, root, tracked, &mut inner_files, &mut inner_ignored) {
                any_saved = true;
                files.extend(inner_files);
                ignored.extend(inner_ignored);
            } else if tracked.is_some() {
                // Nothing in it was saved, so all of it is ignored, like a
                // `target/` folder of build output.
                ignored.push(format!("{relative}/"));
            } else {
                files.extend(inner_files);
            }
        } else if tracked.is_none_or(|tracked| tracked.contains(&relative)) {
            any_saved = true;
            if let Some(fingerprint) = fingerprint(&path) {
                files.insert(relative, fingerprint);
            }
        } else {
            ignored.push(relative);
        }
    }
    any_saved
}

/// A file's size and a hash of its bytes.
///
/// The hash is [FNV-1a], a simple, fast fingerprint. It is not meant to
/// stop someone who wants to fool it; it only notices a change.
///
/// [FNV-1a]: https://en.wikipedia.org/wiki/Fowler%E2%80%93Noll%E2%80%93Vo_hash_function
fn fingerprint(path: &Path) -> Option<Value> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    let bytes = if meta.file_type().is_symlink() {
        std::fs::read_link(path)
            .ok()?
            .into_os_string()
            .into_encoded_bytes()
    } else {
        std::fs::read(path).ok()?
    };
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in &bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    Some(json!({ "size": bytes.len(), "fnv1a": format!("{hash:016x}") }))
}

fn relative(path: &Path, root: &Path) -> String {
    path.strip_prefix(root)
        .map_or_else(|_| path.display().to_string(), |p| p.display().to_string())
}

/// Compares a folder with its record, leaving out ignored paths. Returns
/// the first difference in words, or `None` if they match.
pub fn difference(folder: &Path, record: &Value) -> Option<String> {
    let ignored: Vec<String> = record["ignored"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|path| path.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let is_ignored = |path: &str| {
        ignored.iter().any(|entry| match entry.strip_suffix('/') {
            Some(dir) => path.starts_with(&format!("{dir}/")),
            None => entry == path,
        })
    };
    let recorded = record["files"].as_object().cloned().unwrap_or_default();
    let mut now = Map::new();
    let mut extra = Vec::new();
    walk(folder, folder, None, &mut now, &mut extra);
    for (path, was) in &recorded {
        match now.get(path) {
            None => return Some(format!("{path} is gone")),
            Some(found) if found != was => return Some(format!("{path} changed")),
            Some(_) => {}
        }
    }
    now.keys()
        .find(|path| !recorded.contains_key(*path) && !is_ignored(path))
        .map(|path| format!("{path} is new"))
}

/// The total size of a folder's files, in bytes.
pub fn size(folder: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => size(&entry.path()),
            Ok(_) => entry.metadata().map_or(0, |meta| meta.len()),
            Err(_) => 0,
        })
        .sum()
}

/// Writes a `planned` entry, before its folder moves.
#[allow(clippy::too_many_arguments)]
pub fn plan(
    tx: &Transaction<'_>,
    entry_id: &str,
    repo_id: &str,
    thread_id: &str,
    original: &Path,
    trash_path: &Path,
    record: &Value,
    saved_commit: Option<&str>,
    now: i64,
) -> Result<(), Failure> {
    tx.execute(
        "INSERT INTO trash (entry_id, repo_id, thread_id, kind, original_path, trash_path,
           saved_commit, file_record, state, created_at)
         VALUES (?1, ?2, ?3, 'workspace', ?4, ?5, ?6, ?7, 'planned', ?8)
         ON CONFLICT (entry_id) DO UPDATE SET file_record = excluded.file_record,
           saved_commit = excluded.saved_commit
         WHERE trash.state = 'planned'",
        params![
            entry_id,
            repo_id,
            thread_id,
            original.to_string_lossy(),
            trash_path.to_string_lossy(),
            saved_commit,
            record.to_string(),
            now
        ],
    )
    .map_err(db("plan a trash entry"))?;
    Ok(())
}

/// Marks a planned entry `held` once its folder is in the trash, with the
/// day it may be deleted. Returns false if it was not planned.
pub fn hold(
    tx: &Transaction<'_>,
    entry_id: &str,
    actor: &str,
    keep_days: u32,
    now: i64,
) -> Result<bool, Failure> {
    let row: Option<(String, String, String, String)> = tx
        .query_row(
            "SELECT repo_id, thread_id, original_path, trash_path FROM trash
             WHERE entry_id = ?1 AND state = 'planned'",
            [entry_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()
        .map_err(db("read a trash entry"))?;
    let Some((repo_id, thread_id, from, to)) = row else {
        return Ok(false);
    };
    tx.execute(
        "UPDATE trash SET state = 'held', moved_at = ?1, delete_after = ?2
         WHERE entry_id = ?3 AND state = 'planned'",
        params![now, now + i64::from(keep_days) * DAY_MS, entry_id],
    )
    .map_err(db("hold a trash entry"))?;
    record_event(
        tx,
        &Event {
            at: now,
            repo_id: Some(&repo_id),
            thread_id: Some(&thread_id),
            actor,
            kind: "trash_moved_in",
            level: "silent",
            detail: json!({ "entry_id": entry_id, "from": from, "to": to }),
        },
    )?;
    Ok(true)
}

/// Moves `folder` into the trash in one go: plan the entry with its
/// record, rename, then hold it. Undoing a failed create uses this
/// (`03-threads.md#creating-a-thread`); cleanup runs the same parts as
/// separate journal steps.
#[allow(clippy::too_many_arguments)]
pub fn move_in(
    cx: &Context<'_>,
    repo_id: &str,
    thread_id: &str,
    folder: &Path,
    trash_dir: &Path,
    keep_days: u32,
    tracked: Option<&BTreeSet<String>>,
) -> Result<PathBuf, Failure> {
    check_same_disk(folder, trash_dir)?;
    make_trash(trash_dir)?;
    let entry_id = crate::store::new_id();
    let target = entry_path(trash_dir, &entry_id, folder);
    let record = record(folder, tracked);
    let mut store = Store::open(&cx.state_dir, cx.outside.stops.as_ref())?;
    let now = cx.now();
    store.write(|tx| {
        plan(
            tx, &entry_id, repo_id, thread_id, folder, &target, &record, None, now,
        )
    })?;
    rename(folder, &target)?;
    settle(cx, thread_id, folder, keep_days)?;
    Ok(target)
}

/// Marks planned entries of `folder` as held once the folder is in the
/// trash and gone from its old path. A crash between the rename and the
/// mark leaves a planned row; this finishes it.
pub fn settle(
    cx: &Context<'_>,
    thread_id: &str,
    folder: &Path,
    keep_days: u32,
) -> Result<(), Failure> {
    let mut store = Store::open(&cx.state_dir, cx.outside.stops.as_ref())?;
    let now = cx.now();
    let planned: Vec<(String, String)> = {
        let conn = store.reader();
        let mut statement = conn
            .prepare(
                "SELECT entry_id, trash_path FROM trash
                 WHERE thread_id = ?1 AND original_path = ?2 AND state = 'planned'",
            )
            .map_err(db("read the trash"))?;
        statement
            .query_map(params![thread_id, folder.to_string_lossy()], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .map_err(db("read the trash"))?
            .collect::<Result<_, _>>()
            .map_err(db("read the trash"))?
    };
    store.write(|tx| {
        for (entry_id, path) in &planned {
            if Path::new(path).exists() && folder.symlink_metadata().is_err() {
                hold(tx, entry_id, "kiki", keep_days, now)?;
            }
        }
        Ok(())
    })
}

/// Makes the trash folder, readable only by you, like the rest of kiki's
/// state.
pub fn make_trash(trash_dir: &Path) -> Result<(), Failure> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(trash_dir)
        .map_err(|error| {
            Failure::failed(
                "trash",
                format!("could not make the trash {}: {error}", trash_dir.display()),
            )
        })
}

/// Renames a folder. Both paths must be on one disk.
pub fn rename(from: &Path, to: &Path) -> Result<(), Failure> {
    std::fs::rename(from, to).map_err(|error| {
        Failure::failed(
            "rename",
            format!(
                "could not move {} to {}: {error}",
                from.display(),
                to.display()
            ),
        )
    })
}

/// One entry, as `kk trash ls` and the expiry read it.
#[derive(Debug, Clone)]
pub struct Entry {
    pub entry_id: String,
    pub repo_id: String,
    pub thread_id: String,
    pub thread_name: String,
    pub original_path: PathBuf,
    pub trash_path: PathBuf,
    pub record: Value,
    pub late_edit: Option<String>,
    pub state: String,
    pub moved_at: Option<i64>,
    pub delete_after: Option<i64>,
}

impl Entry {
    /// The short name people type: the last 8 characters of the id.
    pub fn short(&self) -> &str {
        &self.entry_id[self.entry_id.len().saturating_sub(8)..]
    }
}

/// The entries in `held`, `restoring`, or `deleting`, oldest first, in
/// `repos` or in every repo.
pub fn entries(conn: &Connection, repos: Option<&[String]>) -> Result<Vec<Entry>, Failure> {
    let mut statement = conn
        .prepare(
            "SELECT e.entry_id, e.repo_id, e.thread_id, t.slug, e.original_path, e.trash_path,
                    e.file_record, e.late_edit, e.state, e.moved_at, e.delete_after
             FROM trash e JOIN threads t ON t.thread_id = e.thread_id
             WHERE e.state IN ('held','restoring','deleting') AND e.kind = 'workspace'
             ORDER BY e.moved_at, e.entry_id",
        )
        .map_err(db("list the trash"))?;
    let all: Vec<Entry> = statement
        .query_map([], |row| {
            Ok(Entry {
                entry_id: row.get(0)?,
                repo_id: row.get(1)?,
                thread_id: row.get(2)?,
                thread_name: row.get(3)?,
                original_path: PathBuf::from(row.get::<_, String>(4)?),
                trash_path: PathBuf::from(row.get::<_, String>(5)?),
                record: row
                    .get::<_, Option<String>>(6)?
                    .and_then(|text| serde_json::from_str(&text).ok())
                    .unwrap_or(Value::Null),
                late_edit: row.get(7)?,
                state: row.get(8)?,
                moved_at: row.get(9)?,
                delete_after: row.get(10)?,
            })
        })
        .map_err(db("list the trash"))?
        .collect::<Result<_, _>>()
        .map_err(db("list the trash"))?;
    Ok(all
        .into_iter()
        .filter(|entry| repos.is_none_or(|repos| repos.contains(&entry.repo_id)))
        .collect())
}

/// Finds one entry by its full id or its short name.
pub fn find(conn: &Connection, word: &str) -> Result<Entry, Failure> {
    entries(conn, None)?
        .into_iter()
        .find(|entry| entry.entry_id == word || entry.short() == word)
        .ok_or_else(|| {
            Failure::new(2, "no_entry", format!("there is no trash entry {word}"))
                .with_next("kk trash ls")
        })
}

/// What catch-up does with the trash, in `repos` or everywhere: finish a
/// deletion that a crash cut short, notice entries that vanished, and
/// check entries past their day against their record. An entry that
/// differs is kept, and a late edit is reported once.
///
/// Deleting an entry past its day is due work, so only the watcher starts
/// it (`delete_due`). A command such as `kk ls` only looks: deleting a
/// large folder could make it slow, and nobody asked it to
/// (`docs/reference/book/13-architecture/op-log-watcher.md#what-catch-up-does`).
/// Finishing a deletion that a crash cut short is interrupted work, which
/// any caller finishes.
///
/// It also warns once when the trash's disk is low. It never deletes early
/// because of that.
///
/// Returns warnings for people.
pub fn look(
    cx: &Context<'_>,
    store: &mut Store,
    repos: Option<&[String]>,
    delete_due: bool,
) -> Result<Vec<String>, Failure> {
    let now = cx.now();
    let mut warnings = Vec::new();
    if let Some(warning) = check_disk(cx, store)? {
        warnings.push(warning);
    }
    for entry in entries(store.reader(), repos)? {
        match entry.state.as_str() {
            "deleting" => delete(cx, store, &entry, "kiki")?,
            "held" if !entry.trash_path.exists() => {
                store.write(|tx| {
                    let changed = tx
                        .execute(
                            "UPDATE trash SET state = 'deleted' WHERE entry_id = ?1
                             AND state = 'held'",
                            [&entry.entry_id],
                        )
                        .map_err(db("mark a vanished entry"))?;
                    if changed == 1 {
                        entry_event(
                            tx,
                            &entry,
                            "kiki",
                            "trash_vanished",
                            "silent",
                            now,
                            json!({}),
                        )?;
                    }
                    Ok(())
                })?;
            }
            "held"
                if entry.late_edit.is_none()
                    && entry.delete_after.is_some_and(|day| day <= now) =>
            {
                match difference(&entry.trash_path, &entry.record) {
                    None if !delete_due => {}
                    None => {
                        if claim_delete(store, &entry)? {
                            cx.stop("trash.delete:before");
                            delete(cx, store, &entry, "kiki")?;
                        }
                    }
                    Some(what) => {
                        store.write(|tx| {
                            let changed = tx
                                .execute(
                                    "UPDATE trash SET late_edit = ?1 WHERE entry_id = ?2
                                     AND state = 'held' AND late_edit IS NULL",
                                    params![what, entry.entry_id],
                                )
                                .map_err(db("record a late edit"))?;
                            if changed == 1 {
                                entry_event(
                                    tx,
                                    &entry,
                                    "kiki",
                                    "trash_late_edit",
                                    "loud",
                                    now,
                                    json!({ "what": what }),
                                )?;
                            }
                            Ok(())
                        })?;
                        warnings.push(format!(
                            "kept trash entry {} of {}: {what} after it was moved there",
                            entry.short(),
                            entry.thread_name
                        ));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(warnings)
}

/// The trash's disk counts as low when less than this share of it is
/// free. The book says only "nearly full", so this number is kiki's own
/// choice: one twentieth, 5%, on any size of disk.
const LOW_DISK_SHARE: u64 = 20;

/// Raises `trash_disk_low` when the disk that holds the trash becomes low,
/// and a silent `trash_disk_ok` when it is not low any more, so the
/// attention list shows the warning only while it is true. Returns a
/// warning while the disk is low.
fn check_disk(cx: &Context<'_>, store: &mut Store) -> Result<Option<String>, Failure> {
    let trash_dir = crate::config::Config::read()?
        .settings(None)
        .paths
        .trash_dir;
    // The trash folder may not exist yet; its disk is that of the nearest
    // folder above it that does.
    let Some(space) = trash_dir
        .ancestors()
        .find(|dir| dir.exists())
        .and_then(|dir| cx.outside.processes.disk_space(dir))
    else {
        return Ok(None);
    };
    let low = space.free.saturating_mul(LOW_DISK_SHARE) < space.total;
    let was_low = disk_low_now(store.reader())?.is_some();
    let text = format!(
        "the disk that holds the trash is nearly full: {} free of {}; kiki deletes nothing early, so run kk trash empty to make room",
        human(space.free),
        human(space.total)
    );
    if low != was_low {
        let now = cx.now();
        store.write(|tx| {
            // Another caller may have said it first.
            if disk_low_now(tx)?.is_some() == low {
                return Ok(());
            }
            record_event(
                tx,
                &Event {
                    at: now,
                    repo_id: None,
                    thread_id: None,
                    actor: "kiki",
                    kind: if low {
                        "trash_disk_low"
                    } else {
                        "trash_disk_ok"
                    },
                    level: if low { "loud" } else { "silent" },
                    detail: json!({
                        "free": space.free,
                        "total": space.total,
                        "folder": trash_dir,
                        "text": text,
                    }),
                },
            )?;
            Ok(())
        })?;
    }
    Ok(low.then_some(text))
}

/// The low-disk warning that still stands, for the attention list: the
/// newest of `trash_disk_low` and `trash_disk_ok` is a `trash_disk_low`.
pub fn disk_low_now(conn: &Connection) -> Result<Option<String>, Failure> {
    let newest: Option<(String, String)> = conn
        .query_row(
            "SELECT kind, detail FROM events WHERE kind IN ('trash_disk_low','trash_disk_ok')
             ORDER BY seq DESC LIMIT 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(db("read the disk warnings"))?;
    Ok(newest
        .filter(|(kind, _)| kind == "trash_disk_low")
        .map(|(_, detail)| {
            serde_json::from_str::<Value>(&detail)
                .ok()
                .and_then(|detail| detail["text"].as_str().map(str::to_string))
                .unwrap_or_default()
        }))
}

/// A size in bytes for people, such as `14 GB`.
pub fn human(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    let mut size = bytes as f64;
    let mut unit = 0;
    while size >= 1000.0 && unit < UNITS.len() - 1 {
        size /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} bytes")
    } else {
        format!("{size:.0} {}", UNITS[unit])
    }
}

/// Claims a `held` entry for deletion. Only one caller wins.
pub fn claim_delete(store: &mut Store, entry: &Entry) -> Result<bool, Failure> {
    store.write(|tx| {
        let changed = tx
            .execute(
                "UPDATE trash SET state = 'deleting' WHERE entry_id = ?1 AND state = 'held'",
                [&entry.entry_id],
            )
            .map_err(db("claim a trash entry"))?;
        Ok(changed == 1)
    })
}

/// Deletes a claimed entry's folder, ignored files included, and marks it
/// deleted. Safe to repeat after a crash.
pub fn delete(
    cx: &Context<'_>,
    store: &mut Store,
    entry: &Entry,
    actor: &str,
) -> Result<(), Failure> {
    if entry.trash_path.symlink_metadata().is_ok() {
        std::fs::remove_dir_all(&entry.trash_path).map_err(|error| {
            Failure::failed(
                "trash",
                format!("could not delete {}: {error}", entry.trash_path.display()),
            )
        })?;
    }
    let now = cx.now();
    store.write(|tx| {
        let changed = tx
            .execute(
                "UPDATE trash SET state = 'deleted' WHERE entry_id = ?1 AND state = 'deleting'",
                [&entry.entry_id],
            )
            .map_err(db("mark a trash entry deleted"))?;
        if changed == 1 {
            entry_event(tx, entry, actor, "trash_deleted", "silent", now, json!({}))?;
        }
        Ok(())
    })
}

pub fn entry_event(
    tx: &Transaction<'_>,
    entry: &Entry,
    actor: &str,
    kind: &str,
    level: &str,
    now: i64,
    mut detail: Value,
) -> Result<i64, Failure> {
    detail["entry_id"] = json!(entry.entry_id);
    detail["path"] = json!(entry.trash_path);
    record_event(
        tx,
        &Event {
            at: now,
            repo_id: Some(&entry.repo_id),
            thread_id: Some(&entry.thread_id),
            actor,
            kind,
            level,
            detail,
        },
    )
}

/// The newest held entry of a thread's folder, if any: the one reopen
/// copies ignored files from.
pub fn newest_of(conn: &Connection, thread_id: &str) -> Result<Option<Entry>, Failure> {
    Ok(entries(conn, None)?
        .into_iter()
        .filter(|entry| entry.thread_id == thread_id && entry.state == "held")
        .max_by_key(|entry| entry.moved_at))
}

/// Copies the ignored files of a trash entry into `folder`. A file that
/// `folder` already has is never overwritten. The entry stays as it is.
/// Returns the paths copied.
pub fn copy_ignored(entry: &Entry, folder: &Path) -> Result<Vec<String>, Failure> {
    let ignored: Vec<String> = entry.record["ignored"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|path| path.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let mut copied = Vec::new();
    for path in ignored {
        let relative = path.trim_end_matches('/');
        let from = entry.trash_path.join(relative);
        let to = folder.join(relative);
        copy_missing(&from, &to, relative, &mut copied)?;
    }
    Ok(copied)
}

fn copy_missing(
    from: &Path,
    to: &Path,
    relative: &str,
    copied: &mut Vec<String>,
) -> Result<(), Failure> {
    let Ok(meta) = std::fs::symlink_metadata(from) else {
        return Ok(());
    };
    let fail = |error: std::io::Error| {
        Failure::failed(
            "copy",
            format!("could not copy {} back: {error}", from.display()),
        )
    };
    if meta.is_dir() {
        std::fs::create_dir_all(to).map_err(fail)?;
        for entry in std::fs::read_dir(from).map_err(fail)?.flatten() {
            let name = entry.file_name();
            let inner = format!("{relative}/{}", name.to_string_lossy());
            copy_missing(&entry.path(), &to.join(&name), &inner, copied)?;
        }
        return Ok(());
    }
    if to.symlink_metadata().is_ok() {
        return Ok(());
    }
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(fail)?;
    }
    if meta.file_type().is_symlink() {
        let target = std::fs::read_link(from).map_err(fail)?;
        std::os::unix::fs::symlink(target, to).map_err(fail)?;
    } else {
        std::fs::copy(from, to).map_err(fail)?;
    }
    copied.push(relative.to_string());
    Ok(())
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
