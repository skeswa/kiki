//! When kiki may change a thread's files: the safe moments. See
//! `docs/reference/book/05-cascade.md#safe-moments` and
//! `docs/reference/book/05-cascade.md#idle-agents`.
//!
//! Like a waiter who clears a table only between courses, kiki moves a
//! thread's files only when nothing it knows of is using them. There are
//! five such moments:
//!
//! | #   | Moment                                   | Who decides                    |
//! | --- | ---------------------------------------- | ------------------------------ |
//! | 1   | Claude Code's `PostToolBatch`            | the hook ([`Moment::Batch`])   |
//! | 2   | `Stop`, the end of a turn                | the hook ([`Moment::Stop`])    |
//! | 3   | The agent is idle                        | this module, from the records  |
//! | 4   | No harness runs                          | this module, from the records  |
//! | 5   | The agent ran `kk sync`                  | `kk sync` ([`Moment::Sync`])   |
//!
//! At moments 1, 2, and 5 the caller has just checked that no background
//! work is known, and the agent has only just changed files, so no quiet
//! period applies. Moments 3 and 4 need the folder to be quiet: unchanged
//! for `[update] quiet_period`.
//!
//! Anything kiki does not know counts as "not safe". An update that waits
//! loses nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};

use crate::config::{Config, TrunkUpdates, Update};
use crate::failure::Failure;
use crate::operations::Context;
use crate::outside::ProcessId;
use crate::outside::processes::Lookup;
use crate::store::{self, Store};

/// A safe moment that a hook or `kk sync` names. Moments 3 and 4 are not
/// here: [`check`] works them out from the records when no moment is
/// given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moment {
    /// 1: after a tool batch in Claude Code's main agent, with no
    /// background task or subagent known.
    Batch,
    /// 2: the turn ended with no background task listed.
    Stop,
    /// 5: the agent ran `kk sync`. [`check`] still makes sure that no
    /// other work of its turn may change files.
    Sync,
    /// The owner ran `kk sync`. That is not moment 5, which only the
    /// thread's own agent can make. The agent must be idle, or no harness
    /// may run (moments 3 and 4). The quiet period does not apply: it
    /// guards against the owner's own edits, and the owner asked.
    OwnerSync,
}

impl Moment {
    pub fn as_str(self) -> &'static str {
        match self {
            Moment::Batch => "batch",
            Moment::Stop => "stop",
            Moment::Sync | Moment::OwnerSync => "sync",
        }
    }
}

/// Whether a thread's files may change now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Yes, at this moment: `batch`, `stop`, `sync`, `idle`, or
    /// `no_harness`.
    Safe(&'static str),
    /// Not now, for this reason.
    Wait(String),
}

/// How long a prompt hook may wait for moving files before it refuses
/// the prompt. Claude Code gives kiki's prompt hook 120 seconds
/// (`docs/reference/book/13-architecture/harness-adapter.md#hooks-never-block`),
/// so the hook answers 10 seconds before that.
pub const PROMPT_REFUSE_AFTER_MS: i64 = 110_000;

/// How old a prompt's mark must be before an update that has touched no
/// file gives way to it (`05-cascade.md#when-a-prompt-arrives-during-an-update`).
pub const PROMPT_GIVE_WAY_MS: i64 = 3_000;

/// A prompt mark older than this belongs to a hook that the harness has
/// killed by now, so it holds nothing back.
pub const PROMPT_MARK_LASTS_MS: i64 = 120_000;

/// The event kiki records once when it sees a turn that some other
/// program's `Stop` hook continued. After it, the session is never taken
/// for idle again (`05-cascade.md#idle-agents`).
pub const CONTINUED_ELSEWHERE: &str = "turn_continued_elsewhere";

