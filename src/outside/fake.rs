//! The fakes that the test program `kk-test` passes in. This module exists
//! only when the `fakes` feature is on, so the shipped `kk` has none of it.
//!
//! Every fake keeps its state in files under `$HOME/fakes`, the test's own
//! folder. So several processes share one fake: the test, `kk-test`, the
//! fake Rex server, the terminals it starts, and the hooks they run. Each
//! test has its own home folder, so tests never share a fake.
//!
//! `kk-test` is one program that plays several parts. Started under its own
//! name, it is `kk` with these fakes. Started through a link in
//! `$HOME/fakes/bin` named `jj`, `rex`, `claude`, `codex`, `gh`, or
//! `kiki-notify`, it plays that program. The test kit makes the links.
//!
//! A one-time fault, such as a lost reply, is a file in a `faults` folder.
//! The first process to rename it to `*.fired` gets it. A rename either
//! happens or not, so exactly one process uses each fault, with no lock.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

use serde_json::Value;

pub mod jj;
pub mod screen;

use super::processes::{Lookup, ProcessId, Signal, Signalled};
use super::{
    ClaudeCode, Clock, Codex, GhCli, JjCli, Notification, Notifier, NotifyLevel, OsProcesses,
    Outside, OutsideError, Processes, RexCli, Starter, StopPoints,
};

/// The fake clock's time when no test has set it: 2026-12-01T00:00:00Z.
pub const DEFAULT_NOW_MS: i64 = 1_796_083_200_000;

/// The file that marks a folder as a test home's fakes folder. A fake
/// program refuses to run without it, so it can never write into a real
/// home folder.
pub const MARKER: &str = "kiki-test-home";

/// Where each fake keeps its files, under `$HOME/fakes`.
#[derive(Debug, Clone)]
pub struct Layout {
    pub root: PathBuf,
}

impl Layout {
    /// The layout for the home folder in `HOME`.
    pub fn from_env() -> Option<Layout> {
        let home = std::env::var_os("HOME").filter(|home| !home.is_empty())?;
        Some(Layout::for_home(Path::new(&home)))
    }

    pub fn for_home(home: &Path) -> Layout {
        Layout {
            root: home.join("fakes"),
        }
    }

    /// The layout of the fake program started as `argv0`, such as
    /// `/tmp/k1a2b/fakes/bin/gh`: two folders up from the link.
    ///
    /// A fake finds its files this way rather than from `HOME`, because a
    /// test may run an adapter inside the test process, whose `HOME` is the
    /// developer's own. A bare name, as a shell passes after searching
    /// `PATH`, is looked up on `PATH` the same way. Only a folder with the
    /// [`MARKER`] counts.
    pub fn for_program(argv0: &str) -> Option<Layout> {
        let program = Path::new(argv0);
        let found = if argv0.contains('/') {
            Some(program.to_path_buf())
        } else {
            std::env::var_os("PATH").and_then(|path| {
                std::env::split_paths(&path)
                    .map(|dir| dir.join(program))
                    .find(|candidate| candidate.exists())
            })
        };
        let root = found?.parent()?.parent()?.to_path_buf();
        root.join(MARKER).is_file().then_some(Layout { root })
    }

    /// Whether this is a real test home's fakes folder.
    pub fn is_marked(&self) -> bool {
        self.root.join(MARKER).is_file()
    }

    /// Links to `kk-test`, one for each program it plays.
    pub fn bin(&self) -> PathBuf {
        self.root.join("bin")
    }

    pub fn program(&self, name: &str) -> PathBuf {
        self.bin().join(name)
    }

    /// The fake clock: whole milliseconds since 1970, as text.
    pub fn clock(&self) -> PathBuf {
        self.root.join("clock")
    }

    /// The name of the next stop point to die at.
    pub fn stop_at(&self) -> PathBuf {
        self.root.join("stop-at")
    }

    /// While this file exists, cloning a folder fails. See [`NoCloneFiles`].
    pub fn no_clone(&self) -> PathBuf {
        self.root.join("no-clone")
    }

    /// Changed facts about processes. See [`ProcessOverrides`].
    pub fn processes(&self) -> PathBuf {
        self.root.join("processes.json")
    }

    pub fn jj(&self) -> PathBuf {
        self.root.join("jj")
    }

    pub fn rex(&self) -> PathBuf {
        self.root.join("rex")
    }

    pub fn harness(&self) -> PathBuf {
        self.root.join("harness")
    }

    pub fn gh(&self) -> PathBuf {
        self.root.join("gh")
    }

    pub fn notify(&self) -> PathBuf {
        self.root.join("notify")
    }

    /// The watcher's test files. See [`FakeStarter`].
    pub fn watch(&self) -> PathBuf {
        self.root.join("watch")
    }

