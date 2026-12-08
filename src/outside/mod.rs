//! The interfaces to everything outside kiki: jj, processes, the harnesses,
//! Rex, GitHub, the clock, and notifications.
//!
//! This is the only module that starts another program or connects to one.
//! The one exception is `kk launch`, which becomes the harness. The rule and
//! the list of interfaces are in
//! `docs/reference/book/13-architecture/crates.md#fakes`.
//!
//! Each interface is a [trait], Rust's word for an interface, so that a test
//! can pass in a stand-in (a "fake"). [`Outside`] holds one of each. The
//! shipped `kk` builds it with [`Outside::real`]. The test program `kk-test`
//! builds it with the fakes in [`fake`], which exists only when the `fakes`
//! feature is on. There is no switch in `kk` itself.
//!
//! Most fakes are separate programs that the real code drives, as the
//! testing chapter asks (`docs/reference/book/14-testing.md#fakes`):
//!
//! | Trait       | Real version                 | What tests use                                     |
//! | ----------- | ---------------------------- | -------------------------------------------------- |
//! | `Jj`        | [`JjCli`] runs `jj`          | `JjCli`, through a shim that can break one call    |
//! | `Processes` | [`OsProcesses`]              | `OsProcesses`, with facts changed only on demand   |
//! | `Harness`   | [`ClaudeCode`] and [`Codex`] | the same adapters, running the scripted harness    |
//! | `Rex`       | [`RexCli`]                   | `RexCli`, talking to a fake Rex server             |
//! | `GitHub`    | [`GhCli`] runs `gh`          | `GhCli`, running a fake `gh`                       |
//! | `Clock`     | [`SystemClock`]              | a clock that reads a file the test writes          |
//! | `Notifier`  | macOS, or your command       | a macOS fake that records; your command as is      |
//! | `Starter`   | [`StartWatcher`]             | the same, but only in tests that ask for a watcher |
//! | `Screen`    | [`TerminalScreen`]           | a screen in memory that types a test's keys        |
//! | `Files`     | [`MacFiles`]                 | `MacFiles`, with cloning turned off on demand      |
//!
//! So a fast test drives the real adapters, and only the far end is fake.
//!
//! [trait]: https://doc.rust-lang.org/book/ch10-02-traits.html

use std::ffi::OsString;
use std::io::{Read, Write};
use std::os::fd::RawFd;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::failure::Failure;

pub mod checker;
pub mod clock;
pub mod files;
pub mod github;
pub mod harness;
pub mod hints;
pub mod jj;
pub mod notifier;
pub mod processes;
pub mod rex;
pub mod screen;
pub mod stops;
pub mod watcher;

#[cfg(feature = "fakes")]
pub mod fake;

pub use clock::{Clock, SystemClock};
pub use files::{Files, MacFiles};
pub use github::{GhCli, GitHub, PullRequest};
pub use harness::{ClaudeCode, Codex, Harness, HarnessKind};
pub use jj::{Jj, JjCli};
pub use notifier::{CommandNotifier, MacNotifier, NoNotifier, Notification, Notifier, NotifyLevel};
pub use processes::{Liveness, OsProcesses, ProcessId, Processes};
pub use rex::{Rex, RexCli, RexConnection, RexError};
pub use screen::{Screen, TerminalScreen};
pub use stops::{NoStops, StopPoints};
pub use watcher::{StartWatcher, Starter};

/// One of each interface. Commands get everything outside kiki from here.
pub struct Outside {
    pub jj: Box<dyn Jj>,
    pub processes: Box<dyn Processes>,
    pub claude_code: Box<dyn Harness>,
    pub codex: Box<dyn Harness>,
    pub rex: Box<dyn Rex>,
    pub github: Box<dyn GitHub>,
    pub clock: Box<dyn Clock>,
    /// The `macos` provider. `[notifications] provider = "command"` runs
    /// a [`CommandNotifier`] instead, made from the settings.
    pub notifier: Box<dyn Notifier>,
    /// Starts the watcher, `kk watch`, in the background.
    pub watcher: Box<dyn Starter>,
    /// Places where the test program may kill itself, for crash tests.
    pub stops: Box<dyn StopPoints>,
    /// The terminal the TUI draws on.
    pub screen: Box<dyn Screen>,
    /// Folder clones and one-step swaps, for moving a thread's files.
    pub files: Box<dyn Files>,
}

