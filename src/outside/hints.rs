//! Wakes the watcher when something outside kiki may have changed: a jj
//! operation head, the database, a harness process, or a Rex event.
//!
//! Every wake is only a hint, like a doorbell: it says "go and look", not
//! what changed. Catch-up then compares the world with the database. So a
//! lost or doubled hint does no harm
//! (`docs/reference/book/13-architecture/op-log-watcher.md#the-watcher`).
//!
//! On macOS this uses [kqueue], the system's way to sleep until a folder,
//! a file, or a process changes. Elsewhere, such as the Linux machines that
//! run the project's automatic checks (CI), it looks at the same things
//! every 20 ms instead.
//!
//! [kqueue]: https://man.freebsd.org/cgi/man.cgi?query=kqueue

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// What woke the watcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Hint {
    /// A repo's folder of jj operation heads changed.
    OpHeads,
    /// The database file changed. It may be the watcher's own write; the
    /// watcher checks.
    Database,
    /// A watched process ended.
    Process,
    /// Rex sent an event, or another thread of the watcher poked it.
    Rex,
}

impl Hint {
    pub fn as_str(self) -> &'static str {
        match self {
            Hint::OpHeads => "op_heads",
            Hint::Database => "database",
            Hint::Process => "process",
            Hint::Rex => "rex",
        }
    }
}

/// What to watch. Each call to [`Hints::watch`] replaces the last set.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Watches {
    /// Folders of operation heads, one for each repo.
    pub op_heads: Vec<PathBuf>,
    /// The database's files and folder.
    pub database: Vec<PathBuf>,
    /// Process numbers of harnesses and the Rex server.
    pub processes: Vec<i32>,
}

/// Lets another thread wake [`Hints::wait`] with [`Hint::Rex`].
#[derive(Clone)]
pub struct Poker {
    write: Arc<OwnedFd>,
}

impl Poker {
    pub fn poke(&self) {
        // The pipe never blocks. If it is full, a wake is waiting already.
        // SAFETY: writes one byte from a local into an open pipe.
        unsafe {
            libc::write(self.write.as_raw_fd(), [1u8].as_ptr().cast(), 1);
        }
    }
}

/// The watcher's doorbell.
pub struct Hints {
    read: OwnedFd,
    write: Arc<OwnedFd>,
    backend: backend::Backend,
}

impl Hints {
    pub fn new() -> std::io::Result<Hints> {
        let mut fds = [0; 2];
        // SAFETY: `pipe` fills in two new file numbers.
        if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        for fd in fds {
            // SAFETY: changes flags on a pipe this function just made.
            unsafe {
                libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
                let flags = libc::fcntl(fd, libc::F_GETFL);
                libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
            }
        }
        // SAFETY: both numbers are open and owned by nothing else.
        let (read, write) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        let backend = backend::Backend::new(read.as_raw_fd())?;
        Ok(Hints {
            read,
            write: Arc::new(write),
            backend,
        })
    }

    pub fn poker(&self) -> Poker {
        Poker {
            write: Arc::clone(&self.write),
        }
    }

    /// Replaces what is watched. A process that has already ended gives a
    /// [`Hint::Process`] at the next wait.
    pub fn watch(&mut self, watches: &Watches) {
        self.backend.watch(watches);
    }

    /// Sleeps until a hint arrives or `limit` passes, and returns the hints,
    /// each once.
    pub fn wait(&mut self, limit: Duration) -> Vec<Hint> {
        let mut hints = self.backend.wait(limit);
        if hints.contains(&Hint::Rex) {
            self.drain();
        }
        hints.sort();
        hints.dedup();
        hints
    }

    fn drain(&self) {
        let mut buffer = [0u8; 64];
        // SAFETY: reads into a local buffer from a pipe that never blocks.
        while unsafe {
            libc::read(
                self.read.as_raw_fd(),
                buffer.as_mut_ptr().cast(),
                buffer.len(),
            )
        } > 0
        {}
    }
}

#[cfg(target_os = "macos")]
mod backend {
    use std::collections::HashMap;
    use std::ffi::CString;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
    use std::os::unix::ffi::OsStrExt;
    use std::path::PathBuf;
    use std::time::Duration;

    use super::{Hint, Watches};

    /// Each kind of hint rides on its event as a small number.
    const REX: usize = 0;
    const OP_HEADS: usize = 1;
    const DATABASE: usize = 2;
    const PROCESS: usize = 3;