    /// What each waiting program waits for, one file per process. See
    /// [`FakeClock`].
    pub fn waits(&self) -> PathBuf {
        self.root.join("waits")
    }

    /// The scripted screen's files. See [`screen`].
    pub fn screen(&self) -> PathBuf {
        self.root.join("screen")
    }

    /// Names the test library that skips flushes to disk, which the test
    /// kit builds (`tests/support/no_flush.c` says why). The fake Rex
    /// server loads it into its terminals' programs too, since kiki starts
    /// the server with only a few variables.
    pub fn no_flush(&self) -> PathBuf {
        self.root.join("no-flush")
    }

    /// The fake clock's time.
    pub fn now_ms(&self) -> i64 {
        std::fs::read_to_string(self.clock())
            .ok()
            .and_then(|text| text.trim().parse().ok())
            .unwrap_or(DEFAULT_NOW_MS)
    }
}

/// `kk-test`'s view of the outside: the real adapters, aimed at the fake
/// programs in `$HOME/fakes/bin`, and in-process fakes for the clock,
/// process facts, and stop points.
pub fn outside(layout: &Layout) -> Outside {
    Outside {
        jj: Box::new(JjCli::new(layout.program("jj")).with_runner(jj::runner(layout.clone()))),
        processes: Box::new(ProcessOverrides {
            layout: layout.clone(),
            real: OsProcesses,
        }),
        claude_code: Box::new(ClaudeCode::new(layout.program("claude"))),
        codex: Box::new(Codex::new(layout.program("codex"))),
        // The fake Rex program also plays macOS's `open`.
        rex: Box::new(RexCli::new(layout.program("rex")).with_opener(layout.program("rex"))),
        github: Box::new(GhCli::new(layout.program("gh"))),
        clock: Box::new(FakeClock {
            layout: layout.clone(),
        }),
        notifier: Box::new(FakeMac {
            layout: layout.clone(),
        }),
        watcher: Box::new(FakeStarter {
            layout: layout.clone(),
        }),
        stops: Box::new(FileStops {
            layout: layout.clone(),
        }),
        screen: Box::new(screen::ScriptedScreen {
            layout: layout.clone(),
        }),
        files: Box::new(NoCloneFiles {
            layout: layout.clone(),
        }),
    }
}

/// The real file calls, except that cloning a folder fails as "unsupported"
/// while `$HOME/fakes/no-clone` exists. A test uses it to drive the update
/// that moves files in place, which a Mac on APFS never needs on its own.
pub struct NoCloneFiles {
    pub layout: Layout,
}

impl super::Files for NoCloneFiles {
    fn clone_folder(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        if self.layout.no_clone().exists() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "cloning is turned off for this test",
            ));
        }
        super::MacFiles.clone_folder(from, to)
    }

    fn exchange(&self, a: &Path, b: &Path) -> std::io::Result<()> {
        super::MacFiles.exchange(a, b)
    }

    fn move_new(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        super::MacFiles.move_new(from, to)
    }
}

/// A clock that reads `$HOME/fakes/clock`, which only the test changes.
///
/// A program that waits on it, such as the watcher, writes what it waits
/// for to `$HOME/fakes/waits/<pid>.json`, like `{"why": "burst", "until":
/// 1796083200250}`. The test reads that file, then moves the clock. So the
/// test never moves time before the program has started to wait.
pub struct FakeClock {
    pub layout: Layout,
}

/// How often a waiter reads the fake clock again.
const RECHECK_EVERY: std::time::Duration = std::time::Duration::from_millis(3);

impl Clock for FakeClock {
    fn now_ms(&self) -> i64 {
        self.layout.now_ms()
    }

    fn recheck_every(&self) -> Option<std::time::Duration> {
        Some(RECHECK_EVERY)
    }

    fn waiting(&self, why: &str, until_ms: Option<i64>) {
        let dir = self.layout.waits();
        let path = dir.join(format!("{}.json", std::process::id()));
        match until_ms {
            None => {
                let _ = std::fs::remove_file(path);
            }
            Some(until) => {
                // Write a whole new file and rename it into place, so the
                // test never reads half of one.
                let _ = std::fs::create_dir_all(&dir);
                let partial = dir.join(format!(".{}.partial", std::process::id()));
                let value = serde_json::json!({
                    "pid": std::process::id(),
                    "why": why,
                    "until": until,
                });
                if std::fs::write(&partial, value.to_string()).is_ok() {
                    let _ = std::fs::rename(partial, path);
                }
            }
        }
    }
}