/// Decides whether `thread_id`'s files may change now.
///
/// At a batch or `Stop`, the hook has already checked its own moment, so
/// the answer is yes. At the agent's `kk sync`, no other work of its turn
/// may be known or unknown ([`agent_sync`]). Otherwise the thread must be
/// idle (moment 3) or have no harness (moment 4). Its folder must also be
/// quiet, unless the owner asked with `kk sync`.
pub fn check(
    cx: &Context<'_>,
    store: &mut Store,
    thread_id: &str,
    given: Option<Moment>,
) -> Result<Verdict, Failure> {
    let need_quiet = match given {
        Some(moment @ (Moment::Batch | Moment::Stop)) => return Ok(Verdict::Safe(moment.as_str())),
        Some(Moment::Sync) => {
            let runs = runs(store, thread_id)?;
            return Ok(match runs.iter().find(|run| run.state == "running") {
                Some(run) => match agent_sync(cx, store, run)? {
                    Some(why) => Verdict::Wait(why),
                    None => Verdict::Safe("sync"),
                },
                // No harness runs, so whoever ran `kk sync`, it is not
                // inside a turn.
                None => check(cx, store, thread_id, Some(Moment::OwnerSync))?,
            });
        }
        Some(Moment::OwnerSync) => false,
        None => true,
    };
    let Some((workspace, root)) = thread_folders(store, thread_id)? else {
        return Ok(Verdict::Wait("the thread is not open".to_string()));
    };
    assume_subagents_ended(cx, store, thread_id)?;
    let runs = runs(store, thread_id)?;
    if runs
        .iter()
        .any(|run| matches!(run.state.as_str(), "planned" | "claimed"))
    {
        // `kk launch` claims under the thread lock, so a launch and an
        // update cannot overlap (`05-cascade.md#safe-moments`).
        return Ok(Verdict::Wait("a launch of its agent is under way".into()));
    }
    let moment = match runs.iter().find(|run| run.state == "running") {
        Some(run) => {
            if let Some(why) = not_idle(cx, store, run, false)? {
                return Ok(Verdict::Wait(why));
            }
            "idle"
        }
        None => "no_harness",
    };
    if !need_quiet {
        return Ok(Verdict::Safe(match moment {
            "idle" => "sync",
            other => other,
        }));
    }
    let period = settings(&root).quiet_period.as_millis() as i64;
    match quiet(cx, store, thread_id, &workspace, period)? {
        Some(why) => Ok(Verdict::Wait(why)),
        None => Ok(Verdict::Safe(moment)),
    }
}

/// Why `thread_id`'s agent may still be working, or `None` when it is
/// idle or no harness runs. These are the idle rules of moment 3
/// (`05-cascade.md#idle-agents`) without the quiet period: background
/// tasks, subagents, new programs below the harness, and anything kiki
/// cannot tell all count as working.
///
/// Automatic cleanup uses it before it ends a thread's terminals. It
/// already waits an hour after the agent's last hook, far longer than any
/// quiet period, and an edit it did not cover stops it.
pub fn agent_busy(
    cx: &Context<'_>,
    store: &Store,
    thread_id: &str,
) -> Result<Option<String>, Failure> {
    let runs = runs(store, thread_id)?;
    if runs
        .iter()
        .any(|run| matches!(run.state.as_str(), "planned" | "claimed"))
    {
        return Ok(Some("a launch of its agent is under way".into()));
    }
    match runs.iter().find(|run| run.state == "running") {
        Some(run) => not_idle(cx, store, run, false),
        None => Ok(None),
    }
}

/// Whether a wake may end `thread_id`'s harness and resume it: its agent
/// runs and is idle, quiet period included
/// (`13-architecture/harness-adapter.md#the-fallback`). `idle` says what
/// else counts as over: a turn that a usage limit ended, for a handoff,
/// and a `working` mark that only this wake's own route set.
pub fn wake_check(
    cx: &Context<'_>,
    store: &mut Store,
    thread_id: &str,
    idle: crate::thread::restart::Idle,
) -> Result<Verdict, Failure> {
    let after_limit = idle.after_limit;
    let Some((workspace, root)) = thread_folders(store, thread_id)? else {
        return Ok(Verdict::Wait("the thread is not open".to_string()));
    };
    assume_subagents_ended(cx, store, thread_id)?;
    let runs = runs(store, thread_id)?;
    let Some(run) = runs.iter().find(|run| run.state == "running") else {
        return Ok(Verdict::Wait("no harness runs".to_string()));
    };
    if runs.len() > 1 {
        return Ok(Verdict::Wait("a launch of its agent is under way".into()));
    }
    // The wake's own route marked the turn `working`, and no hook came
    // since: for this wake's fallback only, the agent is still idle.
    let mut run = run.clone();
    if idle.woken && run.turn.as_deref() == Some("working") {
        run.turn = Some("finished".to_string());
    }
    if let Some(why) = not_idle(cx, store, &run, after_limit)? {
        return Ok(Verdict::Wait(why));
    }
    let period = settings(&root).quiet_period.as_millis() as i64;
    match quiet(cx, store, thread_id, &workspace, period)? {
        Some(why) => Ok(Verdict::Wait(why)),
        None => Ok(Verdict::Safe("idle")),
    }
}