    pub struct Backend {
        queue: OwnedFd,
        /// Open folders and files, each watched while it stays open.
        /// Closing one removes its watch.
        open: HashMap<(usize, PathBuf), OwnedFd>,
        processes: Vec<i32>,
        /// Processes that had already ended when watched.
        ended: bool,
    }

    impl Backend {
        pub fn new(pipe: RawFd) -> std::io::Result<Backend> {
            // SAFETY: `kqueue` returns a new file number or -1.
            let queue = unsafe { libc::kqueue() };
            if queue < 0 {
                return Err(std::io::Error::last_os_error());
            }
            // SAFETY: the number is new and owned by nothing else.
            let queue = unsafe { OwnedFd::from_raw_fd(queue) };
            // SAFETY: marks a file number this function owns.
            unsafe {
                libc::fcntl(queue.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC);
            }
            let backend = Backend {
                queue,
                open: HashMap::new(),
                processes: Vec::new(),
                ended: false,
            };
            backend.change(pipe as usize, libc::EVFILT_READ, libc::EV_ADD, 0, REX)?;
            Ok(backend)
        }

        fn change(
            &self,
            ident: usize,
            filter: i16,
            flags: u16,
            fflags: u32,
            kind: usize,
        ) -> std::io::Result<()> {
            let event = libc::kevent {
                ident,
                filter,
                flags,
                fflags,
                data: 0,
                udata: kind as *mut libc::c_void,
            };
            // SAFETY: passes one change and asks for no events back.
            let done = unsafe {
                libc::kevent(
                    self.queue.as_raw_fd(),
                    &event,
                    1,
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null(),
                )
            };
            if done < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        }

        pub fn watch(&mut self, watches: &Watches) {
            let wanted: Vec<(usize, PathBuf)> = watches
                .op_heads
                .iter()
                .map(|path| (OP_HEADS, path.clone()))
                .chain(watches.database.iter().map(|path| (DATABASE, path.clone())))
                .collect();
            self.open.retain(|key, _| wanted.contains(key));
            for key in wanted {
                if self.open.contains_key(&key) {
                    continue;
                }
                let Ok(path) = CString::new(key.1.as_os_str().as_bytes()) else {
                    continue;
                };
                // `O_EVTONLY` opens a file only to watch it, so a watched
                // folder can still be deleted or unmounted.
                // SAFETY: opens a path from a valid C string.
                let fd = unsafe { libc::open(path.as_ptr(), libc::O_EVTONLY | libc::O_CLOEXEC) };
                if fd < 0 {
                    continue;
                }
                // SAFETY: the number is new and owned by nothing else.
                let fd = unsafe { OwnedFd::from_raw_fd(fd) };
                let flags = libc::NOTE_WRITE
                    | libc::NOTE_EXTEND
                    | libc::NOTE_DELETE
                    | libc::NOTE_RENAME
                    | libc::NOTE_ATTRIB;
                if self
                    .change(
                        fd.as_raw_fd() as usize,
                        libc::EVFILT_VNODE,
                        libc::EV_ADD | libc::EV_CLEAR,
                        flags,
                        key.0,
                    )
                    .is_ok()
                {
                    self.open.insert(key, fd);
                }
            }

            for pid in &self.processes {
                if !watches.processes.contains(pid) {
                    let _ = self.change(*pid as usize, libc::EVFILT_PROC, libc::EV_DELETE, 0, 0);
                }
            }
            for pid in &watches.processes {
                if self.processes.contains(pid) || *pid <= 0 {
                    continue;
                }
                let added = self.change(
                    *pid as usize,
                    libc::EVFILT_PROC,
                    libc::EV_ADD | libc::EV_ONESHOT,
                    libc::NOTE_EXIT,
                    PROCESS,
                );
                if added.is_err() {
                    // Most often the process has ended already.
                    self.ended = true;
                }
            }
            self.processes = watches.processes.clone();
        }