/// The `macos` notification provider in tests. It records each
/// notification in `$HOME/fakes/notify/sent.jsonl` instead of showing it,
/// and fails while `$HOME/fakes/notify/fail` exists, like the fake command.
pub struct FakeMac {
    pub layout: Layout,
}

impl Notifier for FakeMac {
    fn notify(&self, notification: &Notification) -> Result<(), OutsideError> {
        let failing = self.layout.notify().join("fail").exists();
        append_line(
            &self.layout.notify().join("sent.jsonl"),
            &serde_json::json!({
                "provider": "macos",
                "title": notification.title,
                "body": notification.body,
                "sound": notification.level == NotifyLevel::Loud,
                "event": notification.event,
                "failed": failing,
            }),
        );
        if failing {
            return Err(OutsideError::Failed {
                program: "osascript".to_string(),
                code: Some(1),
                stdout: String::new(),
                stderr: "failing on purpose".to_string(),
            });
        }
        Ok(())
    }
}

/// Starts the watcher only in a test that asks for one, by creating
/// `$HOME/fakes/watch/autostart`. Other tests would otherwise each get a
/// watcher that changes things behind their backs.
///
/// Each start is logged in `$HOME/fakes/watch/starts.jsonl`, so the test
/// kit can end every watcher when the test ends.
pub struct FakeStarter {
    pub layout: Layout,
}

impl Starter for FakeStarter {
    fn start(&self) -> Result<Option<ProcessId>, OutsideError> {
        if !self.layout.watch().join("autostart").exists() {
            return Ok(None);
        }
        let started = super::watcher::spawn_watcher()?;
        append_line(
            &self.layout.watch().join("starts.jsonl"),
            &serde_json::json!({"pid": started.pid, "start_time": started.start_time}),
        );
        Ok(Some(started))
    }
}

/// Stop points that read `$HOME/fakes/stop-at`. The first process to reach
/// the named point claims the file and kills itself with `SIGKILL`, which
/// cannot be caught, so nothing is cleaned up. The next process runs on.
pub struct FileStops {
    pub layout: Layout,
}

impl StopPoints for FileStops {
    fn reached(&self, point: &str) {
        let path = self.layout.stop_at();
        let Ok(wanted) = std::fs::read_to_string(&path) else {
            return;
        };
        if wanted.trim() != point {
            return;
        }
        if take_once(&path) {
            // SAFETY: this only sends a signal to this process.
            unsafe {
                libc::kill(libc::getpid(), libc::SIGKILL);
            }
        }
    }
}

/// Real process facts, except where `$HOME/fakes/processes.json` changes
/// one. A test uses this only for a case real processes cannot show on
/// demand, such as a process number that the system gave to a new program
/// (`docs/reference/book/14-testing.md#fakes`).
///
/// The file looks like `{"start_times": {"4242": 17}, "unreadable":
/// [4343], "disk": {"free": 10, "total": 1000}}`. Process 4242 now reports
/// start time 17, as if its number had been reused. Process 4343 cannot
/// be read at all, as when the system refuses, so kiki cannot tell whether
/// it still runs. Every disk has 10 bytes free of 1000, as a nearly full
/// disk would. Without `disk`, every disk is 1 TB with half of it free.
pub struct ProcessOverrides {
    pub layout: Layout,
    pub real: OsProcesses,
}

impl ProcessOverrides {
    fn read(&self) -> Value {
        std::fs::read_to_string(self.layout.processes())
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or(Value::Null)
    }

    fn unreadable(&self, pid: i32) -> bool {
        self.read()["unreadable"].as_array().is_some_and(|list| {
            list.iter()
                .any(|item| item.as_i64() == Some(i64::from(pid)))
        })
    }

    fn start_times(&self) -> HashMap<i32, i64> {
        let value = self.read();
        value["start_times"]
            .as_object()
            .map(|map| {
                map.iter()
                    .filter_map(|(pid, time)| Some((pid.parse().ok()?, time.as_i64()?)))
                    .collect()
            })
            .unwrap_or_default()
    }
}

impl Processes for ProcessOverrides {
    fn lookup(&self, pid: i32) -> Lookup {
        if self.unreadable(pid) {
            return Lookup::Unreadable;
        }
        match self.real.lookup(pid) {
            Lookup::Found(mut info) => {
                if let Some(time) = self.start_times().get(&pid) {
                    info.id.start_time = *time;
                }
                Lookup::Found(info)
            }
            other => other,
        }
    }

    fn boot_time(&self) -> Option<i64> {
        self.real.boot_time()
    }

    fn all_pids(&self) -> Vec<i32> {
        self.real.all_pids()
    }

    fn cwd(&self, pid: i32) -> Option<PathBuf> {
        self.real.cwd(pid)
    }

    fn args(&self, pid: i32) -> Option<Vec<String>> {
        self.real.args(pid)
    }

