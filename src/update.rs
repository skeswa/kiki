//! Base updates: save every edit, move the thread's files, then prove that
//! no edit was lost. See `docs/reference/book/05-cascade.md`, sections
//! "Saving before moving", "Moving", and "Proving nothing was lost".
//!
//! Like someone who changes a tablecloth between courses, kiki lifts every
//! plate (saves), changes the cloth (moves), puts the plates back, and
//! counts them (proves). If the count is off, it stops and keeps every
//! copy: the thread goes to `recovery`, the agent is told to wait, and you
//! get a notification.
//!
//! One update is one operation in the [operations journal](crate::operations),
//! with these steps:
//!
//! 1. `save`: jj takes a [snapshot] in the thread's folder, and kiki copies
//!    the folder to a recovery folder, `<state>/recovery/<id>`, one for each try.
//!    The copy also holds what jj does not save: unsaved files and ignored
//!    files ([`save`]).
//! 2. `prepare`: kiki copies the folder again, and jj records the newest
//!    save in the copy. In a [stale] folder, `jj workspace update-stale`
//!    runs there. jj then has two commits for `@`: a clean one and one
//!    with the edits. Either one may become the working revision.
//! 3. `restore`: if the clean one did, kiki brings each edited path back
//!    from the other with `jj restore`.
//! 4. `rebase`: if the thread does not sit on the new base yet, jj moves
//!    the thread's own revisions onto it.
//! 5. `swap`: kiki swaps each file that jj changed into the thread's
//!    folder, and jj's record of the files with it ([`moving`]).
//! 6. `prove`: every saved file is the same, merged by jj, or held in a
//!    conflict that jj recorded ([`prove`]).
//! 7. `drop_copy`: only after the proof passes, the commit for `@` that is
//!    not the working revision goes.
//!
//! Steps 2 to 5 run jj in the copy, never in the thread's own folder. So a
//! program that writes a file while jj works cannot lose bytes: its write
//! lands in a file that kiki swaps out and can still see. The owner chose
//! this "move by swapping" in D-0031, after
//! `journal/investigations/2026/2026-11-30-cascade-probe.md`. When the disk
//! cannot clone a folder, kiki falls back to the book's plan: copy what jj
//! does not save, move in place, and prove. That is less safe, so the
//! first fallback in a repo is a loud event, and `kk repo ls` shows it.
//!
//! Before step 2 begins, a crash undoes the update: it waits again and
//! nothing moved. From step 2 on, kiki only goes forward, as the crash
//! table in `05-cascade.md#when-something-crashes` asks.
//!
//! When an update may start is [`moment`]'s question, and [`due`] starts
//! it: at a hook's batch or `Stop`, in the watcher while the agent is idle
//! or no harness runs, or at `kk sync`. A cut-short update past step 2
//! also waits for such a moment before it goes on. Until files move, an
//! update gives way to a prompt that waited 3 seconds
//! (`05-cascade.md#when-a-prompt-arrives-during-an-update`). A finished update writes a note that
//! says what changed; when the agent is told is the hooks' work
//! ([`crate::thread::hooks`]).
//!
//! [snapshot]: https://docs.jj-vcs.dev/latest/working-copy/
//! [stale]: https://docs.jj-vcs.dev/latest/working-copy/#stale-working-copy

use std::collections::{BTreeMap, BTreeSet};
use std::os::fd::RawFd;
use std::path::{Path, PathBuf};

use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::{Value, json};

use crate::chain;
use crate::failure::Failure;
use crate::operations::locks::{COMMAND_WAIT, Held, Taken};
use crate::operations::{self, Context, Mode, OperationKind, OperationRow, Outcome, Point, Step};
use crate::store::{Event, Store, new_id, record_event};

pub mod due;
pub mod entry;
pub mod moment;
pub mod moving;
pub mod prove;
pub mod save;

pub use entry::Entry;

/// The update operation, for [`crate::operations::kind`].
pub struct Update;

pub static UPDATE: Update = Update;

const STEPS: &[&str] = &[
    "save",
    "prepare",
    "restore",
    "rebase",
    "swap",
    "prove",
    "drop_copy",
];

/// A stop point in the middle of the swap, after the first file moved, so
/// a crash test can check that a second try finishes a half-done swap.
pub const SWAP_HALF: &str = "update.swap:half";