/// Takes for gone the subagents that have been silent for 30 minutes, when
/// the thread's main agent is at `Stop`, and takes them off the session's
/// count of background work (D-0034). The `Stop` hook does the same when
/// it comes, and this catches the deadline later: catch-up and the
/// watcher, which runs at least every 30 seconds, get here before they
/// decide an update.
fn assume_subagents_ended(
    cx: &Context<'_>,
    store: &mut Store,
    thread_id: &str,
) -> Result<(), Failure> {
    let runs = runs(store, thread_id)?;
    let Some(run) = runs.iter().find(|run| run.state == "running") else {
        return Ok(());
    };
    if run.last_hook.as_deref() != Some("Stop") || !run.background.is_some_and(|count| count > 0) {
        return Ok(());
    }
    let now = cx.now();
    store.write(|tx| {
        let gone = crate::thread::subagents::assume_ended(tx, thread_id, &run.session_id, now)?;
        if gone > 0 {
            tx.execute(
                "UPDATE sessions SET background = MAX(background - ?2, 0) WHERE session_id = ?1",
                params![run.session_id, gone],
            )
            .map_err(db("take gone subagents off the count"))?;
        }
        Ok(())
    })
}

/// The `[update]` settings for a repo. A value with a mistake falls back
/// to its default, which is the careful one, and so does a missing home
/// folder.
pub(crate) fn settings(root: &Path) -> Update {
    Config::read()
        .map(|config| config.settings(Some(root)).update)
        .unwrap_or(Update {
            quiet_period: std::time::Duration::from_secs(2),
            trunk: TrunkUpdates::Idle,
        })
}

/// One launch attempt or live run of a thread's harness.
#[derive(Debug, Clone)]
struct Run {
    session_id: String,
    state: String,
    harness: String,
    turn: Option<String>,
    background: Option<i64>,
    last_hook: Option<String>,
    prompt_waiting: Option<i64>,
    pid: Option<i32>,
}

fn runs(store: &Store, thread_id: &str) -> Result<Vec<Run>, Failure> {
    let mut statement = store
        .reader()
        .prepare(
            "SELECT s.session_id, s.state, t.harness, s.turn, s.background, s.last_hook,
                    s.prompt_waiting, s.pid
             FROM sessions s JOIN threads t USING (thread_id)
             WHERE s.thread_id = ?1 AND s.state IN ('planned','claimed','running')
             ORDER BY s.attempt",
        )
        .map_err(db("read the thread's runs"))?;
    statement
        .query_map([thread_id], |row| {
            Ok(Run {
                session_id: row.get(0)?,
                state: row.get(1)?,
                harness: row.get(2)?,
                turn: row.get(3)?,
                background: row.get(4)?,
                last_hook: row.get(5)?,
                prompt_waiting: row.get(6)?,
                pid: row.get(7)?,
            })
        })
        .map_err(db("read the thread's runs"))?
        .collect::<Result<_, _>>()
        .map_err(db("read the thread's runs"))
}