impl Outside {
    /// The real programs, found by name on `PATH`.
    ///
    /// The settings file can name other paths (`[rex] bin`, `[harness.*]`,
    /// and `[notifications]`). It is not read yet, so the defaults are used
    /// (issue #27).
    pub fn real() -> Outside {
        Outside {
            jj: Box::new(JjCli::new("jj")),
            processes: Box::new(OsProcesses),
            claude_code: Box::new(ClaudeCode::new("claude")),
            codex: Box::new(Codex::new("codex")),
            rex: Box::new(RexCli::new("rex")),
            github: Box::new(GhCli::new("gh")),
            clock: Box::new(SystemClock),
            notifier: Box::new(MacNotifier),
            watcher: Box::new(StartWatcher),
            stops: Box::new(NoStops),
            screen: Box::new(TerminalScreen),
            files: Box::new(MacFiles),
        }
    }

    /// The adapter for one harness.
    pub fn harness(&self, kind: HarnessKind) -> &dyn Harness {
        match kind {
            HarnessKind::ClaudeCode => self.claude_code.as_ref(),
            HarnessKind::Codex => self.codex.as_ref(),
        }
    }
}

/// Why a call to another program did not give an answer.
#[derive(Debug)]
pub enum OutsideError {
    /// The program is not installed, or not where kiki looked.
    Missing { program: String },
    /// It ran and ended with an error.
    Failed {
        program: String,
        code: Option<i32>,
        stdout: String,
        stderr: String,
    },
    /// It did not finish in time, so kiki stopped it.
    TimedOut { program: String, after: Duration },
    /// Starting it, or talking to it, failed.
    Io {
        program: String,
        error: std::io::Error,
    },
    /// It answered with something kiki could not read.
    Unreadable { program: String, detail: String },
}

impl std::fmt::Display for OutsideError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OutsideError::Missing { program } => write!(f, "{program} was not found"),
            OutsideError::Failed {
                program,
                code,
                stderr,
                ..
            } => {
                let code = code.map_or("a signal".to_string(), |code| format!("code {code}"));
                write!(f, "{program} ended with {code}: {}", stderr.trim())
            }
            OutsideError::TimedOut { program, after } => {
                write!(f, "{program} did not finish within {after:?}")
            }
            OutsideError::Io { program, error } => write!(f, "could not run {program}: {error}"),
            OutsideError::Unreadable { program, detail } => {
                write!(f, "could not read the answer from {program}: {detail}")
            }
        }
    }
}

impl OutsideError {
    /// The usual failure for a command: a program that is missing or not
    /// answering exits with code 5, and one that ran and failed with code 1.
    pub fn into_failure(self, reason: &'static str) -> Failure {
        let message = self.to_string();
        match self {
            OutsideError::Failed { .. } => Failure::failed(reason, message),
            _ => Failure::outside(reason, message),
        }
    }
}

/// A program to run: its path, arguments, folder, and environment.
///
/// Adapters build these and do not run them, so the same value can be run
/// now, handed to Rex, or used by `kk launch` to replace itself.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProgramCall {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    /// Start from an empty environment instead of this process's.
    pub clear_env: bool,
    pub set_env: Vec<(String, String)>,
    pub remove_env: Vec<String>,
    /// Remove every variable whose name starts with one of these.
    pub remove_env_prefixes: Vec<String>,
    /// Open files that the program gets a copy of, such as kiki's lock
    /// files. Every other file kiki has open is closed for it.
    pub keep_open: Vec<RawFd>,
    /// Also close files that this program got from its own parent and
    /// that are not marked to close. A hook's harness may have left some
    /// open, and a long-lived program that kept one could make the harness
    /// wait for its hook's output forever.
    pub close_inherited: bool,
}