        pub fn wait(&mut self, limit: Duration) -> Vec<Hint> {
            let mut hints = Vec::new();
            if std::mem::take(&mut self.ended) {
                hints.push(Hint::Process);
            }
            let timeout = if hints.is_empty() {
                limit
            } else {
                Duration::ZERO
            };
            let timeout = libc::timespec {
                tv_sec: timeout.as_secs() as libc::time_t,
                tv_nsec: timeout.subsec_nanos() as libc::c_long,
            };
            // SAFETY: `kevent` writes at most `events.len()` plain structs.
            let mut events: [libc::kevent; 32] = unsafe { std::mem::zeroed() };
            let count = unsafe {
                libc::kevent(
                    self.queue.as_raw_fd(),
                    std::ptr::null(),
                    0,
                    events.as_mut_ptr(),
                    events.len() as i32,
                    &timeout,
                )
            };
            for event in events.iter().take(count.max(0) as usize) {
                hints.push(match event.udata as usize {
                    REX => Hint::Rex,
                    OP_HEADS => Hint::OpHeads,
                    DATABASE => Hint::Database,
                    _ => {
                        let pid = event.ident as i32;
                        self.processes.retain(|watched| *watched != pid);
                        Hint::Process
                    }
                });
            }
            hints
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod backend {
    use std::os::fd::RawFd;
    use std::path::Path;
    use std::time::{Duration, Instant, SystemTime};

    use super::{Hint, Watches};

    /// How often to look again.
    const LOOK_EVERY: Duration = Duration::from_millis(20);

    /// What was last seen, to compare with what is there now.
    #[derive(PartialEq, Eq, Default)]
    struct Seen {
        op_heads: Vec<Vec<String>>,
        database: Vec<Option<(u64, Option<SystemTime>)>>,
        processes: Vec<bool>,
    }

    pub struct Backend {
        pipe: RawFd,
        watches: Watches,
        seen: Seen,
    }

    impl Backend {
        pub fn new(pipe: RawFd) -> std::io::Result<Backend> {
            Ok(Backend {
                pipe,
                watches: Watches::default(),
                seen: Seen::default(),
            })
        }

        pub fn watch(&mut self, watches: &Watches) {
            let mut seen = look(watches);
            for (at, pid) in watches.processes.iter().enumerate() {
                // A process watched before keeps what was seen of it, so
                // an end between two looks is not lost. A new one that has
                // ended already counts as seen alive, so the next wait
                // reports its end once.
                let before = self
                    .watches
                    .processes
                    .iter()
                    .position(|old| old == pid)
                    .and_then(|old| self.seen.processes.get(old).copied());
                seen.processes[at] = before.unwrap_or(true);
            }
            self.watches = watches.clone();
            self.seen = seen;
        }

        pub fn wait(&mut self, limit: Duration) -> Vec<Hint> {
            let deadline = Instant::now() + limit;
            loop {
                let mut hints = Vec::new();
                let now = look(&self.watches);
                if now.op_heads != self.seen.op_heads {
                    hints.push(Hint::OpHeads);
                }
                if now.database != self.seen.database {
                    hints.push(Hint::Database);
                }
                if now.processes != self.seen.processes {
                    hints.push(Hint::Process);
                }
                self.seen = now;
                let left = deadline.saturating_duration_since(Instant::now());
                let mut poll = libc::pollfd {
                    fd: self.pipe,
                    events: libc::POLLIN,
                    revents: 0,
                };
                let slice = if hints.is_empty() {
                    left.min(LOOK_EVERY)
                } else {
                    Duration::ZERO
                };
                // SAFETY: polls one pipe that this program owns.
                let ready = unsafe { libc::poll(&mut poll, 1, slice.as_millis() as i32) };
                if ready > 0 {
                    hints.push(Hint::Rex);
                }
                if !hints.is_empty() || Instant::now() >= deadline {
                    return hints;
                }
            }
        }
    }

    fn look(watches: &Watches) -> Seen {
        Seen {
            op_heads: watches
                .op_heads
                .iter()
                .map(|dir| names(dir.as_path()))
                .collect(),
            database: watches
                .database
                .iter()
                .map(|path| {
                    std::fs::metadata(path)
                        .ok()
                        .map(|meta| (meta.len(), meta.modified().ok()))
                })
                .collect(),
            processes: watches
                .processes
                .iter()
                // SAFETY: signal 0 only asks whether the process exists.
                .map(|pid| *pid > 0 && unsafe { libc::kill(*pid, 0) } == 0)
                .collect(),
        }
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .map(|entries| {
                entries
                    .filter_map(|entry| {
                        Some(entry.ok()?.file_name().to_string_lossy().into_owned())
                    })
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }
}