/// Why a running agent is not idle, or `None` if it is
/// (`05-cascade.md#idle-agents`).
///
/// `after_limit` lets a turn that a usage limit ended count as over: a
/// handoff applies the idle rules with that `StopFailure` in the place of
/// `Stop` (`13-architecture/harness-adapter.md#at-a-usage-limit`).
fn not_idle(
    cx: &Context<'_>,
    store: &Store,
    run: &Run,
    after_limit: bool,
) -> Result<Option<String>, Failure> {
    let limited = after_limit
        && run.last_hook.as_deref() == Some("StopFailure")
        && run.turn.as_deref() == Some("blocked");
    // The last hook was `Stop`, or `SessionStart` with no prompt since.
    // A `SessionStart` after a compaction leaves the turn as it was, so
    // the turn check below catches that one.
    if !limited && !matches!(run.last_hook.as_deref(), Some("Stop" | "SessionStart")) {
        return Ok(Some("its agent is in a turn".to_string()));
    }
    // Kiki records `working` before it continues or wakes a turn, so a
    // last `Stop` alone is not enough.
    if !limited && !matches!(run.turn.as_deref(), Some("idle" | "finished")) {
        return Ok(Some("its agent is in a turn".to_string()));
    }
    if run
        .prompt_waiting
        .is_some_and(|mark| cx.now() - mark < PROMPT_MARK_LASTS_MS)
    {
        return Ok(Some("a prompt is waiting to go in".to_string()));
    }
    if continued_elsewhere(store, &run.session_id)? {
        return Ok(Some(
            "another program continued a turn of this session, so kiki no longer takes it for idle"
                .to_string(),
        ));
    }
    // Claude Code lists background work, and kiki counts subagents. Codex
    // lists nothing, so the process rule below stands in for it.
    match (run.harness.as_str(), run.background) {
        (_, Some(count)) if count > 0 => {
            return Ok(Some(format!(
                "{count} background task{} or subagent{} may still change files",
                plural(count),
                plural(count)
            )));
        }
        ("claude-code", None) => {
            return Ok(Some(
                "background work may still run, and kiki cannot tell".to_string(),
            ));
        }
        _ => {}
    }
    // Before the first prompt the agent has run no tool, so nothing new
    // can run below its harness. After it, a missing process number or a
    // missing list of tool servers means kiki cannot tell, and waits.
    let prompted = run.turn.as_deref() != Some("idle");
    let new = match run.pid {
        Some(pid) => new_processes(cx, store, &run.session_id, pid)?,
        None => None,
    };
    match new {
        Some(new) => {
            if let Some(first) = new.first() {
                return Ok(Some(format!(
                    "its harness runs another program (process {})",
                    first.pid
                )));
            }
        }
        None if prompted => {
            return Ok(Some(
                "kiki cannot tell which programs its harness runs".to_string(),
            ));
        }
        None => {}
    }
    Ok(None)
}

/// Why the agent's own `kk sync` of `thread_id` must wait, if it must.
/// `None` also when no harness runs.
pub fn agent_sync_waits(
    cx: &Context<'_>,
    store: &Store,
    thread_id: &str,
) -> Result<Option<String>, Failure> {
    match runs(store, thread_id)?
        .iter()
        .find(|run| run.state == "running")
    {
        Some(run) => agent_sync(cx, store, run),
        None => Ok(None),
    }
}

/// Why the agent's own `kk sync` is not a safe moment, or `None` if it is
/// (`05-cascade.md#kk-sync-inside-a-turn`). Any work of its turn that may
/// still change files makes it wait: a background task or subagent that
/// is known, or may exist, or a program below the harness that was not
/// there at the first prompt. Anything kiki cannot tell counts as work.
fn agent_sync(cx: &Context<'_>, store: &Store, run: &Run) -> Result<Option<String>, Failure> {
    match (run.harness.as_str(), run.background) {
        (_, Some(count)) if count > 0 => {
            return Ok(Some(
                "a background task or subagent of this turn may still change files; \
                 the update waits for the end of the turn"
                    .to_string(),
            ));
        }
        // Codex lists no background tasks; the process rule stands in.
        ("claude-code", None) => {
            return Ok(Some(
                "background work of this turn may still run, and kiki cannot tell; \
                 the update waits for the end of the turn"
                    .to_string(),
            ));
        }
        _ => {}
    }
    let Some(pid) = run.pid else {
        return Ok(Some(
            "kiki does not know the harness's process, so it cannot tell what else runs; \
             the update waits for the end of the turn"
                .to_string(),
        ));
    };
    Ok(match new_processes(cx, store, &run.session_id, pid)? {
        None => Some(
            "kiki has no list of what the harness ran at its first prompt, so it cannot tell \
             what else runs; the update waits for the end of the turn"
                .to_string(),
        ),
        Some(new) => new.first().map(|other| {
            format!(
                "the harness runs another program (process {}) that may still change files; \
                 the update waits for the end of the turn",
                other.pid
            )
        }),
    })
}