impl ProgramCall {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        ProgramCall {
            program: program.into(),
            ..ProgramCall::default()
        }
    }

    pub fn arg(mut self, arg: impl Into<String>) -> Self {
        self.args.push(arg.into());
        self
    }

    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    pub fn cwd(mut self, dir: impl Into<PathBuf>) -> Self {
        self.cwd = Some(dir.into());
        self
    }

    pub fn env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.set_env.push((key.into(), value.into()));
        self
    }

    pub fn remove(mut self, key: impl Into<String>) -> Self {
        self.remove_env.push(key.into());
        self
    }

    /// Lets the program share these open files with kiki. See
    /// [`ProgramCall::keep_open`].
    pub fn keep_open(mut self, fds: &[RawFd]) -> Self {
        self.keep_open.extend_from_slice(fds);
        self
    }

    /// The program's name for messages, such as `jj` or `gh`.
    pub fn name(&self) -> String {
        self.program
            .file_name()
            .unwrap_or(self.program.as_os_str())
            .to_string_lossy()
            .into_owned()
    }

    /// The environment that the program will get, as a full list.
    pub fn environment(&self) -> Vec<(OsString, OsString)> {
        let mut env: Vec<(OsString, OsString)> = if self.clear_env {
            Vec::new()
        } else {
            std::env::vars_os().collect()
        };
        env.retain(|(key, _)| {
            let key = key.to_string_lossy();
            !self.remove_env.iter().any(|name| *name == key)
                && !self
                    .remove_env_prefixes
                    .iter()
                    .any(|prefix| key.starts_with(prefix.as_str()))
        });
        for (key, value) in &self.set_env {
            env.retain(|(old, _)| old.to_string_lossy() != key.as_str());
            env.push((key.into(), value.into()));
        }
        env
    }

    /// A [`Command`] ready to start. Standard input, output, and error are
    /// left for the caller to choose.
    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.args(&self.args);
        if let Some(dir) = &self.cwd {
            command.current_dir(dir);
        }
        command.env_clear();
        command.envs(self.environment());
        if self.close_inherited {
            let keep = self.keep_open.clone();
            // SAFETY: `sysconf` and `fcntl` are safe to call between fork
            // and exec; they touch no memory of this program.
            unsafe {
                command.pre_exec(move || {
                    let highest = libc::sysconf(libc::_SC_OPEN_MAX).clamp(0, 4096) as RawFd;
                    for fd in 3..highest {
                        if !keep.contains(&fd) {
                            libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
                        }
                    }
                    Ok(())
                });
            }
        }
        if !self.keep_open.is_empty() {
            let fds = self.keep_open.clone();
            // Rust opens every file "close-on-exec": a program that kiki
            // starts does not get it. Clearing that flag in the child, just
            // before the program starts, hands these files on.
            // close-on-exec: https://man7.org/linux/man-pages/man2/fcntl.2.html
            // SAFETY: `fcntl` is safe to call between fork and exec; it
            // touches no memory of this program.
            unsafe {
                command.pre_exec(move || {
                    for &fd in &fds {
                        if libc::fcntl(fd, libc::F_SETFD, 0) == -1 {
                            return Err(std::io::Error::last_os_error());
                        }
                    }
                    Ok(())
                });
            }
        }
        command
    }
}

/// What a finished program printed, and how it ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramOutput {
    /// The exit code, or `None` if a signal ended it.
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl ProgramOutput {
    pub fn success(&self) -> bool {
        self.code == Some(0)
    }

    pub fn stdout_text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }

    pub fn stderr_text(&self) -> String {
        String::from_utf8_lossy(&self.stderr).into_owned()
    }

    /// Turns a non-zero exit into [`OutsideError::Failed`].
    pub fn check(self, program: &str) -> Result<ProgramOutput, OutsideError> {
        if self.success() {
            Ok(self)
        } else {
            Err(OutsideError::Failed {
                program: program.to_string(),
                code: self.code,
                stdout: self.stdout_text(),
                stderr: self.stderr_text(),
            })
        }
    }
}

