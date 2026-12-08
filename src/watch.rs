//! The watcher, `kk watch`: a background loop that runs catch-up when
//! something changes, so kiki notices things while nobody runs a command.
//! It also sends notifications. See
//! `docs/reference/book/13-architecture/op-log-watcher.md#the-watcher` and
//! `docs/reference/book/12-observability.md#notifications`.
//!
//! The watcher only makes kiki prompt. It holds no state of its own: what
//! it writes in the `meta` table is only for `kk watch --status`, and the
//! repair checks it saves are only a report for `kk ls`. Killing
//! it at any moment loses nothing but speed, because every command and
//! hook catches up too (`docs/reference/book/02-invariants.md`).
//!
//! The loop, like a night guard on rounds:
//!
//! 1. Take `locks/watch.lock`, so there is one watcher per user.
//! 2. Catch up once at the start, then sleep.
//! 3. Wake for a hint ([`crate::outside::hints`]). A hint is a change in a
//!    repo's jj operation heads or in the database, a harness that ended,
//!    or a Rex event. A timer also wakes it, never more than 30 seconds on.
//! 4. Wait 250 ms for a burst of hints to end, then catch up once and send
//!    notifications. At the start, on the timer, and after a Rex event,
//!    also run the deep repair checks and save what they find
//!    ([`crate::thread::repair::findings`]).
//!
//! Every wait reads the [`crate::outside::Clock`], so tests move time
//! instead of sleeping.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use rusqlite::{Connection, params};
use serde_json::{Value, json};

use crate::catchup::{self, Scope};
use crate::config::{Config, Level, Notifications, Provider};
use crate::failure::Failure;
use crate::operations::Context;
use crate::operations::locks::Taken;
use crate::outside::clock::local_clock_text;
use crate::outside::hints::{Hint, Hints, Poker, Watches};
use crate::outside::processes::{Signal, Signalled};
use crate::outside::{
    CommandNotifier, Liveness, Notification, Notifier, NotifyLevel, Outside, ProcessId, Rex,
    RexError,
};
use crate::store::{self, SCHEMA_VERSION, SavedEvent, Store};
use crate::thread::repair::findings;
use crate::thread::rex_server;

/// How long the watcher waits for a burst of hints to end.
pub const BURST_MS: i64 = 250;

/// A burst that never ends still gets a catch-up this often. Without a
/// limit, an agent that runs a hook every 100 ms would keep the watcher
/// waiting forever.
pub const LONGEST_BURST_MS: i64 = 1_000;

/// The longest sleep: the timer is never further away than this.
pub const LONGEST_SLEEP_MS: i64 = 30_000;

/// How long a new watcher tries for the lock before it decides another one
/// runs. A command that checks whether a watcher runs holds the lock for
/// an instant, so one try is not enough.
pub const LOCK_WAIT_MS: i64 = 1_000;

/// After a database wake-up that showed no change, how long to keep
/// looking, and how often. These are real time, not the clock's: they
/// only cover the moment between another program's write and the moment
/// it can be read.
const DATABASE_RECHECK_FOR: Duration = Duration::from_millis(500);
const DATABASE_RECHECK_EVERY: Duration = Duration::from_millis(10);

// The watcher's lines in the `meta` table.
const PID: &str = "watch.pid";
const START_TIME: &str = "watch.start_time";
const STARTED_AT: &str = "watch.started_at";
const LAST: &str = "watch.last";
const ENDED: &str = "watch.ended";

/// How `kk watch` ended.
#[derive(Debug)]
pub enum Ran {
    /// Another watcher holds the lock. Its process, if known.
    AlreadyRunning(Option<i32>),
    /// The watcher ended by itself, for this reason.
    Ended(String),
}

/// What `kk watch --status` reports.
#[derive(Debug, Clone)]
pub struct Status {
    pub running: bool,
    pub pid: Option<i32>,
    /// When it started, in milliseconds since 1970.
    pub since: Option<i64>,
    /// What the last catch-up of a watcher did: `pid`, `at`, `woke_by`,
    /// `warnings`, `problem`, `notified`, and `catch_ups`.
    pub last: Value,
    /// Why the last watcher ended by itself, if it did.
    pub ended: Value,
}