fn plural(count: i64) -> &'static str {
    if count == 1 { "" } else { "s" }
}

/// Whether kiki saw a turn of this session that another program's `Stop`
/// hook continued.
fn continued_elsewhere(store: &Store, session_id: &str) -> Result<bool, Failure> {
    store
        .reader()
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM events WHERE kind = ?1
               AND json_extract(detail, '$.session_id') = ?2)",
            params![CONTINUED_ELSEWHERE, session_id],
            |row| row.get(0),
        )
        .map_err(db("look for a continued turn"))
}

/// The meta key that holds the processes below a harness at the first
/// prompt of a session. Tool servers that were already there do not count
/// as work that may change files (`05-cascade.md#idle-agents`).
fn tools_key(session_id: &str) -> String {
    format!("tools.{session_id}")
}

/// Writes down the processes below the harness, once, at the session's
/// first prompt. A later call keeps the first list.
pub fn note_tool_servers(
    cx: &Context<'_>,
    store: &mut Store,
    session_id: &str,
    harness_pid: i32,
) -> Result<(), Failure> {
    let key = tools_key(session_id);
    if store::meta(store.reader(), &key)?.is_some() {
        return Ok(());
    }
    let below = below_harness(cx, harness_pid);
    let list = serde_json::to_string(&below).unwrap_or_else(|_| "[]".to_string());
    store.write(|tx| {
        tx.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO NOTHING",
            [&key, &list],
        )
        .map_err(db("write down the tool servers"))?;
        Ok(())
    })
}

/// Processes below the harness that appeared since the session's first
/// prompt, apart from kiki's own. `None` when kiki has no list from that
/// prompt: none came yet, or its hook failed before writing one. Each
/// caller decides what that means, and after a prompt it means "cannot
/// tell".
pub fn new_processes(
    cx: &Context<'_>,
    store: &Store,
    session_id: &str,
    harness_pid: i32,
) -> Result<Option<Vec<ProcessId>>, Failure> {
    let Some(text) = store::meta(store.reader(), &tools_key(session_id))? else {
        return Ok(None);
    };
    let Ok(known) = serde_json::from_str::<Vec<ProcessId>>(&text) else {
        return Ok(None);
    };
    Ok(Some(
        below_harness(cx, harness_pid)
            .into_iter()
            .filter(|process| !known.contains(process))
            .collect(),
    ))
}

/// Every process below `harness_pid`, leaving out kiki's own programs and
/// everything they started: hooks such as `kk hook wait`, a `kk sync` that
/// an agent runs, and the jj that kiki runs. The shells that run this very
/// program are kiki's too, so its own ancestors are left out as well.
fn below_harness(cx: &Context<'_>, harness_pid: i32) -> Vec<ProcessId> {
    let processes = &cx.outside.processes;
    let mut parent_of: BTreeMap<i32, Vec<ProcessId>> = BTreeMap::new();
    for pid in processes.all_pids() {
        if let Lookup::Found(info) = processes.lookup(pid)
            && info.parent != pid
        {
            parent_of.entry(info.parent).or_default().push(info.id);
        }
    }
    let me = std::process::id() as i32;
    let mine: BTreeSet<i32> = processes
        .ancestors(me)
        .into_iter()
        .map(|info| info.id.pid)
        .chain([me])
        .collect();
    let program = std::env::current_exe()
        .ok()
        .map(|path| path.to_string_lossy().into_owned());
    let is_kiki = |pid: i32| {
        if mine.contains(&pid) {
            return true;
        }
        let Some(args) = processes.args(pid) else {
            return false;
        };
        let named_kk = args.first().is_some_and(|first| {
            Path::new(first)
                .file_name()
                .is_some_and(|name| name == "kk" || name == "kk-test")
        });
        named_kk
            || program
                .as_ref()
                .is_some_and(|program| args.iter().any(|arg| arg.contains(program.as_str())))
    };
    let mut found = Vec::new();
    let mut queue = vec![harness_pid];
    while let Some(next) = queue.pop() {
        for child in parent_of.get(&next).cloned().unwrap_or_default() {
            if is_kiki(child.pid) {
                continue;
            }
            found.push(child);
            queue.push(child.pid);
        }
    }
    found.sort_by_key(|process| process.pid);
    found
}

