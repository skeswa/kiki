//! Facts about running programs ("processes"), and signals to them.
//!
//! A process number ("pid") is not enough to name a program, because the
//! system gives a dead program's number to a new one. Like a coat-check
//! ticket that the cloakroom hands out again, it only means something
//! together with when it was given. So kiki names a process by its number
//! and its start time, and compares both before it trusts or signals one.
//! See `docs/reference/book/13-architecture/op-log-watcher.md#what-catch-up-looks-at`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::{OutsideError, ProgramCall, ProgramOutput, run_program};

/// One process: its number and its start time in microseconds since 1970,
/// as the system reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ProcessId {
    pub pid: i32,
    pub start_time: i64,
}

/// What the system says about one process number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup {
    Found(ProcessInfo),
    /// Dead, but not yet cleared away by its parent (a "zombie"). Kiki
    /// counts it as gone.
    Zombie,
    /// No process has this number.
    Missing,
    /// It exists, but kiki may not read its details.
    Unreadable,
}

/// The details kiki reads about a process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessInfo {
    pub id: ProcessId,
    pub parent: i32,
    /// Its session, a group of processes that a terminal ends together. A
    /// program that made its own session, as a daemon does, survives the
    /// end of its terminal.
    pub session: Option<i32>,
}

/// The size of a disk and how much of it is free, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskSpace {
    pub free: u64,
    pub total: u64,
}

/// Whether a recorded process still runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Liveness {
    Running,
    Gone,
    /// Kiki cannot tell. It never reports such a process gone and never
    /// signals it.
    Unknown,
}

/// A signal that kiki may send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    /// "Hang up", what a closing terminal sends.
    Hangup,
    /// A polite request to end.
    Terminate,
    /// Ends the process at once. It cannot be caught.
    Kill,
}

impl Signal {
    fn number(self) -> i32 {
        match self {
            Signal::Hangup => libc::SIGHUP,
            Signal::Terminate => libc::SIGTERM,
            Signal::Kill => libc::SIGKILL,
        }
    }
}

/// What happened when kiki tried to signal a process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signalled {
    Sent,
    /// It had already ended, or its number now names another program.
    AlreadyGone,
    /// Kiki could not confirm that it is the same process, so it sent
    /// nothing.
    NotSure,
}

/// The operating system's process list.
pub trait Processes: Send + Sync {
    /// Reads one process.
    fn lookup(&self, pid: i32) -> Lookup;

    /// When the machine last started, in microseconds since 1970. A
    /// process that started before it belongs to an earlier boot.
    fn boot_time(&self) -> Option<i64>;

    /// Every process number on the machine.
    fn all_pids(&self) -> Vec<i32>;

    /// The folder a process is working in.
    fn cwd(&self, pid: i32) -> Option<PathBuf>;

    /// The arguments a process was started with, its program first.
    fn args(&self, pid: i32) -> Option<Vec<String>>;

    /// How much room the disk that holds `path` has. This is a fact about
    /// the operating system, like the others here, so it lives with them
    /// and a test can change it. `None` if it cannot be read.
    fn disk_space(&self, path: &Path) -> Option<DiskSpace> {
        sys::disk_space(path)
    }

    /// Sends `signal`, after checking the start time once more. macOS
    /// cannot check and signal in one step, so a tiny gap remains.
    fn signal(&self, process: ProcessId, signal: Signal) -> Signalled;

    /// Whether `process` still runs, comparing both its number and its
    /// start time.
    fn liveness(&self, process: ProcessId) -> Liveness {
        match self.lookup(process.pid) {
            Lookup::Found(info) if info.id.start_time == process.start_time => Liveness::Running,
            Lookup::Found(_) | Lookup::Zombie | Lookup::Missing => Liveness::Gone,
            Lookup::Unreadable => Liveness::Unknown,
        }
    }

    /// This program, as the system names it.
    fn this_process(&self) -> Option<ProcessId> {
        match self.lookup(std::process::id() as i32) {
            Lookup::Found(info) => Some(info.id),
            _ => None,
        }
    }

    /// The direct children of a process.
    fn children(&self, pid: i32) -> Vec<ProcessId> {
        self.all_pids()
            .into_iter()
            .filter_map(|child| match self.lookup(child) {
                Lookup::Found(info) if info.parent == pid && child != pid => Some(info.id),
                _ => None,
            })
            .collect()
    }

    /// Every process below `pid`: children, their children, and so on.
    fn descendants(&self, pid: i32) -> Vec<ProcessId> {
        let mut found = Vec::new();
        let mut queue = vec![pid];
        while let Some(next) = queue.pop() {
            for child in self.children(next) {
                if !found.contains(&child) {
                    queue.push(child.pid);
                    found.push(child);
                }
            }
        }
        found
    }