    fn disk_space(&self, path: &Path) -> Option<super::processes::DiskSpace> {
        let disk = &self.read()["disk"];
        // Without an override, every disk is half free, so a test never
        // depends on the real disk of the machine it runs on.
        let _ = path;
        Some(super::processes::DiskSpace {
            free: disk["free"].as_u64().unwrap_or(500_000_000_000),
            total: disk["total"].as_u64().unwrap_or(1_000_000_000_000),
        })
    }

    fn signal(&self, process: ProcessId, signal: Signal) -> Signalled {
        match self.liveness(process) {
            super::Liveness::Running => self.real.signal(
                ProcessId {
                    pid: process.pid,
                    start_time: match self.real.lookup(process.pid) {
                        Lookup::Found(info) => info.id.start_time,
                        _ => process.start_time,
                    },
                },
                signal,
            ),
            super::Liveness::Gone => Signalled::AlreadyGone,
            super::Liveness::Unknown => Signalled::NotSure,
        }
    }
}

/// Claims a one-time file by renaming it to `<name>.fired`. Returns true
/// for exactly one caller.
pub fn take_once(path: &Path) -> bool {
    let mut fired = path.as_os_str().to_owned();
    fired.push(".fired");
    std::fs::rename(path, PathBuf::from(fired)).is_ok()
}

/// The faults waiting in `dir`, oldest name first, as `(path, JSON)`.
pub fn faults(dir: &Path) -> Vec<(PathBuf, Value)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    found.sort();
    found
        .into_iter()
        .filter_map(|path| {
            let value = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
            Some((path, value))
        })
        .collect()
}

/// Takes the first waiting fault in `dir` that `matches` accepts.
pub fn take_fault(dir: &Path, matches: impl Fn(&Value) -> bool) -> Option<Value> {
    faults(dir)
        .into_iter()
        .filter(|(_, fault)| matches(fault))
        .find_map(|(path, fault)| take_once(&path).then_some(fault))
}

/// Appends one JSON line to a log. One `write` call with `O_APPEND` keeps
/// lines from different processes whole.
pub fn append_line(path: &Path, value: &Value) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut line = value.to_string();
    line.push('\n');
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = file.write_all(line.as_bytes());
    }
}

/// When process `pid` started, as kiki's process checks read it, or `None`
/// if it cannot be read.
///
/// The fakes log this next to each process number they start. The system
/// soon gives an ended process's number to a new program, often one from
/// another test running at the same time. So the test kit ends a logged
/// process only if its start time still matches.
pub fn start_time_of(pid: u32) -> Option<i64> {
    match OsProcesses.lookup(pid as i32) {
        Lookup::Found(info) => Some(info.id.start_time),
        _ => None,
    }
}

/// Reads a JSON-lines log. A missing file is an empty log.
pub fn read_lines(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

/// Adds one to the number in `path` and returns the new number. A file
/// lock makes this safe when several processes count at once.
pub fn bump_counter(path: &Path) -> u64 {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let Ok(file) = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
    else {
        return 0;
    };
    let _lock = FileLock::take(&file);
    // `&File` reads and writes too, so the lock can keep its own borrow.
    let mut handle = &file;
    let mut text = String::new();
    let _ = handle.read_to_string(&mut text);
    let next = text.trim().parse::<u64>().unwrap_or(0) + 1;
    let _ = handle.seek(SeekFrom::Start(0));
    let _ = file.set_len(0);
    let _ = handle.write_all(next.to_string().as_bytes());
    next
}

/// Runs `change` while holding an exclusive lock on `<path>.lock`, so a
/// read, change, and write of `path` by one process is never mixed with
/// another's.
pub fn locked<T>(path: &Path, change: impl FnOnce() -> T) -> T {
    let mut name = path.as_os_str().to_owned();
    name.push(".lock");
    let lock_path = PathBuf::from(name);
    if let Some(dir) = lock_path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    match OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
    {
        Ok(file) => {
            let _lock = FileLock::take(&file);
            change()
        }
        Err(_) => change(),
    }
}

/// An exclusive `flock` on an open file, released when dropped.
struct FileLock<'a> {
    file: &'a File,
}

impl<'a> FileLock<'a> {
    fn take(file: &'a File) -> FileLock<'a> {
        // SAFETY: `flock` only changes the lock on this open file.
        unsafe {
            libc::flock(file.as_raw_fd(), libc::LOCK_EX);
        }
        FileLock { file }
    }
}

impl Drop for FileLock<'_> {
    fn drop(&mut self) {
        // SAFETY: as above.
        unsafe {
            libc::flock(self.file.as_raw_fd(), libc::LOCK_UN);
        }
    }
}