/// Starts the watcher if nobody holds its lock. This is the last step of
/// catch-up for a command or a hook.
///
/// Testing the lock holds it for an instant, which is why a new watcher
/// tries for [`LOCK_WAIT_MS`]. A failure here is only lost speed, so it is
/// not reported.
pub fn start_if_missing(cx: &Context<'_>) -> Option<ProcessId> {
    match cx.locks.take(&cx.locks.watch_path(), Duration::ZERO) {
        Ok(file) => {
            drop(file);
            cx.outside.watcher.start().ok().flatten()
        }
        Err(_) => None,
    }
}

/// Whether some program holds the watcher's lock.
pub fn is_running(cx: &Context<'_>) -> bool {
    matches!(
        cx.locks.take(&cx.locks.watch_path(), Duration::ZERO),
        Err(Taken::Busy)
    )
}

/// Reads what `kk watch --status` prints.
pub fn status(cx: &Context<'_>, conn: &Connection) -> Result<Status, Failure> {
    let running = is_running(cx);
    let number = |key: &str| -> Result<Option<i64>, Failure> {
        Ok(store::meta(conn, key)?.and_then(|text| text.parse().ok()))
    };
    let parsed = |key: &str| -> Result<Value, Failure> {
        Ok(store::meta(conn, key)?
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or(Value::Null))
    };
    // The saved process is the running watcher only if that process still
    // runs. A new watcher may hold the lock a moment before it saves its
    // own number.
    let process = match (number(PID)?, number(START_TIME)?) {
        (Some(pid), Some(start_time)) => Some(ProcessId {
            pid: pid as i32,
            start_time,
        }),
        _ => None,
    };
    let current = running
        && process
            .is_some_and(|process| cx.outside.processes.liveness(process) == Liveness::Running);
    Ok(Status {
        running,
        pid: current.then(|| process.map(|p| p.pid)).flatten(),
        since: if current { number(STARTED_AT)? } else { None },
        last: parsed(LAST)?,
        ended: if running { Value::Null } else { parsed(ENDED)? },
    })
}