    /// The chain of parents above `pid`, nearest first.
    fn ancestors(&self, pid: i32) -> Vec<ProcessInfo> {
        let mut chain = Vec::new();
        let mut next = pid;
        // A loop guard: process 1 is its own root, and a bad read must not
        // spin forever.
        for _ in 0..64 {
            let Lookup::Found(info) = self.lookup(next) else {
                break;
            };
            if info.parent <= 0 || info.parent == next {
                break;
            }
            next = info.parent;
            if let Lookup::Found(parent) = self.lookup(next) {
                chain.push(parent);
            }
        }
        chain
    }

    /// Processes whose working folder is inside `dir`. Cleanup reports
    /// these instead of ending them.
    fn working_in(&self, dir: &Path) -> Vec<ProcessId> {
        self.all_pids()
            .into_iter()
            .filter(|pid| self.cwd(*pid).is_some_and(|cwd| cwd.starts_with(dir)))
            .filter_map(|pid| match self.lookup(pid) {
                Lookup::Found(info) => Some(info.id),
                _ => None,
            })
            .collect()
    }

    /// Starts a program in its own session, detached from any terminal,
    /// with its output appended to `log`. It outlives this program.
    fn spawn_detached(
        &self,
        call: &ProgramCall,
        log: Option<&Path>,
    ) -> Result<ProcessId, OutsideError> {
        let child = super::spawn_detached(call, log)?;
        let pid = child.id() as i32;
        let looked = self.lookup(pid);
        super::reap_later(child);
        match looked {
            Lookup::Found(info) => Ok(info.id),
            _ => Err(OutsideError::Unreadable {
                program: call.name(),
                detail: format!("it started as process {pid}, but its start time cannot be read"),
            }),
        }
    }

    /// Runs a program to the end, with a time limit.
    fn run(
        &self,
        call: &ProgramCall,
        stdin: Option<&[u8]>,
        limit: Option<Duration>,
    ) -> Result<ProgramOutput, OutsideError> {
        run_program(call, stdin, limit)
    }

    /// Replaces this program with another, keeping the process number and
    /// start time. Returns only if that failed.
    fn exec(&self, call: &ProgramCall) -> OutsideError {
        use std::os::unix::process::CommandExt;
        let error = call.command().exec();
        // A missing program is code 5 for the caller, like any other
        // missing tool.
        super::spawn_error(&call.name(), error)
    }
}

/// The real process list.
pub struct OsProcesses;

impl Processes for OsProcesses {
    fn lookup(&self, pid: i32) -> Lookup {
        if pid <= 0 {
            return Lookup::Missing;
        }
        sys::lookup(pid)
    }

    fn boot_time(&self) -> Option<i64> {
        sys::boot_time()
    }

    fn all_pids(&self) -> Vec<i32> {
        sys::all_pids()
    }

    fn cwd(&self, pid: i32) -> Option<PathBuf> {
        sys::cwd(pid)
    }

    fn args(&self, pid: i32) -> Option<Vec<String>> {
        sys::args(pid)
    }

    fn signal(&self, process: ProcessId, signal: Signal) -> Signalled {
        match self.liveness(process) {
            Liveness::Gone => Signalled::AlreadyGone,
            Liveness::Unknown => Signalled::NotSure,
            Liveness::Running => {
                // SAFETY: `kill` only sends a signal; it reads no memory.
                if unsafe { libc::kill(process.pid, signal.number()) } == 0 {
                    Signalled::Sent
                } else if std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH) {
                    Signalled::AlreadyGone
                } else {
                    Signalled::NotSure
                }
            }
        }
    }
}