impl OperationKind for Update {
    fn name(&self) -> &'static str {
        "update"
    }

    fn steps(&self) -> &'static [&'static str] {
        STEPS
    }

    /// Once jj starts recording the move, kiki only goes forward.
    fn point(&self) -> Point {
        Point::StepStarted("prepare")
    }

    fn step(&self, name: &str) -> Option<&'static dyn Step> {
        match name {
            "save" => Some(&save::Save),
            "prepare" => Some(&save::Prepare),
            "restore" => Some(&moving::Restore),
            "rebase" => Some(&moving::Rebase),
            "swap" => Some(&moving::Swap),
            "prove" => Some(&prove::Prove),
            "drop_copy" => Some(&prove::DropCopy),
            _ => None,
        }
    }

    fn finish(&self, tx: &Transaction<'_>, op: &OperationRow, now: i64) -> Result<(), Failure> {
        let plan = Plan::of(op)?;
        let proof: Value = tx
            .query_row(
                "SELECT result FROM operation_steps WHERE operation_id = ?1 AND kind = 'prove'",
                [&op.operation_id],
                |row| row.get::<_, Option<String>>(0),
            )
            .map_err(db("read the proof"))?
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or(Value::Null);
        let proven = proof["proven"] == json!(true);
        let state = if proven { "done" } else { "recovery" };
        let how = record_how_files_moved(tx, op, now)?;
        let changed = tx
            .execute(
                "UPDATE base_updates SET state = ?1, saved_commit = ?2, recovery_path = ?3,
                   changed_paths = ?4, conflicts = ?5, skipped_paths = ?6, ended_at = ?7
                 WHERE update_id = ?8 AND state = 'updating'",
                params![
                    state,
                    proof["saved_commit"].as_str(),
                    plan.recovery.to_string_lossy(),
                    proof["changed"].to_string(),
                    proof["conflicts"].to_string(),
                    proof["skipped"].to_string(),
                    now,
                    plan.update_id
                ],
            )
            .map_err(db("record the update"))?;
        if changed == 0 {
            return Ok(());
        }
        // The update changed the folder, so its quiet period starts again
        // from the next look.
        tx.execute(
            "DELETE FROM meta WHERE key = ?1",
            [format!("quiet.{}", op.thread_id)],
        )
        .map_err(db("forget the folder's look"))?;
        // jj moved the thread's revisions whether or not the proof passed,
        // so the thread now sits on the new base either way.
        tx.execute(
            "UPDATE threads SET synced_base = ?1, base_change = ?2 WHERE thread_id = ?3",
            params![plan.to_commit, plan.to_change, op.thread_id],
        )
        .map_err(db("record the new base"))?;
        let event = |kind: &str, level: &str, detail: Value| {
            record_event(
                tx,
                &Event {
                    at: now,
                    repo_id: Some(&op.repo_id),
                    thread_id: Some(&op.thread_id),
                    actor: "kiki",
                    kind,
                    level,
                    detail,
                },
            )
        };
        if proven {
            event(
                "update_done",
                "silent",
                json!({
                    "update_id": plan.update_id,
                    "from": plan.from_commit,
                    "to": plan.to_commit,
                    "changed": proof["changed"],
                    "conflicts": proof["conflicts"],
                    "skipped": proof["skipped"],
                    "mode": how["mode"],
                    "clone_ms": how["clone_ms"],
                }),
            )?;
            // Conflicts are loud: the owner hears of them at once, even if
            // the agent is told only later (`05-cascade.md#conflicts`).
            if proof["conflicts"]
                .as_array()
                .is_some_and(|conflicts| !conflicts.is_empty())
            {
                event(
                    "conflicted",
                    "loud",
                    json!({
                        "update_id": plan.update_id,
                        "to": plan.to_commit,
                        "conflicts": proof["conflicts"],
                        "revisions": proof["conflicted_revisions"],
                    }),
                )?;
            }
            // The recovery copy is kept as long as trash is
            // (`docs/reference/book/13-architecture/schema.md#trash`).
            keep_as_trash(tx, op, &plan, now)?;
            // The note is stored with the update it describes, so a crash
            // cannot leave one without the other (`05-cascade.md#notes`).
            store_note(tx, op, &plan, &proof, now)?;
        } else {
            event(
                "recovery",
                "loud",
                json!({
                    "update_id": plan.update_id,
                    "failures": proof["failures"],
                    "recovery_path": plan.recovery.to_string_lossy(),
                    "mode": how["mode"],
                    "clone_ms": how["clone_ms"],
                }),
            )?;
            crate::note::store(
                tx,
                &op.thread_id,
                "recovery",
                &plan.update_id,
                &recovery_note(&plan, &proof),
                now,
            )?;
        }
        Ok(())
    }

    /// Cut short before anything moved: the update waits again, and the
    /// reason is in the `update_waiting` event.
    fn undone(&self, tx: &Transaction<'_>, op: &OperationRow, now: i64) -> Result<(), Failure> {
        let plan = Plan::of(op)?;
        let newer: bool = tx
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM base_updates
                   WHERE thread_id = ?1 AND state = 'waiting' AND update_id <> ?2)",
                params![op.thread_id, plan.update_id],
                |row| row.get(0),
            )
            .map_err(db("look for a newer update"))?;
        if newer {
            tx.execute(
                "DELETE FROM base_updates WHERE update_id = ?1 AND state = 'updating'",
                [&plan.update_id],
            )
            .map_err(db("drop the cut-short update"))?;
        } else {
            tx.execute(
                "UPDATE base_updates SET state = 'waiting', started_at = NULL
                 WHERE update_id = ?1 AND state = 'updating'",
                [&plan.update_id],
            )
            .map_err(db("put the update back to waiting"))?;
        }
        let error: Option<String> = tx
            .query_row(
                "SELECT error FROM operations WHERE operation_id = ?1",
                [&op.operation_id],
                |row| row.get(0),
            )
            .map_err(db("read why the update stopped"))?;
        record_event(
            tx,
            &Event {
                at: now,
                repo_id: Some(&op.repo_id),
                thread_id: Some(&op.thread_id),
                actor: "kiki",
                kind: "update_waiting",
                level: "silent",
                detail: json!({ "update_id": plan.update_id, "reason": error }),
            },
        )?;
        if plan.recovery.exists() {
            keep_as_trash(tx, op, &plan, now)?;
        }
        Ok(())
    }

    /// An update that has touched no file gives way to a prompt that has
    /// waited 3 seconds for it. The prompt hook wrote its mark in the
    /// session row, and the check happens in the same transaction that
    /// would start moving, so exactly one of the two goes first
    /// (`docs/reference/book/05-cascade.md#when-a-prompt-arrives-during-an-update`).
    fn may_start(
        &self,
        tx: &Transaction<'_>,
        op: &OperationRow,
        step: &str,
        now: i64,
    ) -> Result<Option<String>, Failure> {
        gives_way(tx, &op.operation_id, &op.thread_id, step, now)
    }

    /// The steps after the save change files, so after a crash they wait
    /// for a safe moment, as any update does
    /// (`docs/reference/book/13-architecture/op-log-watcher.md#finishing-interrupted-work`).
    fn holds_back(
        &self,
        cx: &Context<'_>,
        store: &mut Store,
        op: &OperationRow,
    ) -> Result<Option<String>, Failure> {
        match moment::check(cx, store, &op.thread_id, cx.moment())? {
            moment::Verdict::Safe(_) => Ok(None),
            moment::Verdict::Wait(why) => Ok(Some(why)),
        }
    }
}

