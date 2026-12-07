//! Kiki's file locks: one for each thread, one for each repo, and one for
//! the watcher.
//!
//! A [lock] is like the key to a one-person room: whoever holds it goes in,
//! and everyone else waits. Kiki's locks are files in `<state>/locks/`,
//! taken with [`flock`]. The operating system lets go of one when the last
//! program that has the file open ends. So a crash never leaves a lock
//! behind, and locks are never used to find interrupted work: the
//! [operations journal](super) does that.
//!
//! The rules are in `docs/reference/book/13-architecture/op-log-watcher.md#locks`:
//!
//! 1. thread locks first, from ancestor to descendant, and by `thread_id`
//!    at the same depth;
//! 2. then the one repo lock, only for a short run of jj commands;
//! 3. then a short database write.
//!
//! Taking locks in one order means two programs can never each hold what
//! the other wants and wait forever (a [deadlock]). [`Held`] refuses a lock
//! taken out of order, so a mistake shows up as an error, not a hang.
//!
//! [lock]: https://en.wikipedia.org/wiki/Lock_(computer_science)
//! [`flock`]: https://man7.org/linux/man-pages/man2/flock.2.html
//! [deadlock]: https://en.wikipedia.org/wiki/Deadlock

use std::fs::{File, OpenOptions};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::failure::Failure;

/// How long catch-up tries for a lock before it skips that thread or repo.
pub const CATCH_UP_WAIT: Duration = Duration::from_millis(200);

/// How long a command whose own action needs a lock tries, before it ends
/// with exit code 6.
pub const COMMAND_WAIT: Duration = Duration::from_secs(30);

/// How often a waiting caller tries the lock again.
const RETRY_EVERY: Duration = Duration::from_millis(5);

/// The folder of lock files.
#[derive(Debug, Clone)]
pub struct Locks {
    dir: PathBuf,
}

impl Locks {
    /// The locks in `<state_dir>/locks`.
    pub fn new(state_dir: &Path) -> Locks {
        Locks {
            dir: state_dir.join("locks"),
        }
    }

    /// The lock file of one thread.
    pub fn thread_path(&self, thread_id: &str) -> PathBuf {
        self.dir.join(format!("thread-{thread_id}.lock"))
    }

    /// The lock file of one repo.
    pub fn repo_path(&self, repo_id: &str) -> PathBuf {
        self.dir.join(format!("repo-{repo_id}.lock"))
    }

    /// The watcher's lock file. The one running watcher holds it.
    pub fn watch_path(&self) -> PathBuf {
        self.dir.join("watch.lock")
    }

    /// The lock for starting the dedicated Rex server. Kiki takes it only
    /// while it holds no other lock, so it stands outside the order below
    /// (`docs/reference/book/13-architecture/terminal-runtime.md#the-dedicated-server`).
    pub fn rex_path(&self) -> PathBuf {
        self.dir.join("rex.lock")
    }

    /// Takes the lock on `path`, trying until `wait` has passed.
    ///
    /// Lock files are never deleted. If one were, two callers could each
    /// lock a different file under the same name and both go in.
    pub fn take(&self, path: &Path, wait: Duration) -> Result<File, Taken> {
        std::fs::create_dir_all(&self.dir).map_err(|error| Taken::Failed(io(path, error)))?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(path)
            .map_err(|error| Taken::Failed(io(path, error)))?;
        let deadline = Instant::now() + wait;
        loop {
            // SAFETY: `flock` only changes the lock on this open file.
            let done = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
            if done == 0 {
                return Ok(file);
            }
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() != Some(libc::EWOULDBLOCK) {
                return Err(Taken::Failed(io(path, error)));
            }
            if Instant::now() >= deadline {
                return Err(Taken::Busy);
            }
            std::thread::sleep(RETRY_EVERY);
        }
    }
}

/// Why a lock was not taken.
#[derive(Debug)]
pub enum Taken {
    /// Someone else holds it, and the wait ran out.
    Busy,
    /// The lock file could not be opened or locked.
    Failed(Failure),
}

/// The locks one action holds, taken in the one allowed order.
///
/// Dropping it closes the files, which frees the locks.
pub struct Held {
    locks: Locks,
    /// Each held thread lock, with its depth and id, in the order taken.
    threads: Vec<(usize, String, File)>,
    repo: Option<(String, File)>,
}

impl Held {
    pub fn new(locks: &Locks) -> Held {
        Held {
            locks: locks.clone(),
            threads: Vec::new(),
            repo: None,
        }
    }

    /// Takes a thread's lock. `depth` is the number of ancestors the
    /// thread has: 0 for a root thread.
    ///
    /// Locks must come from ancestor to descendant, and by id at one depth,
    /// and before the repo lock. Anything else is a bug in kiki, and fails.
    pub fn thread(&mut self, thread_id: &str, depth: usize, wait: Duration) -> Result<(), Taken> {
        if self.threads.iter().any(|(_, id, _)| id == thread_id) {
            return Ok(());
        }
        let in_order = self.repo.is_none()
            && self
                .threads
                .last()
                .is_none_or(|(d, id, _)| (*d, id.as_str()) < (depth, thread_id));
        if !in_order {
            return Err(Taken::Failed(Failure::failed(
                "lock_order",
                format!("kiki tried to lock thread {thread_id} out of order; this is a bug"),
            )));
        }
        let file = self.locks.take(&self.locks.thread_path(thread_id), wait)?;
        self.threads.push((depth, thread_id.to_string(), file));
        Ok(())
    }

    /// Takes the repo lock, after any thread locks. Hold it only for a short
    /// run of jj commands, never while waiting for an agent or a person.
    pub fn repo(&mut self, repo_id: &str, wait: Duration) -> Result<(), Taken> {
        match &self.repo {
            Some((held, _)) if held == repo_id => return Ok(()),
            Some((held, _)) => {
                return Err(Taken::Failed(Failure::failed(
                    "lock_order",
                    format!(
                        "kiki tried to lock repo {repo_id} while holding repo {held}; this is a bug"
                    ),
                )));
            }
            None => {}
        }
        let file = self.locks.take(&self.locks.repo_path(repo_id), wait)?;
        self.repo = Some((repo_id.to_string(), file));
        Ok(())
    }

    /// Lets go of the repo lock and keeps the thread locks.
    pub fn release_repo(&mut self) {
        self.repo = None;
    }

    /// The open lock files, for a jj command that changes something. jj
    /// keeps them open, so the locks last until it ends, even if kiki dies
    /// first.
    pub fn fds(&self) -> Vec<RawFd> {
        self.threads
            .iter()
            .map(|(_, _, file)| file.as_raw_fd())
            .chain(self.repo.iter().map(|(_, file)| file.as_raw_fd()))
            .collect()
    }
}

fn io(path: &Path, error: std::io::Error) -> Failure {
    Failure::failed(
        "lock",
        format!("could not lock {}: {error}", path.display()),
    )
}
