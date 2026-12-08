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
    // Look for the end without collecting it ("reaping"). Until it is
    // collected, the ended shell stays in the process table, so its number,
    // which is also its group's, cannot go to a new program. That makes
    // the signal below safe: a process is known by its id and start time,
    // and a bare number could otherwise name a stranger
    // (`02-invariants.md`).
    // reaping: https://en.wikipedia.org/wiki/Zombie_process
    loop {
        if ended_unreaped(pid).map_err(|error| OutsideError::Io {
            program: "sh".to_string(),
            error,
        })? {
            break;
        }
        if !stopped && stop() {
            stopped = true;
            // SAFETY: this only sends a signal to the group kiki started,
            // whose leader is not collected yet.
            unsafe {
                libc::kill(-pid, libc::SIGKILL);
            }
        }
        std::thread::sleep(every);
    }
    // Programs the command left running in its group would keep the pipe
    // open, and the read would never end.
    // SAFETY: as above.
    unsafe {
        libc::kill(-pid, libc::SIGKILL);
    }
    let status = child.wait().map_err(|error| OutsideError::Io {
        program: "sh".to_string(),
        error,
    })?;
    Ok(CheckRun {
        code: status.code(),
        output: output.join().unwrap_or_default(),
        stopped,
    })
}

/// Whether the child `pid` has ended, without collecting it, so its
/// number stays taken until the caller waits for it.
fn ended_unreaped(pid: libc::pid_t) -> std::io::Result<bool> {
    // SAFETY: `info` is zeroed plain data that `waitid` fills in.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let found = unsafe {
        libc::waitid(
            libc::P_PID,
            pid as libc::id_t,
            &mut info,
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
        )
    };
    if found != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // With WNOHANG and nothing ended yet, the pid field stays zero.
    // SAFETY: reading a field `waitid` wrote, or left zeroed.
    Ok(unsafe { info.si_pid() } != 0)
}