/// Whether an operation that moves `thread_id`'s files gives way to a
/// prompt before `step`. An update and a fold both use it: the fold moves
/// the parent's files.
pub(crate) fn gives_way(
    tx: &Transaction<'_>,
    operation_id: &str,
    thread_id: &str,
    step: &str,
    now: i64,
) -> Result<Option<String>, Failure> {
    if step != "prepare" {
        return Ok(None);
    }
    let planned: bool = tx
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM operation_steps
               WHERE operation_id = ?1 AND kind = 'prepare' AND state = 'planned')",
            [operation_id],
            |row| row.get(0),
        )
        .map_err(db("read the update's steps"))?;
    if !planned {
        return Ok(None);
    }
    let mark: Option<i64> = tx
        .query_row(
            "SELECT MAX(prompt_waiting) FROM sessions
             WHERE thread_id = ?1 AND state IN ('claimed','running')",
            [thread_id],
            |row| row.get(0),
        )
        .map_err(db("look for a waiting prompt"))?;
    let gives_way = mark.is_some_and(|mark| {
        now - mark >= moment::PROMPT_GIVE_WAY_MS && now - mark < moment::PROMPT_MARK_LASTS_MS
    });
    // A prompt that waited until near its time limit went in while this
    // update held the lock. Its turn has begun, so this update must not
    // move files now either. It waits for the next safe moment.
    let prompt_went_in: bool = tx
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM meta m, operations o, sessions s
               WHERE m.key = ?2 AND o.operation_id = ?1
                 AND CAST(m.value AS INTEGER) >= o.created_at
                 AND s.thread_id = ?3 AND s.state IN ('claimed','running')
                 AND s.turn = 'working')",
            params![operation_id, prompt_in_key(thread_id), thread_id],
            |row| row.get(0),
        )
        .map_err(db("look for a prompt that went in"))?;
    Ok((gives_way || prompt_went_in).then(|| GAVE_WAY.to_string()))
}

/// The words in an update's error when it gave way to a prompt.
/// The meta key that records when a prompt went in near its time limit
/// while the thread lock was still held: milliseconds since 1970.
pub fn prompt_in_key(thread_id: &str) -> String {
    format!("prompt_in.{thread_id}")
}

/// The `meta` key that says how the repo's last update moved files:
/// `swap` or `in_place`. `kk repo ls` reads it.
pub fn moves_key(repo_id: &str) -> String {
    format!("moves.{repo_id}")
}

/// Reads how the `save` step moved files, `swap` or `in_place`, and how
/// long it took to clone the thread's folder. It saves the way in `meta`
/// for `kk repo ls`. The first time a repo falls back to moving in place,
/// it records a loud `updates_in_place` event, because moving in place is
/// less safe and the owner should know (D-0031). Returns
/// `{"mode", "clone_ms"}` for the update's own event.
pub(crate) fn record_how_files_moved(
    tx: &Transaction<'_>,
    op: &OperationRow,
    now: i64,
) -> Result<Value, Failure> {
    let saved: Value = tx
        .query_row(
            "SELECT result FROM operation_steps WHERE operation_id = ?1 AND kind = 'save'",
            [&op.operation_id],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()
        .map_err(db("read the save"))?
        .flatten()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null);
    let Some(mode) = saved["mode"].as_str() else {
        return Ok(json!({ "mode": null, "clone_ms": null }));
    };
    let key = moves_key(&op.repo_id);
    let before: Option<String> = tx
        .query_row("SELECT value FROM meta WHERE key = ?1", [&key], |row| {
            row.get(0)
        })
        .optional()
        .map_err(db("read how the repo moves files"))?;
    tx.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        params![key, mode],
    )
    .map_err(db("save how the repo moves files"))?;
    if mode == "in_place" && before.as_deref() != Some("in_place") {
        record_event(
            tx,
            &Event {
                at: now,
                repo_id: Some(&op.repo_id),
                thread_id: Some(&op.thread_id),
                actor: "kiki",
                kind: "updates_in_place",
                level: "loud",
                detail: json!({
                    "operation_id": op.operation_id,
                    "why": "this disk cannot clone a folder, so updates move files \
                            in the thread's own folder, which is less safe",
                }),
            },
        )?;
    }
    Ok(json!({ "mode": mode, "clone_ms": saved["clone_ms"] }))
}

pub const GAVE_WAY: &str = "a prompt arrived before any file moved, so the update gave way";

/// Makes the recovery folder a `recovery` trash entry, kept for
/// `[cleanup] trash_days`.
fn keep_as_trash(
    tx: &Transaction<'_>,
    op: &OperationRow,
    plan: &Plan,
    now: i64,
) -> Result<(), Failure> {
    keep_folder_as_trash(
        tx,
        &op.repo_id,
        &op.thread_id,
        &plan.recovery,
        plan.trash_days,
        now,
    )
}

/// Makes any recovery folder a `recovery` trash entry, kept for
/// `trash_days`. Doing it twice is harmless.
pub(crate) fn keep_folder_as_trash(
    tx: &Transaction<'_>,
    repo_id: &str,
    thread_id: &str,
    folder: &Path,
    trash_days: u32,
    now: i64,
) -> Result<(), Failure> {
    let path = folder.to_string_lossy();
    tx.execute(
        "INSERT INTO trash (entry_id, repo_id, thread_id, kind, original_path, trash_path,
           state, moved_at, delete_after, created_at)
         VALUES (?1, ?2, ?3, 'recovery', ?4, ?4, 'held', ?5, ?6, ?5)
         ON CONFLICT (trash_path) DO NOTHING",
        params![
            new_id(),
            repo_id,
            thread_id,
            path,
            now,
            now + i64::from(trash_days) * crate::cleanup::trash::DAY_MS
        ],
    )
    .map_err(db("keep the recovery copy"))?;
    Ok(())
}