/// The meta key that remembers how a thread's folder looked and since
/// when. Like a guard who notes the time whenever a room changes, kiki
/// counts the folder as quiet once it has looked the same for the whole
/// quiet period.
///
/// This uses kiki's clock, not the files' own times, so a test can move
/// time instead of sleeping. The cost: the first look at a folder always
/// waits one quiet period, because kiki cannot know how long it was
/// unchanged before.
fn quiet_key(thread_id: &str) -> String {
    format!("quiet.{thread_id}")
}

/// Why the folder is not quiet yet, or `None` if it is.
fn quiet(
    cx: &Context<'_>,
    store: &mut Store,
    thread_id: &str,
    workspace: &Path,
    period: i64,
) -> Result<Option<String>, Failure> {
    let print = fingerprint(workspace);
    let key = quiet_key(thread_id);
    let now = cx.now();
    let saved: Option<Value> =
        store::meta(store.reader(), &key)?.and_then(|text| serde_json::from_str(&text).ok());
    if let Some(saved) = &saved
        && saved["print"] == json!(print)
    {
        let since = saved["since"].as_i64().unwrap_or(now);
        if now - since >= period {
            return Ok(None);
        }
        return Ok(Some(format!(
            "its files changed less than {} ms ago",
            period
        )));
    }
    let value = json!({ "print": print, "since": now, "until": now + period });
    store.write(|tx| store::set_meta(tx, &key, &value.to_string()))?;
    if period <= 0 {
        return Ok(None);
    }
    Ok(Some(format!("its files changed less than {period} ms ago")))
}

/// Forgets how a thread's folder looked, after an update changed it.
pub fn forget_quiet(store: &mut Store, thread_id: &str) -> Result<(), Failure> {
    store.write(|tx| {
        tx.execute("DELETE FROM meta WHERE key = ?1", [quiet_key(thread_id)])
            .map_err(db("forget the folder's look"))?;
        Ok(())
    })
}

/// The soonest time after `now` when a waiting folder's quiet period ends.
/// The watcher sets its timer by it, so an idle update is not left for
/// its 30-second timer.
pub fn next_quiet_end(conn: &rusqlite::Connection, now: i64) -> Result<Option<i64>, Failure> {
    conn.query_row(
        "SELECT MIN(CAST(json_extract(value, '$.until') AS INTEGER)) FROM meta
         WHERE key LIKE 'quiet.%' AND CAST(json_extract(value, '$.until') AS INTEGER) > ?1",
        [now],
        |row| row.get(0),
    )
    .map_err(db("read the quiet periods"))
}

/// A short summary of every file in the folder: its path, kind, size,
/// change time, and mode. jj's and Git's own records at the top are left
/// out, because jj writes them when it only reads the folder.
pub(crate) fn fingerprint(dir: &Path) -> String {
    let mut hash = Sha1::new();
    let mut folders = vec![dir.to_path_buf()];
    let mut lines = Vec::new();
    while let Some(folder) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            lines.push(format!("unreadable {}", folder.display()));
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if folder == dir && (name == ".jj" || name == ".git") {
                continue;
            }
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                folders.push(path.clone());
            }
            lines.push(format!(
                "{}\0{}\0{}\0{}\0{}",
                path.display(),
                meta.len(),
                meta.mtime(),
                meta.mtime_nsec(),
                meta.mode()
            ));
        }
    }
    lines.sort();
    for line in &lines {
        hash.update(line.as_bytes());
        hash.update(b"\n");
    }
    hash.finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The thread's folder and its repo's main folder, if it is open.
fn thread_folders(
    store: &Store,
    thread_id: &str,
) -> Result<Option<(std::path::PathBuf, std::path::PathBuf)>, Failure> {
    store
        .reader()
        .query_row(
            "SELECT t.workspace_path, r.root_path FROM threads t JOIN repos r USING (repo_id)
             WHERE t.thread_id = ?1 AND t.lifecycle IN ('active','proposed')",
            [thread_id],
            |row| {
                Ok((
                    std::path::PathBuf::from(row.get::<_, String>(0)?),
                    std::path::PathBuf::from(row.get::<_, String>(1)?),
                ))
            },
        )
        .optional()
        .map_err(db("read the thread's folder"))
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