/// `kk watch --stop`: ends the running watcher. Returns its process, or
/// `None` if none was running.
///
/// It checks the process's start time before it sends the signal, so a
/// process number that the system gave to a new program is left alone.
pub fn stop(cx: &Context<'_>, conn: &Connection) -> Result<Option<i32>, Failure> {
    let found = status(cx, conn)?;
    if !found.running {
        return Ok(None);
    }
    let (Some(pid), Some(start_time)) = (
        found.pid,
        store::meta(conn, START_TIME)?.and_then(|text| text.parse().ok()),
    ) else {
        return Err(Failure::failed(
            "watcher_unknown",
            "a watcher holds its lock, but kiki cannot tell which process it is; try again",
        ));
    };
    let process = ProcessId { pid, start_time };
    match cx.outside.processes.signal(process, Signal::Terminate) {
        Signalled::Sent | Signalled::AlreadyGone => {}
        Signalled::NotSure => {
            return Err(Failure::failed(
                "watcher_unknown",
                format!(
                    "kiki could not confirm that process {pid} is the watcher, so it sent nothing"
                ),
            ));
        }
    }
    // Wait for the lock to come free, so the next command can start a new
    // watcher at once. The system frees it as the process ends.
    for _ in 0..1_000 {
        if !is_running(cx) {
            return Ok(Some(pid));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Err(Failure::failed(
        "watcher_still_running",
        format!("the watcher, process {pid}, did not end within 5 seconds"),
    ))
}

/// `kk watch`: runs the watcher in this process until something ends it.
pub fn run(outside: &Outside, state_dir: PathBuf) -> Result<Ran, Failure> {
    let cx = Context::new(outside, state_dir.clone());
    let Some(lock) = take_lock(&cx)? else {
        let pid = Store::open(&state_dir, outside.stops.as_ref())
            .ok()
            .and_then(|store| status(&cx, store.reader()).ok())
            .and_then(|found| found.pid);
        return Ok(Ran::AlreadyRunning(pid));
    };
    let mut store = Store::open(&state_dir, outside.stops.as_ref())?;
    let me = outside.processes.this_process();
    let started_at = cx.now();
    store.write(|tx| {
        store::set_meta(tx, PID, &std::process::id().to_string())?;
        store::set_meta(
            tx,
            START_TIME,
            &me.map_or(String::new(), |me| me.start_time.to_string()),
        )?;
        store::set_meta(tx, STARTED_AT, &started_at.to_string())
    })?;

    let hints = Hints::new().map_err(|error| {
        Failure::failed(
            "watcher",
            format!("could not set up the watcher's wake-ups: {error}"),
        )
    })?;
    let poker = hints.poker();
    let socket = rex_server::spec(&state_dir).socket;
    let quit = AtomicBool::new(false);
    let refused = AtomicBool::new(false);
    let data_version = store.data_version()?;
    let mut watcher = Watcher {
        cx: &cx,
        store,
        hints,
        data_version,
        notified_up_to: 0,
        catch_ups: 0,
        program: Program::now(),
        state_dir,
        refused: &refused,
    };
    let ran = std::thread::scope(|scope| {
        scope.spawn(|| listen_to_rex(outside.rex.as_ref(), &socket, &poker, &quit, &refused));
        let ran = watcher.run();
        quit.store(true, Ordering::Relaxed);
        ran
    });
    outside.clock.waiting("", None);
    if let Ok(Ran::Ended(reason)) = &ran {
        watcher.record_end(reason);
    }
    drop(lock);
    ran
}

/// Takes the watcher's lock, trying for [`LOCK_WAIT_MS`] by the clock.
/// Returns `None` if another watcher holds it.
fn take_lock(cx: &Context<'_>) -> Result<Option<File>, Failure> {
    let path = cx.locks.watch_path();
    let clock = &cx.outside.clock;
    let deadline = cx.now() + LOCK_WAIT_MS;
    let mut said = false;
    let pause = clock
        .recheck_every()
        .map_or(Duration::from_millis(5), |every| {
            every.min(Duration::from_millis(5))
        });
    loop {
        match cx.locks.take(&path, Duration::ZERO) {
            Ok(file) => {
                if said {
                    clock.waiting("watch.lock", None);
                }
                return Ok(Some(file));
            }
            Err(Taken::Failed(failure)) => return Err(failure),
            Err(Taken::Busy) => {}
        }
        if cx.now() >= deadline {
            clock.waiting("watch.lock", None);
            return Ok(None);
        }
        if !said {
            clock.waiting("watch.lock", Some(deadline));
            said = true;
        }
        std::thread::sleep(pause);
    }
}

/// Keeps one connection to the dedicated Rex server, and pokes the watcher
/// for each event. The watcher never starts the server: with no server,
/// this only looks for its socket now and then.
///
/// Rex loses events while nobody is connected, so a new connection pokes
/// once too.
fn listen_to_rex(
    rex: &dyn Rex,
    socket: &Path,
    poker: &Poker,
    quit: &AtomicBool,
    refused: &AtomicBool,
) {
    // Real pauses, not the clock's: they only set how soon a new server is
    // found, and a Rex event is only one of the watcher's hints.
    let retry = Duration::from_millis(500);
    let pause = |quit: &AtomicBool| {
        for _ in 0..10 {
            if quit.load(Ordering::Relaxed) {
                return;
            }
            std::thread::sleep(retry / 10);
        }
    };
    while !quit.load(Ordering::Relaxed) {
        if !socket.exists() {
            pause(quit);
            continue;
        }
        let mut connection = match rex.connect(socket, Duration::from_secs(1)) {
            Ok(connection) => connection,
            Err(RexError::NoServer(error))
                if error.kind() == std::io::ErrorKind::PermissionDenied =>
            {
                refused.store(true, Ordering::Relaxed);
                poker.poke();
                return;
            }
            Err(_) => {
                pause(quit);
                continue;
            }
        };
        let asked = connection.call(
            "session.bootstrap",
            json!({"event_scope": "all", "attach_session_ids": []}),
        );
        if asked.is_err() {
            pause(quit);
            continue;
        }
        poker.poke();
        while !quit.load(Ordering::Relaxed) {
            match connection.next_event(Duration::from_millis(100)) {
                Ok(Some(_)) => poker.poke(),
                Ok(None) => {}
                Err(_) => break,
            }
        }
    }
}

/// The program file that this watcher runs, as it was when it started. If
/// the file changes, an upgrade happened, and the watcher ends so the next
/// command starts the new one.
#[derive(Debug, PartialEq, Eq)]
struct Program {
    path: Option<PathBuf>,
    fingerprint: Option<(u64, u64, i64, u64)>,
}

impl Program {
    fn now() -> Program {
        let path = std::env::current_exe().ok();
        let fingerprint = path.as_deref().and_then(fingerprint);
        Program { path, fingerprint }
    }

    fn changed(&self) -> bool {
        match &self.path {
            Some(path) => fingerprint(path) != self.fingerprint,
            None => false,
        }
    }
}

/// The file's device, inode, change time, and size. A new copy put in its
/// place differs in at least one.
fn fingerprint(path: &Path) -> Option<(u64, u64, i64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::metadata(path).ok()?;
    Some((
        meta.dev(),
        meta.ino(),
        meta.mtime_nsec() + meta.mtime() * 1_000_000_000,
        meta.size(),
    ))
}

struct Watcher<'a> {
    cx: &'a Context<'a>,
    store: Store,
    hints: Hints,
    /// The database's data version at the last look. It changes only
    /// when another program saves something.
    data_version: i64,
    /// Every event up to here has been handled. Only a shortcut: a new
    /// watcher starts at 0 and finds the unsent ones by `notified_at`.
    notified_up_to: i64,
    catch_ups: i64,
    program: Program,
    state_dir: PathBuf,
    refused: &'a AtomicBool,
}

impl Watcher<'_> {
    fn run(&mut self) -> Result<Ran, Failure> {
        let clock = &self.cx.outside.clock;
        let mut woke: Vec<&'static str> = vec!["start"];
        let mut due = Some(self.cx.now());
        let mut first_hint: Option<i64> = None;
        let mut timer = self.cx.now() + LONGEST_SLEEP_MS;
        let mut told: Option<(&'static str, i64)> = None;
        // Until when to look at the database's version again, in real time.
        let mut db_recheck: Option<std::time::Instant> = None;
        loop {
            if let Some(reason) = self.should_end() {
                return Ok(Ran::Ended(reason));
            }
            let now = self.cx.now();
            if now >= timer && due.is_none() {
                woke.push("timer");
                due = Some(now);
            }
            if due.is_some_and(|due| now >= due) {
                if let Some(reason) = self.catch_up(&woke)? {
                    return Ok(Ran::Ended(reason));
                }
                woke.clear();
                due = None;
                first_hint = None;
                timer = self.next_due()?;
                continue;
            }

            let (why, until) = match due {
                Some(due) => ("burst", due),
                None => ("idle", timer),
            };
            if told != Some((why, until)) {
                clock.waiting(why, Some(until));
                told = Some((why, until));
            }
            let left = Duration::from_millis((until - now).max(0) as u64);
            let mut sleep = clock.recheck_every().map_or(left, |every| every.min(left));
            if db_recheck.is_some() {
                sleep = sleep.min(DATABASE_RECHECK_EVERY);
            }
            let mut hints = self.hints.wait(sleep);
            if db_recheck.is_some_and(|until| std::time::Instant::now() < until) {
                hints.push(Hint::Database);
            } else {
                db_recheck = None;
            }
            for hint in hints {
                if hint == Hint::Database {
                    // Most database wake-ups are the watcher's own writes,
                    // which leave the data version alone. Another
                    // program's write can also wake it a moment before
                    // its change is readable, so an unchanged version is
                    // checked again for a short while.
                    let version = self.store.data_version()?;
                    if version == self.data_version {
                        db_recheck.get_or_insert_with(|| {
                            std::time::Instant::now() + DATABASE_RECHECK_FOR
                        });
                        continue;
                    }
                    self.data_version = version;
                    db_recheck = None;
                }
                if !woke.contains(&hint.as_str()) {
                    woke.push(hint.as_str());
                }
                let now = self.cx.now();
                // A burst whose time is up is not stretched: the catch-up
                // that comes next sees this change too.
                if due.is_some_and(|due| now >= due) {
                    continue;
                }
                let first = *first_hint.get_or_insert(now);
                due = Some((now + BURST_MS).min(first + LONGEST_BURST_MS));
            }
        }
    }

    /// Why the watcher must end now, if it must.
    fn should_end(&self) -> Option<String> {
        if self.program.changed() {
            return Some("the kk program file changed".to_string());
        }
        if !self.state_dir.join("state.db").exists() {
            return Some("the state database is gone".to_string());
        }
        if self.refused.load(Ordering::Relaxed) {
            return Some("the system refused it permission to reach Rex".to_string());
        }
        None
    }

    /// Runs one catch-up, sends notifications, and saves what happened for
    /// `kk watch --status`. Returns a reason to end, if one came up.
    fn catch_up(&mut self, woke: &[&str]) -> Result<Option<String>, Failure> {
        let found = self.store.schema_version()?;
        if found != SCHEMA_VERSION {
            return Ok(Some(format!(
                "the database is at schema version {found}, and this watcher knows version {SCHEMA_VERSION}"
            )));
        }
        // Look at what to watch before catching up, not after. A change
        // made while catch-up runs then still wakes the watcher, instead of
        // falling between its look and its sleep.
        self.data_version = self.store.data_version()?;
        let watches = self.watches()?;
        self.hints.watch(&watches);

        let mut warnings = Vec::new();
        let mut problem = None;
        let mut notified = 0;
        // A broken settings file stops the watcher's work until it is
        // fixed (`docs/reference/book/11-configuration.md#where-settings-live`).
        match Config::load() {
            Err(failure) => problem = Some(failure.message),
            Ok(config) => {
                let settings = config.settings(None);
                match catchup::catch_up(self.cx, &mut self.store, &Scope::Watcher) {
                    Ok(report) => warnings = report.warnings,
                    Err(failure) => {
                        if let Some(reason) = ending(&failure) {
                            return Ok(Some(reason));
                        }
                        problem = Some(failure.message);
                    }
                }
                // The deep repair checks ask jj and Rex, so they run only
                // at the start, on the timer, and after a Rex event, not
                // after every hint. `kk ls` reads what they save (D-0037).
                if woke
                    .iter()
                    .any(|hint| matches!(*hint, "start" | "timer" | "rex"))
                    && let Err(failure) = findings::check_and_save(self.cx, &mut self.store)
                {
                    if let Some(reason) = ending(&failure) {
                        return Ok(Some(reason));
                    }
                    problem.get_or_insert(failure.message);
                }
                match self.notify(&settings.notifications, &mut warnings) {
                    Ok(count) => notified = count,
                    Err(failure) => {
                        if let Some(reason) = ending(&failure) {
                            return Ok(Some(reason));
                        }
                        problem.get_or_insert(failure.message);
                    }
                }
            }
        }
        self.catch_ups += 1;
        let last = json!({
            "pid": std::process::id(),
            "at": self.cx.now(),
            "woke_by": woke,
            "warnings": warnings,
            "problem": problem,
            "notified": notified,
            "catch_ups": self.catch_ups,
        });
        if let Err(failure) = self
            .store
            .write(|tx| store::set_meta(tx, LAST, &last.to_string()))
            && let Some(reason) = ending(&failure)
        {
            return Ok(Some(reason));
        }
        // Catch-up may have found new repos or processes.
        let watches = self.watches()?;
        self.hints.watch(&watches);
        Ok(None)
    }

    /// When the timer must next ring: in 30 seconds, or sooner if a launch
    /// attempt reaches its deadline first, or a folder that waits for an
    /// update becomes quiet.
    fn next_due(&self) -> Result<i64, Failure> {
        let now = self.cx.now();
        let launch: Option<i64> = self
            .store
            .reader()
            .query_row(
                "SELECT MIN(deadline) FROM sessions WHERE state = 'planned'",
                [],
                |row| row.get(0),
            )
            .map_err(db("read the next deadline"))?;
        let quiet = crate::update::moment::next_quiet_end(self.store.reader(), now)?;
        let deadline = match (launch, quiet) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let longest = now + LONGEST_SLEEP_MS;
        Ok(deadline.map_or(longest, |deadline| deadline.clamp(now + BURST_MS, longest)))
    }

    /// What to watch: each repo's operation heads, the database, and the
    /// processes of live harnesses and the Rex server.
    fn watches(&self) -> Result<Watches, Failure> {
        let conn = self.store.reader();
        let op_heads = catchup::repos_with(conn)?
            .into_iter()
            .map(|repo| repo.op_heads_path)
            .collect();
        let mut statement = conn
            .prepare(
                "SELECT pid FROM sessions WHERE state IN ('claimed','running') AND pid IS NOT NULL
                 UNION SELECT pid FROM rex_server
                 WHERE state IN ('starting','running') AND pid IS NOT NULL",
            )
            .map_err(db("list the processes to watch"))?;
        let processes = statement
            .query_map([], |row| row.get::<_, i32>(0))
            .map_err(db("list the processes to watch"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db("list the processes to watch"))?;
        Ok(Watches {
            op_heads,
            database: vec![
                self.state_dir.clone(),
                self.state_dir.join("state.db"),
                self.state_dir.join("state.db-wal"),
            ],
            processes,
        })
    }

    /// Sends a notification for each event not yet handled, and marks each
    /// one after sending it. A crash in between can repeat one, but never
    /// drops one. A failed notification is lost alone; its event stays.
    fn notify(
        &mut self,
        settings: &Notifications,
        warnings: &mut Vec<String>,
    ) -> Result<usize, Failure> {
        let kinds = json!(settings.levels.keys().collect::<Vec<_>>()).to_string();
        let pending: Vec<(SavedEvent, Option<String>, Option<String>)> = {
            let mut statement = self
                .store
                .reader()
                .prepare(&format!(
                    "SELECT {}, t.slug, r.root_path FROM events e
                     LEFT JOIN threads t ON t.thread_id = e.thread_id
                     LEFT JOIN repos r ON r.repo_id = e.repo_id
                     WHERE e.seq > ?1 AND e.notified_at IS NULL
                       AND (e.level != 'silent' OR e.kind IN (SELECT value FROM json_each(?2)))
                     ORDER BY e.seq",
                    SavedEvent::COLUMNS
                ))
                .map_err(db("read the events to send"))?;
            statement
                .query_map(params![self.notified_up_to, kinds], |row| {
                    Ok((SavedEvent::from_row(row)?, row.get(8)?, row.get(9)?))
                })
                .map_err(db("read the events to send"))?
                .collect::<Result<_, _>>()
                .map_err(db("read the events to send"))?
        };

        let command;
        let notifier: Option<&dyn Notifier> = match settings.provider {
            Provider::Off => None,
            Provider::MacOs => Some(self.cx.outside.notifier.as_ref()),
            Provider::Command => {
                command = CommandNotifier::new(settings.command.clone());
                Some(&command)
            }
        };
        let mut sent = 0;
        for (event, thread, repo) in pending {
            let level =
                settings
                    .levels
                    .get(&event.kind)
                    .copied()
                    .unwrap_or(match event.level.as_str() {
                        "loud" => Level::Loud,
                        "soft" => Level::Soft,
                        _ => Level::Silent,
                    });
            let sound = match level {
                Level::Loud => Some(NotifyLevel::Loud),
                Level::Soft => Some(NotifyLevel::Soft),
                Level::Silent => None,
            };
            if let (Some(notifier), Some(level)) = (notifier, sound) {
                let notification = Notification {
                    level,
                    title: title(thread.as_deref(), repo.as_deref()),
                    body: body(&event.kind),
                    event: event.to_json(),
                };
                match notifier.notify(&notification) {
                    Ok(()) => sent += 1,
                    Err(error) => warnings.push(format!(
                        "could not send the notification for event {}: {error}",
                        event.seq
                    )),
                }
                self.cx.stop("watch.notify:sent");
            }
            let now = self.cx.now();
            self.store.write(|tx| {
                tx.execute(
                    "UPDATE events SET notified_at = ?1 WHERE seq = ?2 AND notified_at IS NULL",
                    params![now, event.seq],
                )
                .map_err(db("mark an event as sent"))?;
                Ok(())
            })?;
            self.notified_up_to = event.seq;
        }
        Ok(sent)
    }

    /// Saves why this watcher ended, for `kk watch --status`. It may fail,
    /// for example when the database is newer, and that is fine.
    fn record_end(&mut self, reason: &str) {
        let ended = json!({
            "at": self.cx.now(),
            "pid": std::process::id(),
            "reason": reason,
        });
        let _ = self
            .store
            .write(|tx| store::set_meta(tx, ENDED, &ended.to_string()));
    }
}

/// Whether a failure means the watcher should end and leave its work to a
/// newer one, or to one outside a sandbox.
fn ending(failure: &Failure) -> Option<String> {
    if matches!(failure.reason, "schema_changed" | "schema_newer") {
        return Some(failure.message.clone());
    }
    // SQLite and the system say "permission" in a few ways. A watcher that
    // a hook started inside an agent's sandbox (a fence around what the
    // agent may touch) hits them on its first write.
    // sandbox: https://en.wikipedia.org/wiki/Sandbox_(computer_security)
    let text = failure.message.to_lowercase();
    let refused = [
        "readonly",
        "read-only",
        "permission denied",
        "operation not permitted",
    ];
    if refused.iter().any(|word| text.contains(word)) {
        return Some(format!(
            "the system refused it permission: {}",
            failure.message
        ));
    }
    None
}

/// A notification's title: the thread's name, or else the repo's folder.
fn title(thread: Option<&str>, repo: Option<&str>) -> String {
    if let Some(thread) = thread {
        return thread.to_string();
    }
    repo.and_then(|repo| Path::new(repo).file_name())
        .map_or("kiki".to_string(), |name| {
            name.to_string_lossy().into_owned()
        })
}

/// A notification's body: the event and what it means, from the table in
/// `docs/reference/book/12-observability.md#attention-events`.
fn body(kind: &str) -> String {
    let meaning = match kind {
        "agent_blocked" => "the agent waits on a permission prompt, or its turn ended blocked",
        "agent_crashed" => "the harness ended by itself",
        "conflicted" => "an update left conflicts",
        "recovery" => "an update could not prove that every edit was kept",
        "diverged" => "the revisions are not one straight chain, so updates stopped",
        "gate_failed" => "a check failed for the last time",
        "approval_wanted" => "proposed work waits for your yes",
        "delivery_failed" => "every try to give a note or wake the agent was used",
        "trash_disk_low" => "the disk that holds the trash is nearly full",
        "trash_late_edit" => "a folder in the trash changed after cleanup",
        "operation_stuck" => "an interrupted action can be neither finished nor undone",
        "rex_server_bad" => "the dedicated Rex server is not usable",
        "rex_restarted" => "the Rex server restarted, so its agents stopped",
        "updates_in_place" => {
            "this disk cannot clone, so updates move files in place, which is less safe"
        }
        "usage_limit" => "an account reached its usage limit",
        "landed" => "work landed and its thread was cleaned up",
        "children_stopped" => "no helper is running or proposed any more",
        "handed_off" => "kiki moved the thread to another account",
        "base_change_undone" => "finished work undoes part of the last base update, on purpose",
        "subagent_assumed_ended" => {
            "a subagent was silent for 30 minutes, so kiki took it for gone"
        }
        _ => "see kk events",
    };
    format!("{kind}: {meaning}")
}

/// The line `kk watch --status` prints, such as
/// `running, process 48213, since 09:12, last catch-up 3 seconds ago`.
pub fn status_text(found: &Status, now: i64) -> String {
    if !found.running {
        let mut text = "not running".to_string();
        if let Some(reason) = found.ended["reason"].as_str() {
            text.push_str(&format!("; the last watcher ended because {reason}"));
        }
        return text;
    }
    let mut parts = vec!["running".to_string()];
    if let Some(pid) = found.pid {
        parts.push(format!("process {pid}"));
    }
    if let Some(since) = found.since {
        parts.push(format!("since {}", local_clock_text(since)));
    }
    match found.last["at"].as_i64() {
        Some(at) if found.since.is_some_and(|since| at >= since) => {
            parts.push(format!("last catch-up {}", ago(now - at)));
        }
        _ => parts.push("no catch-up yet".to_string()),
    }
    parts.join(", ")
}

/// `3 seconds ago`, `1 minute ago`.
fn ago(ms: i64) -> String {
    let seconds = (ms / 1000).max(0);
    let (count, unit) = if seconds < 120 {
        (seconds, "second")
    } else if seconds < 7_200 {
        (seconds / 60, "minute")
    } else {
        (seconds / 3_600, "hour")
    };
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} {unit}{plural} ago")
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
