//! jj, the version-control tool that kiki drives through its command line.
//!
//! Kiki uses the `jj` you installed instead of linking jj's code, so it
//! works with your version (`docs/reference/book/13-architecture/crates.md#stack`).

use std::os::fd::RawFd;
use std::path::{Path, PathBuf};

use super::{OutsideError, ProgramCall, ProgramOutput, run_program};

/// A way to run jj.
pub trait Jj: Send + Sync {
    /// Runs jj in `dir`. The command may save the files on disk (a
    /// "snapshot") and change the repository.
    ///
    /// Run these only under the thread lock and the repo lock, as
    /// `docs/reference/book/13-architecture/op-log-watcher.md#reading-jj`
    /// says, and read again afterward to see what really happened.
    ///
    /// `locks` are the open lock files. jj gets its own copy of each, so
    /// if kiki dies while jj still writes, the locks stay held until jj
    /// ends too (`docs/reference/book/13-architecture/op-log-watcher.md#locks`).
    fn run(
        &self,
        dir: &Path,
        args: &[&str],
        locks: &[RawFd],
    ) -> Result<ProgramOutput, OutsideError>;

    /// Reads the repository as it was at operation `op`, without saving
    /// the files on disk: `jj --at-op=<op> --ignore-working-copy <args>`.
    ///
    /// Naming one exact operation means every answer comes from the same
    /// moment. Such reads change nothing (measured on jj 0.46.0).
    fn read_at(&self, dir: &Path, op: &str, args: &[&str]) -> Result<ProgramOutput, OutsideError>;
}

/// The `jj` program.
pub struct JjCli {
    program: PathBuf,
}

impl JjCli {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        JjCli {
            program: program.into(),
        }
    }

    fn call(
        &self,
        dir: &Path,
        flags: &[String],
        args: &[&str],
        locks: &[RawFd],
    ) -> Result<ProgramOutput, OutsideError> {
        let call = ProgramCall::new(&self.program)
            .args(["--no-pager", "--color=never"])
            .args(flags.iter().cloned())
            .args(args.iter().copied())
            .cwd(dir)
            .keep_open(locks);
        run_program(&call, None, None)?.check("jj")
    }
}

impl Jj for JjCli {
    fn run(
        &self,
        dir: &Path,
        args: &[&str],
        locks: &[RawFd],
    ) -> Result<ProgramOutput, OutsideError> {
        // Turn off jj's file-monitor helper. It would keep running in the
        // background, holding kiki's lock files open after jj ends
        // (`docs/reference/book/13-architecture/op-log-watcher.md#locks`).
        self.call(
            dir,
            &["--config=fsmonitor.backend=none".to_string()],
            args,
            locks,
        )
    }

    fn read_at(&self, dir: &Path, op: &str, args: &[&str]) -> Result<ProgramOutput, OutsideError> {
        self.call(
            dir,
            &[format!("--at-op={op}"), "--ignore-working-copy".to_string()],
            args,
            &[],
        )
    }
}

/// The folder that lists jj's newest operations (its operation "heads")
/// for the repository that holds `dir`, or `None` if no repository does.
///
/// Like Git, jj marks a repository with a hidden folder, `.jj`, at its top.
/// So kiki looks in `dir` and then in each folder above it. In the main
/// folder, `.jj/repo` is a folder. In an added workspace it is a small file
/// that holds the main one's path, written relative to that `.jj` folder.
///
/// This reads jj's own file layout, because jj 0.46.0 has no command that
/// lists every head without changing the repository. See
/// `docs/reference/book/13-architecture/op-log-watcher.md#reading-jj`.
pub fn op_heads_dir(dir: &Path) -> Option<PathBuf> {
    let dot_jj = dir
        .ancestors()
        .map(|folder| folder.join(".jj"))
        .find(|candidate| candidate.is_dir())?;
    let pointer = dot_jj.join("repo");
    let repo = if pointer.is_dir() {
        pointer
    } else {
        let text = std::fs::read_to_string(&pointer).ok()?;
        // `join` keeps an absolute path as it is.
        dot_jj.join(text.trim())
    };
    Some(repo.join("op_heads").join("heads"))
}

/// Where a folder sits in a jj repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// The folder that holds the nearest `.jj`: the main folder, or an
    /// added workspace.
    pub workspace: PathBuf,
    /// The repository's main folder, the one `jj git init` made.
    pub main: PathBuf,
}

/// Finds the workspace and the main folder of the jj repository that holds
/// `dir`, with links resolved, or `None` if no repository does.
///
/// Like [`op_heads_dir`], it reads jj's file layout and runs no jj. In an
/// added workspace, `.jj/repo` holds the path of the main folder's
/// `.jj/repo`, so the main folder is two levels above that.
pub fn place(dir: &Path) -> Option<Place> {
    let workspace = dir
        .ancestors()
        .find(|folder| folder.join(".jj").is_dir())?
        .to_path_buf();
    let pointer = workspace.join(".jj").join("repo");
    let repo = if pointer.is_dir() {
        pointer
    } else {
        let text = std::fs::read_to_string(&pointer).ok()?;
        workspace.join(".jj").join(text.trim())
    };
    let repo = std::fs::canonicalize(repo).ok()?;
    let main = repo.parent()?.parent()?.to_path_buf();
    let workspace = std::fs::canonicalize(&workspace).unwrap_or(workspace);
    Some(Place { workspace, main })
}

/// The ids of jj's newest operations (its operation "heads"), one for each
/// file in the `heads` folder, sorted.
///
/// There is usually one. Two jj commands that ran at the same moment can
/// leave two, until the next jj command joins them.
///
/// On jj 0.46.0 no command lists every head without changing the repo, so
/// this one read depends on jj's own file layout. Anything unexpected makes
/// the repo unreadable instead of being guessed at
/// (`docs/reference/book/13-architecture/op-log-watcher.md#reading-jj`).
/// The error is one plain sentence for a person.
pub fn list_op_heads(heads: &Path) -> Result<Vec<String>, String> {
    let entries = std::fs::read_dir(heads).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            format!("jj's operation heads folder {} is missing", heads.display())
        } else {
            format!("could not list {}: {error}", heads.display())
        }
    })?;
    let mut ids = Vec::new();
    for entry in entries {
        let entry =
            entry.map_err(|error| format!("could not list {}: {error}", heads.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_file = entry.file_type().is_ok_and(|kind| kind.is_file());
        let is_id = !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_hexdigit());
        if !is_file || !is_id {
            return Err(format!(
                "jj's operation heads folder {} holds {name:?}, which kiki does not expect",
                heads.display()
            ));
        }
        ids.push(name);
    }
    ids.sort();
    Ok(ids)
}