/// Runs a program to the end, feeding it `stdin`, and stops it with
/// `SIGKILL` if it takes longer than `limit`.
///
/// Output is read on separate threads, so a program that writes a lot
/// cannot fill the pipe and wait forever for kiki to read it.
pub fn run_program(
    call: &ProgramCall,
    stdin: Option<&[u8]>,
    limit: Option<Duration>,
) -> Result<ProgramOutput, OutsideError> {
    let name = call.name();
    let mut command = call.command();
    command
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|error| spawn_error(&name, error))?;

    let input = stdin.map(<[u8]>::to_vec);
    let writer = child.stdin.take().map(|mut pipe| {
        std::thread::spawn(move || {
            // A program that exits without reading its input closes the
            // pipe; that is its choice, not an error here.
            let _ = pipe.write_all(input.as_deref().unwrap_or_default());
        })
    });
    let stdout = read_on_thread(child.stdout.take());
    let stderr = read_on_thread(child.stderr.take());

    let status = match limit {
        None => child.wait(),
        Some(limit) => {
            // A thread waits for the program, and this one waits for that
            // thread's message or the time limit. Checking again and again
            // in a loop instead cost much of the test suite's time when
            // many programs ran at once.
            let pid = child.id() as libc::pid_t;
            let (done, ended) = std::sync::mpsc::channel();
            let waiter = std::thread::spawn(move || {
                let _ = done.send(child.wait());
            });
            match ended.recv_timeout(limit) {
                Ok(status) => {
                    let _ = waiter.join();
                    status
                }
                Err(_) => {
                    // The program has not been waited for, so its number
                    // still names it and no other program.
                    // SAFETY: this only sends a signal.
                    unsafe {
                        libc::kill(pid, libc::SIGKILL);
                    }
                    let _ = waiter.join();
                    return Err(OutsideError::TimedOut {
                        program: name,
                        after: limit,
                    });
                }
            }
        }
    }
    .map_err(|error| OutsideError::Io {
        program: name.clone(),
        error,
    })?;

    if let Some(writer) = writer {
        let _ = writer.join();
    }
    Ok(ProgramOutput {
        code: status.code(),
        stdout: stdout.join().unwrap_or_default(),
        stderr: stderr.join().unwrap_or_default(),
    })
}

/// Runs one of your own commands, such as `[done] check`, with `sh -c` in
/// `dir`, and stops it after `limit`
/// (`docs/reference/book/11-configuration.md#finishing-and-updating`).
///
/// Tests use the real `sh` too: a shell command shows every case a test
/// needs, a pass, a failure, or one that runs too long, on demand.
pub fn run_shell(
    command: &str,
    dir: &Path,
    limit: Duration,
) -> Result<ProgramOutput, OutsideError> {
    let call = ProgramCall::new("/bin/sh").arg("-c").arg(command).cwd(dir);
    run_program(&call, None, Some(limit))
}

/// Runs a program in this terminal and waits for it to end. It reads what
/// you type and writes to the screen directly, so kiki sees none of it.
/// `kk account login` runs the harness's own sign-in this way.
///
/// Returns the exit code, or `None` if a signal ended it.
pub fn run_attached(call: &ProgramCall) -> Result<Option<i32>, OutsideError> {
    let name = call.name();
    let mut command = call.command();
    command
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    let status = command
        .status()
        .map_err(|error| spawn_error(&name, error))?;
    Ok(status.code())
}

/// Starts a program that outlives this one: in its own session, with no
/// terminal, and with its output sent to `log` or thrown away.
///
/// A thread waits for it, so it never lingers as a zombie, a dead process
/// that nobody has cleared away, while this program still runs.
pub fn spawn_detached(
    call: &ProgramCall,
    log: Option<&Path>,
) -> Result<std::process::Child, OutsideError> {
    let name = call.name();
    let mut command = call.command();
    let output = |log: Option<&Path>| -> Result<Stdio, OutsideError> {
        Ok(match log {
            None => Stdio::null(),
            Some(path) => std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .map_err(|error| OutsideError::Io {
                    program: name.clone(),
                    error,
                })?
                .into(),
        })
    };
    command
        .stdin(Stdio::null())
        .stdout(output(log)?)
        .stderr(output(log)?);
    // SAFETY: `setsid` is safe to call between fork and exec; it touches no
    // memory of this program.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    command.spawn().map_err(|error| spawn_error(&name, error))
}

/// Whether `program` names a file that can be run: a path, or a bare name
/// found on `PATH`.
pub fn program_exists(program: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let runnable = |path: &Path| {
        path.metadata()
            .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
    };
    if program.components().count() > 1 {
        return runnable(program);
    }
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| runnable(&dir.join(program))))
}

/// Waits for a detached child on a thread, so it is cleared away when it
/// ends.
pub fn reap_later(mut child: std::process::Child) {
    std::thread::spawn(move || {
        let _ = child.wait();
    });
}

fn read_on_thread<R: Read + Send + 'static>(pipe: Option<R>) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        bytes
    })
}

fn spawn_error(program: &str, error: std::io::Error) -> OutsideError {
    if error.kind() == std::io::ErrorKind::NotFound {
        OutsideError::Missing {
            program: program.to_string(),
        }
    } else {
        OutsideError::Io {
            program: program.to_string(),
            error,
        }
    }
}