/// Whether a process number is in use, even by a zombie. `kill` with
/// signal 0 checks without sending anything.
fn exists(pid: i32) -> bool {
    // SAFETY: signal 0 sends nothing.
    let result = unsafe { libc::kill(pid, 0) };
    result == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

#[cfg(target_os = "macos")]
fn session_of(pid: i32) -> Option<i32> {
    // SAFETY: `getsid` only reads the process table.
    let session = unsafe { libc::getsid(pid) };
    (session >= 0).then_some(session)
}

#[cfg(target_os = "macos")]
mod sys {
    //! macOS reads process facts with `proc_pidinfo` and `sysctl`.
    //! https://developer.apple.com/library/archive/documentation/System/Conceptual/ManPages_iPhoneOS/man3/sysctl.3.html

    use std::ffi::{CStr, c_void};
    use std::mem::{size_of, zeroed};
    use std::path::{Path, PathBuf};

    use super::{Lookup, ProcessId, ProcessInfo, exists, session_of};

    pub fn lookup(pid: i32) -> Lookup {
        // SAFETY: `proc_bsdinfo` is plain data, so all zeros is a valid
        // value, and `proc_pidinfo` writes at most `size` bytes into it.
        let mut info: libc::proc_bsdinfo = unsafe { zeroed() };
        let size = size_of::<libc::proc_bsdinfo>() as i32;
        let read = unsafe {
            libc::proc_pidinfo(
                pid,
                libc::PROC_PIDTBSDINFO,
                0,
                (&raw mut info).cast::<c_void>(),
                size,
            )
        };
        if read != size {
            let error = std::io::Error::last_os_error().raw_os_error();
            return match error {
                // A zombie has no details left to read, but its number is
                // still taken.
                Some(libc::ESRCH) if exists(pid) => Lookup::Zombie,
                Some(libc::ESRCH) => Lookup::Missing,
                _ if !exists(pid) => Lookup::Missing,
                _ => Lookup::Unreadable,
            };
        }
        if info.pbi_status == libc::SZOMB {
            return Lookup::Zombie;
        }
        Lookup::Found(ProcessInfo {
            id: ProcessId {
                pid,
                start_time: info.pbi_start_tvsec as i64 * 1_000_000 + info.pbi_start_tvusec as i64,
            },
            parent: info.pbi_ppid as i32,
            session: session_of(pid),
        })
    }

    pub fn boot_time() -> Option<i64> {
        // SAFETY: `timeval` is plain data, and `sysctlbyname` writes at most
        // `size` bytes into it.
        let mut boot: libc::timeval = unsafe { zeroed() };
        let mut size = size_of::<libc::timeval>();
        let found = unsafe {
            libc::sysctlbyname(
                c"kern.boottime".as_ptr(),
                (&raw mut boot).cast::<c_void>(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        (found == 0).then(|| boot.tv_sec * 1_000_000 + i64::from(boot.tv_usec))
    }

    pub fn all_pids() -> Vec<i32> {
        // Ask for room, then read. A process that starts in between is
        // missed, which is fine for a list that is only ever a moment old.
        // SAFETY: a null buffer asks only for the count.
        let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
        if count <= 0 {
            return Vec::new();
        }
        let mut pids = vec![0i32; count as usize + 64];
        let bytes = (pids.len() * size_of::<i32>()) as i32;
        // SAFETY: the buffer holds `bytes` bytes.
        let found = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast::<c_void>(), bytes) };
        pids.truncate(found.max(0) as usize);
        pids.retain(|pid| *pid > 0);
        pids
    }

    /// Asks the system with `statfs`, which reports a disk's blocks.
    /// statfs: https://developer.apple.com/library/archive/documentation/System/Conceptual/ManPages_iPhoneOS/man2/statfs.2.html
    pub fn disk_space(path: &Path) -> Option<super::DiskSpace> {
        use std::os::unix::ffi::OsStrExt;
        let text = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
        // SAFETY: plain data, filled in by `statfs` for a path that ends
        // with a zero byte.
        let mut info: libc::statfs = unsafe { zeroed() };
        if unsafe { libc::statfs(text.as_ptr(), &mut info) } != 0 {
            return None;
        }
        let block = u64::from(info.f_bsize);
        Some(super::DiskSpace {
            free: info.f_bavail.saturating_mul(block),
            total: info.f_blocks.saturating_mul(block),
        })
    }

    pub fn cwd(pid: i32) -> Option<PathBuf> {
        // SAFETY: plain data, written by `proc_pidinfo` up to `size` bytes.
        let mut info: libc::proc_vnodepathinfo = unsafe { zeroed() };
        let size = size_of::<libc::proc_vnodepathinfo>() as i32;
        let read = unsafe {
            libc::proc_pidinfo(
                pid,
                libc::PROC_PIDVNODEPATHINFO,
                0,
                (&raw mut info).cast::<c_void>(),
                size,
            )
        };
        if read != size {
            return None;
        }
        // SAFETY: the kernel ends the path with a zero byte.
        let path = unsafe { CStr::from_ptr(info.pvi_cdir.vip_path.as_ptr().cast()) };
        let path = path.to_string_lossy();
        (!path.is_empty()).then(|| PathBuf::from(path.into_owned()))
    }

    pub fn args(pid: i32) -> Option<Vec<String>> {
        // `KERN_PROCARGS2` gives the argument count, the program's path, and
        // then each argument, all ended by zero bytes.
        let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
        let mut size: usize = 0;
        // SAFETY: a null buffer asks only for the size.
        let asked = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                3,
                std::ptr::null_mut(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        if asked != 0 || size < size_of::<i32>() {
            return None;
        }
        let mut buffer = vec![0u8; size];
        // SAFETY: the buffer holds `size` bytes.
        let read = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                3,
                buffer.as_mut_ptr().cast::<c_void>(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        if read != 0 {
            return None;
        }
        buffer.truncate(size);
        let count = i32::from_ne_bytes(buffer[..4].try_into().ok()?) as usize;
        let rest = &buffer[4..];
        // Skip the program's path and the zero bytes that pad it.
        let path_end = rest.iter().position(|byte| *byte == 0)?;
        let mut rest = &rest[path_end..];
        while rest.first() == Some(&0) {
            rest = &rest[1..];
        }
        Some(
            rest.split(|byte| *byte == 0)
                .take(count)
                .map(|arg| String::from_utf8_lossy(arg).into_owned())
                .collect(),
        )
    }
}

#[cfg(not(target_os = "macos"))]
mod sys {
    //! Linux reads process facts from `/proc`. Linux is after v1, but the
    //! checks in CI run there, so the facts kiki's tests need must work.
    //! https://man7.org/linux/man-pages/man5/proc_pid_stat.5.html

    use std::path::{Path, PathBuf};

    use super::{Lookup, ProcessId, ProcessInfo, exists};

    /// Asks the system with `statvfs`, which reports a disk's blocks.
    /// https://man7.org/linux/man-pages/man3/statvfs.3.html
    pub fn disk_space(path: &Path) -> Option<super::DiskSpace> {
        use std::os::unix::ffi::OsStrExt;
        let text = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
        // SAFETY: plain data, filled in by `statvfs` for a path that ends
        // with a zero byte.
        let mut info: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(text.as_ptr(), &mut info) } != 0 {
            return None;
        }
        let block = info.f_frsize as u64;
        Some(super::DiskSpace {
            free: (info.f_bavail as u64).saturating_mul(block),
            total: (info.f_blocks as u64).saturating_mul(block),
        })
    }

    pub fn lookup(pid: i32) -> Lookup {
        let stat = match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            Ok(stat) => stat,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return if exists(pid) {
                    Lookup::Unreadable
                } else {
                    Lookup::Missing
                };
            }
            Err(_) => return Lookup::Unreadable,
        };
        // The program's name is in brackets and may hold spaces, so the
        // other fields start after the last `)`.
        let Some(after) = stat.rfind(')').map(|end| &stat[end + 1..]) else {
            return Lookup::Unreadable;
        };
        let fields: Vec<&str> = after.split_whitespace().collect();
        // Field 3 is the state, 4 the parent, 6 the session, and 22 the
        // start time, counted from 1 over the whole line.
        let field = |n: usize| fields.get(n - 3).copied();
        if field(3) == Some("Z") || field(3) == Some("X") {
            return Lookup::Zombie;
        }
        let (Some(parent), Some(session), Some(ticks)) = (
            field(4).and_then(|v| v.parse().ok()),
            field(6).and_then(|v| v.parse().ok()),
            field(22).and_then(|v| v.parse::<i64>().ok()),
        ) else {
            return Lookup::Unreadable;
        };
        let Some(boot) = boot_time() else {
            return Lookup::Unreadable;
        };
        // SAFETY: `sysconf` only reads a setting.
        let per_second = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1);
        Lookup::Found(ProcessInfo {
            id: ProcessId {
                pid,
                start_time: boot + ticks * 1_000_000 / per_second,
            },
            parent,
            session: Some(session),
        })
    }

    pub fn boot_time() -> Option<i64> {
        let stat = std::fs::read_to_string("/proc/stat").ok()?;
        let seconds: i64 = stat
            .lines()
            .find_map(|line| line.strip_prefix("btime "))?
            .trim()
            .parse()
            .ok()?;
        Some(seconds * 1_000_000)
    }

    pub fn all_pids() -> Vec<i32> {
        std::fs::read_dir("/proc")
            .map(|entries| {
                entries
                    .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn cwd(pid: i32) -> Option<PathBuf> {
        std::fs::read_link(format!("/proc/{pid}/cwd")).ok()
    }

    pub fn args(pid: i32) -> Option<Vec<String>> {
        let bytes = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
        let mut args: Vec<String> = bytes
            .split(|byte| *byte == 0)
            .map(|arg| String::from_utf8_lossy(arg).into_owned())
            .collect();
        if args.last().is_some_and(String::is_empty) {
            args.pop();
        }
        Some(args)
    }
}