/// Stores the note that tells the agent what an update changed. An
/// update that changed no file and left no conflict needs none.
fn store_note(
    tx: &Transaction<'_>,
    op: &OperationRow,
    plan: &Plan,
    proof: &Value,
    now: i64,
) -> Result<(), Failure> {
    let list = |key: &str| -> Vec<String> {
        proof[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect()
    };
    let (changed, conflicts, skipped) = (list("changed"), list("conflicts"), list("skipped"));
    if changed.is_empty() && conflicts.is_empty() && skipped.is_empty() {
        return Ok(());
    }
    let base: Option<String> = tx
        .query_row(
            "SELECT p.slug FROM threads t JOIN threads p ON p.thread_id = t.parent_id
             WHERE t.thread_id = ?1",
            [&op.thread_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("read the thread's parent"))?;
    let note_id = new_id();
    let landed = landed_from(tx, &op.thread_id, &plan.from_commit)?;
    let text = note_text(
        &note_id,
        base.as_deref().unwrap_or("trunk"),
        landed.as_ref(),
        plan,
        &changed,
        &conflicts,
        &list("conflicted_revisions"),
        &skipped,
    );
    // A note with conflicts has its own kind, because only such a note may
    // continue a turn at `Stop`, and its reason is the base commit: one
    // note for each base that left conflicts
    // (`docs/reference/book/13-architecture/schema.md#notes`).
    let (kind, cause) = note_reason(plan, !conflicts.is_empty());
    crate::note::store_with_id(tx, &note_id, &op.thread_id, kind, cause, &text, now)?;
    Ok(())
}

/// Work that landed on trunk, which an update moves a thread off.
struct LandedFrom {
    /// The thread whose work it was.
    slug: String,
    /// The trunk commit that holds it.
    commit: String,
}

/// The landing that the thread's old base `from` belongs to, if any. The
/// base is landed work when it is the thread's own landed revision, under
/// newer work, or where the thread sat when its parent landed. The note
/// then names the landed thread, not trunk, as the old base, and says
/// that it landed (`docs/reference/book/07-publishing.md#landing-on-trunk`).
fn landed_from(
    tx: &Transaction<'_>,
    thread_id: &str,
    from: &str,
) -> Result<Option<LandedFrom>, Failure> {
    let own = tx
        .query_row(
            "SELECT t.slug, a.landed_commit FROM arrivals a JOIN threads t USING (thread_id)
             WHERE a.thread_id = ?1 AND a.tip = ?2 AND a.state = 'arrived'
               AND a.landed_commit IS NOT NULL
             ORDER BY a.created_at DESC LIMIT 1",
            params![thread_id, from],
            |row| {
                Ok(LandedFrom {
                    slug: row.get(0)?,
                    commit: row.get(1)?,
                })
            },
        )
        .optional()
        .map_err(db("read the thread's landing"))?;
    if own.is_some() {
        return Ok(own);
    }
    tx.query_row(
        "SELECT json_extract(detail, '$.parent'), json_extract(detail, '$.commit')
         FROM events WHERE thread_id = ?1 AND kind = 'parent_landed'
           AND json_extract(detail, '$.sat_on') = ?2
         ORDER BY seq DESC LIMIT 1",
        params![thread_id, from],
        |row| {
            Ok(LandedFrom {
                slug: row.get(0)?,
                commit: row.get(1)?,
            })
        },
    )
    .optional()
    .map_err(db("read the parent's landing"))
}

/// The kind and reason of an update's note.
fn note_reason(plan: &Plan, conflicted: bool) -> (&'static str, &str) {
    if conflicted {
        ("conflict", plan.to_commit.as_str())
    } else {
        ("update", plan.update_id.as_str())
    }
}

/// The most files a note names before it gives a count, so it stays
/// under both harnesses' limits (`05-cascade.md#notes`).
const NOTE_FILES: usize = 20;

/// A note's text. It states facts instead of giving orders, because a
/// model may distrust text phrased as outside commands
/// (`05-cascade.md#notes`).
#[allow(clippy::too_many_arguments)]
fn note_text(
    note_id: &str,
    base: &str,
    landed: Option<&LandedFrom>,
    plan: &Plan,
    changed: &[String],
    conflicts: &[String],
    revisions: &[String],
    skipped: &[String],
) -> String {
    let id = &note_id[note_id.len().saturating_sub(4)..];
    let names = |paths: &[String]| {
        let mut text = paths
            .iter()
            .take(NOTE_FILES)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        if paths.len() > NOTE_FILES {
            text.push_str(&format!(", and {} more", paths.len() - NOTE_FILES));
        }
        text
    };
    // A rewrite inside the thread's own chain leaves its base where it
    // was, so the note says what did happen.
    let first = if plan.from_commit == plan.to_commit {
        format!(
            "[kiki note {id}] jj rewrote revisions of this thread, and its files were \
             brought up to date. Its base is still {base} {}.",
            chain::short(&plan.to_commit)
        )
    } else {
        let from = landed.map_or(base, |landed| landed.slug.as_str());
        format!(
            "[kiki note {id}] The base of this thread moved from {from} {} to {base} {}.",
            chain::short(&plan.from_commit),
            chain::short(&plan.to_commit)
        )
    };
    let mut lines = vec![first];
    if let Some(landed) = landed {
        lines.push(format!(
            "{} landed on trunk as {}.",
            landed.slug,
            chain::short(&landed.commit)
        ));
    }
    if !changed.is_empty() {
        lines.push(format!("These files changed on disk: {}.", names(changed)));
        lines.push("Copies of them read earlier are out of date.".to_string());
    }
    if !skipped.is_empty() {
        lines.push(format!(
            "jj left these files as this folder had them, because the new base adds a file \
             with the same name that jj does not save here: {}. The next commit may record \
             this folder's version.",
            names(skipped)
        ));
    }
    if conflicts.is_empty() {
        lines.push("Conflicts: none.".to_string());
    } else {
        lines.push(format!("Conflicts: {}.", names(conflicts)));
        for revision in revisions {
            lines.push(format!(
                "Revision {} holds a conflict. Editing the files changes only @; \
                 after the fix, `jj squash --into {}` moves it there.",
                chain::short(revision),
                chain::short(revision)
            ));
        }
    }
    lines.join("\n")
}

/// The note that tells the agent to wait. It states facts, as notes do
/// (`docs/reference/book/05-cascade.md#notes`).
pub(crate) fn recovery_note(plan: &Plan, proof: &Value) -> String {
    let id = &plan.update_id[plan.update_id.len().saturating_sub(4)..];
    let files: Vec<String> = proof["failures"]
        .as_array()
        .map(|list| {
            list.iter()
                .take(20)
                .map(|failure| {
                    format!(
                        "{} ({})",
                        failure["path"].as_str().unwrap_or("?"),
                        failure["why"].as_str().unwrap_or("?")
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    format!(
        "[kiki note {id}] An update of this thread could not prove that every edit was kept: {}.\n\
         Kiki kept copies of the files in {}.\n\
         The owner was notified and chooses what to keep with `kk inbox`. \
         Changes to files in this thread before then may be lost in that choice.",
        files.join(", "),
        plan.recovery.display()
    )
}

/// What every step reads from the operation's plan.
#[derive(Debug, Clone)]
pub struct Plan {
    pub update_id: String,
    /// The thread's folder.
    pub workspace: PathBuf,
    pub workspace_name: String,
    /// The recovery folder, `<state>/recovery/<id>`, one for each try.
    pub recovery: PathBuf,
    /// The base the thread sat on, and the one it moves to.
    pub from_commit: String,
    pub to_commit: String,
    pub to_change: String,
    /// The base's change id when the update began, to find the base again
    /// after a rewrite.
    pub base_change: String,
    pub trash_days: u32,
}

impl Plan {
    pub fn of(op: &OperationRow) -> Result<Plan, Failure> {
        Plan::from_json(&op.plan)
    }

    /// The plan from an update operation's saved JSON, or `None` if it is
    /// not one.
    fn of_value(plan: &Value) -> Option<Plan> {
        Plan::from_json(plan).ok()
    }

    fn from_json(plan: &Value) -> Result<Plan, Failure> {
        let text = |key: &str| -> Result<String, Failure> {
            plan[key].as_str().map(str::to_string).ok_or_else(|| {
                Failure::failed("bad_plan", format!("the update's plan has no {key}"))
            })
        };
        Ok(Plan {
            update_id: text("update_id")?,
            workspace: PathBuf::from(text("workspace")?),
            workspace_name: text("workspace_name")?,
            recovery: PathBuf::from(text("recovery")?),
            from_commit: text("from_commit")?,
            to_commit: text("to_commit")?,
            to_change: text("to_change")?,
            base_change: text("base_change")?,
            trash_days: plan["trash_days"].as_u64().unwrap_or(7) as u32,
        })
    }

    /// The revset for the thread's working revision: `"<name>"@`.
    pub fn at(&self) -> String {
        format!("{}@", chain::quote(&self.workspace_name))
    }

    pub fn files(&self) -> PathBuf {
        self.recovery.join("files")
    }

    pub fn moving(&self) -> PathBuf {
        self.recovery.join("move")
    }
}

/// Runs a jj command that only reads, from the repo's main folder, and
/// without saving any folder's files. Its output, as text.
pub(crate) fn read(cx: &Context<'_>, root: &Path, args: &[&str]) -> Result<String, Failure> {
    // With one newest operation, reading at it gives the same answer, and
    // the jj adapter remembers each answer at an operation for the rest of
    // this run. So a step that asks again before jj writes anything gets
    // the answer without running jj, the way an update reads `@` several
    // times. With several heads, a plain read is left to join them.
    if let crate::catchup::NewestOperation::One(op) = crate::catchup::newest_operation(root) {
        return read_op(cx, root, Some(&op), args);
    }
    let mut all = vec!["--ignore-working-copy"];
    all.extend_from_slice(args);
    cx.outside
        .jj
        .run(root, &all, &[])
        .map(|out| out.stdout_text())
        .map_err(|error| error.into_failure("jj_failed"))
}

/// Like [`read`], but at operation `op` when one is given. A command that
/// only shows things names the operation that catch-up saved. Without
/// one, jj would join several operation heads as it loads the repo, and
/// that join is a write (`02-invariants.md#looking-changes-nothing`).
pub(crate) fn read_op(
    cx: &Context<'_>,
    root: &Path,
    op: Option<&str>,
    args: &[&str],
) -> Result<String, Failure> {
    let Some(op) = op else {
        return read(cx, root, args);
    };
    cx.outside
        .jj
        .read_at(root, op, args)
        .map(|out| out.stdout_text())
        .map_err(|error| error.into_failure("jj_failed"))
}

/// Runs a jj command in `dir` that may save and write files there.
pub(crate) fn write(
    cx: &Context<'_>,
    dir: &Path,
    args: &[&str],
    locks: &[RawFd],
) -> Result<crate::outside::ProgramOutput, Failure> {
    cx.outside
        .jj
        .run(dir, args, locks)
        .map_err(|error| error.into_failure("jj_failed"))
}

/// The commit and change id of one revision, or `None` if `revset` names
/// none. More than one is an error.
pub(crate) fn commit_of(
    cx: &Context<'_>,
    root: &Path,
    revset: &str,
) -> Result<Option<(String, String)>, Failure> {
    commit_at(cx, root, None, revset)
}

/// [`commit_of`] at operation `op`, when one is given.
pub(crate) fn commit_at(
    cx: &Context<'_>,
    root: &Path,
    op: Option<&str>,
    revset: &str,
) -> Result<Option<(String, String)>, Failure> {
    let out = read_op(
        cx,
        root,
        op,
        &[
            "log",
            "--no-graph",
            "-r",
            &format!("present({revset})"),
            "-T",
            r#"commit_id ++ " " ++ change_id ++ "\n""#,
        ],
    )?;
    let found: Vec<(String, String)> = out
        .lines()
        .filter_map(|line| line.split_once(' '))
        .map(|(commit, change)| (commit.to_string(), change.to_string()))
        .collect();
    match found.len() {
        0 => Ok(None),
        1 => Ok(found.into_iter().next()),
        _ => Err(Failure::failed(
            "jj_unexpected",
            format!("{revset} names {} revisions, not one", found.len()),
        )),
    }
}

/// The commits that `revset` names, newest first.
pub(crate) fn commits(cx: &Context<'_>, root: &Path, revset: &str) -> Result<Vec<String>, Failure> {
    commits_at(cx, root, None, revset)
}

/// [`commits`] at operation `op`, when one is given.
pub(crate) fn commits_at(
    cx: &Context<'_>,
    root: &Path,
    op: Option<&str>,
    revset: &str,
) -> Result<Vec<String>, Failure> {
    let out = read_op(
        cx,
        root,
        op,
        &[
            "log",
            "--no-graph",
            "-r",
            revset,
            "-T",
            r#"commit_id ++ "\n""#,
        ],
    )?;
    Ok(out.lines().map(str::to_string).collect())
}

/// Whether `ancestor` is `descendant` or below it.
pub(crate) fn is_ancestor(
    cx: &Context<'_>,
    root: &Path,
    ancestor: &str,
    descendant: &str,
) -> Result<bool, Failure> {
    Ok(!commits(cx, root, &format!("present({ancestor}) & ::{descendant}"))?.is_empty())
}

/// Whether an update takes the thread down onto `to`, a commit below its
/// old base `from`, as when a kept thread's child moves off it onto that
/// thread's own base (`docs/reference/book/03-threads.md#closing-a-thread`).
/// `to` is then below `@` already, yet the thread's own revisions still
/// sit on `from`, so the move is not done.
pub(crate) fn moves_down(
    cx: &Context<'_>,
    root: &Path,
    from: &str,
    to: &str,
    at: &str,
) -> Result<bool, Failure> {
    Ok(from != to && is_ancestor(cx, root, to, from)? && is_ancestor(cx, root, from, at)?)
}

/// Every path that differs between two commits. A renamed file gives both
/// of its paths.
pub(crate) fn diff_paths(
    cx: &Context<'_>,
    root: &Path,
    from: &str,
    to: &str,
) -> Result<BTreeSet<String>, Failure> {
    let out = read(
        cx,
        root,
        &[
            "diff",
            "--from",
            from,
            "--to",
            to,
            "-T",
            r#"source.path() ++ "\x1f" ++ target.path() ++ "\x1e""#,
        ],
    )?;
    Ok(out
        .split(['\u{1e}', '\u{1f}'])
        .filter(|path| !path.is_empty())
        .map(str::to_string)
        .collect())
}

/// Every file in a commit, as jj recorded it.
pub(crate) fn tree(
    cx: &Context<'_>,
    root: &Path,
    commit: &str,
) -> Result<BTreeMap<String, Entry>, Failure> {
    let out = read(
        cx,
        root,
        &[
            "file",
            "list",
            "-r",
            commit,
            "-T",
            r#"path ++ "\x1f" ++ file_type ++ "\x1f" ++ executable ++ "\x1f" ++ normal_value ++ "\x1e""#,
        ],
    )?;
    let mut files = BTreeMap::new();
    for record in out.split('\u{1e}').filter(|record| !record.is_empty()) {
        let fields: Vec<&str> = record.split('\u{1f}').collect();
        let [path, kind, executable, value] = fields[..] else {
            return Err(Failure::outside(
                "jj_unreadable",
                format!("could not read jj's list of files: {record:?}"),
            ));
        };
        files.insert(
            path.to_string(),
            Entry::from_jj(kind, executable == "true", value),
        );
    }
    Ok(files)
}

/// A path as a jj file set that names exactly that one file.
pub(crate) fn fileset(path: &str) -> String {
    format!("root-file:{}", chain::quote(path))
}

/// Starts or restarts a base update of `thread` onto `to` (a revset), and
/// runs it to the end. `kk-test drive update` reaches it in tests with no
/// moment checked, for a target that no waiting update names.
///
/// The caller must not hold the thread's lock. The answer says what
/// happened: `nothing` (the thread already sits on `to`), `done`, or
/// `recovery`.
pub fn run(cx: &Context<'_>, store: &mut Store, word: &str, to: &str) -> Result<Value, Failure> {
    run_checked(
        cx,
        store,
        word,
        Start {
            target: Target::Revset(to),
            recheck: None,
            wait: COMMAND_WAIT,
        },
    )
}

/// A check that runs again once the thread's lock is held: a reason to
/// wait, or `None` to go on.
pub type Recheck<'r> = &'r dyn Fn(&Context<'_>, &mut Store) -> Result<Option<String>, Failure>;

/// Where an update goes.
#[derive(Debug, Clone, Copy)]
pub enum Target<'a> {
    /// Wherever the thread's waiting update goes, read again under the
    /// thread lock. [`due`] uses it.
    Waiting,
    /// This revset, for a test that names its own target.
    Revset(&'a str),
}

/// How to start an update.
pub struct Start<'r> {
    pub target: Target<'r>,
    /// A check that the moment is still safe once the lock is held.
    /// Before the lock, a launch could have claimed the thread, or a
    /// prompt could have come in.
    pub recheck: Option<Recheck<'r>>,
    /// How long to wait for a busy lock. A hook waits only briefly and
    /// leaves the update waiting for the next chance
    /// (`docs/reference/book/13-architecture/harness-adapter.md#hooks-never-block`).
    pub wait: std::time::Duration,
}

/// [`run`], with the options in `start`.
///
/// Everything an update depends on is read again under the thread lock:
/// the thread's base, and for [`Target::Waiting`], jj itself and the
/// waiting row. So two callers that both saw the same waiting update run
/// it once, and the second finds nothing left to do. If the parent went
/// back to the old base in the meantime, catch-up drops the waiting row,
/// and the update does not run
/// (`docs/reference/book/05-cascade.md#waiting-updates-merge`).
pub fn run_checked(
    cx: &Context<'_>,
    store: &mut Store,
    word: &str,
    start: Start<'_>,
) -> Result<Value, Failure> {
    let first = find_thread(store, word)?;
    let depth = operations::depth(store, &first.thread_id)?;
    // A save that found the folder changed before the move began lets go
    // and starts over, a few times
    // (`docs/reference/book/05-cascade.md#locks`).
    for _ in 0..3 {
        let mut held = Held::new(&cx.locks);
        match held.thread(&first.thread_id, depth, start.wait) {
            Ok(()) => {}
            Err(Taken::Busy) => {
                return Err(Failure::new(
                    6,
                    "thread_lock_busy",
                    format!("another kk kept the lock of {} for too long", first.slug),
                ));
            }
            Err(Taken::Failed(failure)) => return Err(failure),
        }
        let nothing = || Ok(json!({ "thread": first.slug, "state": "nothing" }));
        let (to_commit, to_change) = match start.target {
            Target::Waiting => {
                crate::catchup::look_again(cx, store, &first.repo_id)?;
                let Some(to) = waiting_target(store, &first.thread_id)? else {
                    return nothing();
                };
                commit_of(cx, &first.root, &to)?.ok_or_else(|| {
                    Failure::new(4, "no_revision", format!("jj finds no revision {to}"))
                })?
            }
            Target::Revset(revset) => {
                let found = commit_of(cx, &first.root, revset)?.ok_or_else(|| {
                    Failure::new(2, "no_revision", format!("jj finds no revision {revset}"))
                })?;
                let thread = find_thread(store, word)?;
                // A thread in recovery waits for `kk inbox`, even for its
                // own base. A stale folder on its own base still needs one.
                if found.0 == thread.synced_base
                    && !in_recovery(store, &thread.thread_id)?
                    && waiting_target(store, &thread.thread_id)?.as_deref() != Some(&found.0)
                {
                    return nothing();
                }
                found
            }
        };
        let thread = find_thread(store, word)?;
        if matches!(start.target, Target::Waiting)
            && let Some(why) = crate::store::meta(
                store.reader(),
                &crate::catchup::behind::held_key(&thread.thread_id),
            )?
        {
            return Err(Failure::new(
                4,
                "update_waiting",
                format!("the update of {} waits: {why}", thread.slug),
            ));
        }
        if let Some(why) = &thread.diverged {
            return Err(Failure::new(
                4,
                "diverged",
                format!("{} is diverged ({why})", thread.slug),
            )
            .with_next(format!("kk inbox {}", thread.slug)));
        }
        if let Some(recheck) = start.recheck
            && let Some(why) = recheck(cx, store)?
        {
            return Err(Failure::new(
                4,
                "update_waiting",
                format!("the update of {} waits: {why}", thread.slug),
            ));
        }
        let at = format!("{}@", chain::quote(&thread.workspace_name));
        let shape = if is_ancestor(cx, &thread.root, &to_commit, &at)?
            && !moves_down(cx, &thread.root, &thread.synced_base, &to_commit, &at)?
        {
            "rewritten"
        } else {
            "move"
        };
        // A landing saved since the thread was read changes its base. Then
        // the update starts over from the new one.
        let Some(operation_id) = begin(cx, store, &thread, &to_commit, &to_change, shape)? else {
            continue;
        };
        // The repo lock guards only short jj runs, and this update is the
        // caller's own work, so even a hook waits a few seconds for it.
        let steps_wait = start.wait.max(STEPS_WAIT);
        let started = std::time::Instant::now();
        let outcome = loop {
            match operations::drive(cx, store, &operation_id, &mut held, Mode::Live)? {
                Outcome::Busy if started.elapsed() < steps_wait => {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                outcome => break outcome,
            }
        };
        match outcome {
            Outcome::Done => return answer(store, &thread.slug, &operation_id),
            Outcome::Undone => {
                let error = operation_error(store, &operation_id)?;
                if error.contains(CHANGED) {
                    continue;
                }
                return Err(Failure::new(
                    4,
                    "update_waiting",
                    format!("the update of {} waits: {error}", thread.slug),
                ));
            }
            Outcome::Failed(failure) => return Err(failure),
            Outcome::Busy | Outcome::Waiting => {
                return Err(Failure::new(
                    6,
                    "repo_lock_busy",
                    "another kk kept the repo lock for too long; catch-up finishes this update",
                ));
            }
            Outcome::Stuck => {
                return Err(Failure::failed(
                    "update_stuck",
                    format!(
                        "the update of {} is stuck: {}",
                        thread.slug,
                        operation_error(store, &operation_id)?
                    ),
                )
                .with_next(format!("kk inbox {}", thread.slug)));
            }
        }
    }
    Err(Failure::new(
        4,
        "update_waiting",
        format!(
            "the files of {} kept changing, so the update waits",
            first.slug
        ),
    ))
}

/// The commit that the thread's waiting update goes to, if one waits.
fn waiting_target(store: &Store, thread_id: &str) -> Result<Option<String>, Failure> {
    store
        .reader()
        .query_row(
            "SELECT to_commit FROM base_updates WHERE thread_id = ?1 AND state = 'waiting'",
            [thread_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("read the waiting update"))
}

/// The least time an update waits for the repo lock between its steps.
const STEPS_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// The words in a save's failure when the folder changed before the move.
pub(crate) const CHANGED: &str = "changed since the save";

/// A thread, as an update needs it.
struct Thread {
    thread_id: String,
    slug: String,
    repo_id: String,
    root: PathBuf,
    workspace_name: String,
    workspace: PathBuf,
    synced_base: String,
    base_change: String,
    diverged: Option<String>,
}

fn in_recovery(store: &Store, thread_id: &str) -> Result<bool, Failure> {
    store
        .reader()
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM base_updates WHERE thread_id = ?1 AND state = 'recovery')",
            [thread_id],
            |row| row.get(0),
        )
        .map_err(db("read the thread's updates"))
}

fn find_thread(store: &Store, word: &str) -> Result<Thread, Failure> {
    store
        .reader()
        .query_row(
            "SELECT t.thread_id, t.slug, t.repo_id, r.root_path, t.workspace_name,
                    t.workspace_path, t.synced_base, t.base_change, t.diverged
             FROM threads t JOIN repos r USING (repo_id)
             WHERE (t.thread_id = ?1 OR t.slug = ?1)
               AND t.lifecycle IN ('active','proposed')
             ORDER BY t.created_at DESC LIMIT 1",
            [word],
            |row| {
                Ok(Thread {
                    thread_id: row.get(0)?,
                    slug: row.get(1)?,
                    repo_id: row.get(2)?,
                    root: PathBuf::from(row.get::<_, String>(3)?),
                    workspace_name: row.get(4)?,
                    workspace: PathBuf::from(row.get::<_, String>(5)?),
                    synced_base: row.get(6)?,
                    base_change: row.get(7)?,
                    diverged: row.get(8)?,
                })
            },
        )
        .optional()
        .map_err(db("find the thread"))?
        .ok_or_else(|| Failure::new(2, "no_thread", format!("there is no open thread {word}")))
}

/// Saves the waiting update, marks it `updating`, and writes the
/// operation, in one transaction. The thread's lock is held. Returns
/// `None`, saving nothing, if the thread's base is no longer the one that
/// was read, as after a landing was saved.
fn begin(
    cx: &Context<'_>,
    store: &mut Store,
    thread: &Thread,
    to_commit: &str,
    to_change: &str,
    shape: &str,
) -> Result<Option<String>, Failure> {
    let trash_days = crate::config::Config::load()
        .map(|config| config.settings(Some(&thread.root)).cleanup.trash_days)
        .unwrap_or(7);
    let now = cx.now();
    store.write(|tx| {
        let base_now: Option<String> = tx
            .query_row(
                "SELECT synced_base FROM threads WHERE thread_id = ?1",
                [&thread.thread_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(db("read the thread's base again"))?;
        if base_now.as_deref() != Some(thread.synced_base.as_str()) {
            return Ok(None);
        }
        let busy: bool = tx
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM operations WHERE thread_id = ?1
                   AND state IN ('running','undoing','stuck') AND kind <> 'check')",
                [&thread.thread_id],
                |row| row.get(0),
            )
            .map_err(db("look for a running operation"))?;
        if busy {
            return Err(Failure::new(
                4,
                "operation_running",
                format!("another operation on {} has not ended", thread.slug),
            )
            .with_next(format!("kk inbox {}", thread.slug)));
        }
        let open: Option<String> = tx
            .query_row(
                "SELECT state FROM base_updates
                 WHERE thread_id = ?1 AND state IN ('updating','recovery')",
                [&thread.thread_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(db("look for an open update"))?;
        if let Some(state) = open {
            return Err(Failure::new(
                4,
                "update_open",
                format!("{} has an update in {state}", thread.slug),
            )
            .with_next(format!("kk inbox {}", thread.slug)));
        }
        // One waiting row for each thread: a newer base only changes its
        // target (`docs/reference/book/05-cascade.md#waiting-updates-merge`).
        let waiting: Option<String> = tx
            .query_row(
                "SELECT update_id FROM base_updates WHERE thread_id = ?1 AND state = 'waiting'",
                [&thread.thread_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(db("find the waiting update"))?;
        let update_id = match waiting {
            Some(id) => {
                tx.execute(
                    "UPDATE base_updates SET to_commit = ?1, from_commit = ?2, shape = ?3
                     WHERE update_id = ?4",
                    params![to_commit, thread.synced_base, shape, id],
                )
                .map_err(db("aim the waiting update"))?;
                id
            }
            None => {
                let id = new_id();
                tx.execute(
                    "INSERT INTO base_updates (update_id, thread_id, shape, from_commit,
                       to_commit, state, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, 'waiting', ?6)",
                    params![
                        id,
                        thread.thread_id,
                        shape,
                        thread.synced_base,
                        to_commit,
                        now
                    ],
                )
                .map_err(db("save the waiting update"))?;
                id
            }
        };
        tx.execute(
            "UPDATE base_updates SET state = 'updating', started_at = ?1
             WHERE update_id = ?2 AND state = 'waiting'",
            params![now, update_id],
        )
        .map_err(db("start the update"))?;
        // Each try gets its own recovery folder, so a second save never
        // writes over the first.
        let recovery = cx.state_dir.join("recovery").join(new_id());
        let plan = json!({
            "update_id": update_id,
            "workspace": thread.workspace.to_string_lossy(),
            "workspace_name": thread.workspace_name,
            "recovery": recovery.to_string_lossy(),
            "from_commit": thread.synced_base,
            "to_commit": to_commit,
            "to_change": to_change,
            "base_change": thread.base_change,
            "trash_days": trash_days,
        });
        operations::begin(
            tx,
            &UPDATE,
            &thread.repo_id,
            &thread.thread_id,
            "kiki",
            &plan,
            now,
        )
        .map(Some)
    })
}

fn operation_error(store: &Store, operation_id: &str) -> Result<String, Failure> {
    let error: Option<String> = store
        .reader()
        .query_row(
            "SELECT error FROM operations WHERE operation_id = ?1",
            [operation_id],
            |row| row.get(0),
        )
        .map_err(db("read the operation's error"))?;
    Ok(error.unwrap_or_else(|| "an unknown error".to_string()))
}

/// What a finished update did, read back from its row.
pub(crate) fn answer(store: &Store, slug: &str, operation_id: &str) -> Result<Value, Failure> {
    let conn = store.reader();
    let plan: String = conn
        .query_row(
            "SELECT plan FROM operations WHERE operation_id = ?1",
            [operation_id],
            |row| row.get(0),
        )
        .map_err(db("read the update's plan"))?;
    let plan: Value = serde_json::from_str(&plan).unwrap_or(Value::Null);
    let update_id = plan["update_id"].as_str().unwrap_or_default();
    let row = conn
        .query_row(
            "SELECT state, saved_commit, recovery_path, changed_paths, conflicts, skipped_paths
             FROM base_updates WHERE update_id = ?1",
            [update_id],
            |row| {
                let parse = |text: Option<String>| -> Value {
                    text.and_then(|text| serde_json::from_str(&text).ok())
                        .unwrap_or(Value::Null)
                };
                Ok(json!({
                    "thread": slug,
                    "update_id": update_id,
                    "operation_id": operation_id,
                    "state": row.get::<_, String>(0)?,
                    "saved_commit": row.get::<_, Option<String>>(1)?,
                    "recovery_path": row.get::<_, Option<String>>(2)?,
                    "changed": parse(row.get(3)?),
                    "conflicts": parse(row.get(4)?),
                    "skipped": parse(row.get(5)?),
                }))
            },
        )
        .map_err(db("read the update"))?;
    let mut row = row;
    let conflicted = row["conflicts"]
        .as_array()
        .is_some_and(|list| !list.is_empty());
    let (kind, cause) = match Plan::of_value(&plan) {
        Some(plan) => {
            let (kind, cause) = note_reason(&plan, conflicted);
            (kind, cause.to_string())
        }
        None => ("update", update_id.to_string()),
    };
    let note: Option<(String, String)> = conn
        .query_row(
            "SELECT n.note_id, n.text FROM notes n JOIN operations o ON o.thread_id = n.thread_id
             WHERE o.operation_id = ?1 AND n.kind = ?2 AND n.cause = ?3",
            params![operation_id, kind, cause],
            |found| Ok((found.get(0)?, found.get(1)?)),
        )
        .optional()
        .map_err(db("read the update's note"))?;
    row["note"] = match note {
        Some((id, text)) => json!({ "note_id": id, "text": text }),
        None => Value::Null,
    };
    Ok(row)
}

pub(crate) fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}

/// Writes `value` as JSON to `path` whole or not at all: a new file, then a
/// rename over the old one.
pub(crate) fn write_json(path: &Path, value: &Value) -> Result<(), Failure> {
    let next = path.with_extension("json.next");
    std::fs::write(&next, value.to_string())
        .and_then(|()| std::fs::rename(&next, path))
        .map_err(|error| {
            Failure::failed(
                "save_failed",
                format!("could not write {}: {error}", path.display()),
            )
        })
}

/// Reads a JSON file that a step wrote, or `None` if it is not there.
pub(crate) fn read_json(path: &Path) -> Option<Value> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
}
