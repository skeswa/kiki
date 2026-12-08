//! Starting a check, and running its command. See
//! `docs/reference/book/07-publishing.md#checks`.
//!
//! Catch-up starts each check as a detached `kk` process of its own
//! ([`start_runner`]), so no caller ever waits for one. That process runs
//! your check command with `sh -c` ([`run_check_command`]) and stops it
//! when its time is up.

use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use super::{OsProcesses, OutsideError, ProcessId, Processes, ProgramCall};

/// Starts `<this program> run-check <args>`, detached: in its own session,
/// in `/`, with no terminal, and with no file of kiki's left open.
///
/// It runs as this program's file on disk, so the test program starts a
/// runner with the same fakes, and the shipped `kk` starts a real one.
pub fn start_runner(args: &[String]) -> Result<ProcessId, OutsideError> {
    let program = std::env::current_exe().map_err(|error| OutsideError::Io {
        program: "kk".to_string(),
        error,
    })?;
    let mut call = ProgramCall::new(program)
        .arg("run-check")
        .args(args.iter().cloned())
        .cwd("/")
        // The runner is nobody's agent. The check command gets
        // `KIKI_THREAD` from the runner itself.
        .remove("KIKI_THREAD");
    call.close_inherited = true;
    OsProcesses.spawn_detached(&call, None)
}

/// How a check command ended.
#[derive(Debug, Clone)]
pub struct CheckRun {
    /// Its exit code, or `None` if a signal ended it.
    pub code: Option<i32>,
    /// What it printed, standard output and error together.
    pub output: Vec<u8>,
    /// Kiki stopped it because `stop` said so, such as at its time limit.
    pub stopped: bool,
}

/// Runs `command` with `sh -c` in `dir`, with `env` added, until it ends
/// or `stop` returns true. `stop` is asked again every `every`.
///
/// The command gets a process group of its own. A group is like a family
/// name that every program it starts shares, so one signal ends them all,
/// even a `sleep` that the shell started.
/// process group: https://en.wikipedia.org/wiki/Process_group
pub fn run_check_command(
    command: &str,
    dir: &Path,
    env: &[(String, String)],
    every: Duration,
    stop: &dyn Fn() -> bool,
) -> Result<CheckRun, OutsideError> {
    let mut call = ProgramCall::new("/bin/sh")
        .arg("-c")
        // Errors go where the output goes, so the tail shows both in order.
        .arg(format!("exec 2>&1\n{command}"))
        .cwd(dir);
    for (key, value) in env {
        call = call.env(key.clone(), value.clone());
    }
    let mut process = call.command();
    process
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0);
    let mut child = process.spawn().map_err(|error| OutsideError::Io {
        program: "sh".to_string(),
        error,
    })?;
    let pid = child.id() as libc::pid_t;
    let output = super::read_on_thread(child.stdout.take());
    let mut stopped = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(error) => {
                return Err(OutsideError::Io {
                    program: "sh".to_string(),
                    error,
                });
            }
        }
        if !stopped && stop() {
            stopped = true;
            // SAFETY: this only sends a signal to the group kiki started.
            unsafe {
                libc::kill(-pid, libc::SIGKILL);
            }
        }
        std::thread::sleep(every);
    };
    // Programs the command left running in its group would keep the pipe
    // open, and the read would never end.
    // SAFETY: as above.
    unsafe {
        libc::kill(-pid, libc::SIGKILL);
    }
    Ok(CheckRun {
        code: status.code(),
        output: output.join().unwrap_or_default(),
        stopped,
    })
}
