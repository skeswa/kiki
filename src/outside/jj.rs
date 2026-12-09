//! jj, the version-control tool that kiki drives through its command line.
//!
//! Kiki uses the `jj` you installed instead of linking jj's code, so it
//! works with your version (`docs/reference/book/13-architecture/crates.md#stack`).

use std::collections::HashMap;
use std::os::fd::RawFd;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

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

/// Starts one jj call and waits for it to end. The shipped `kk` runs the
/// call as it is. The test program first makes it predictable (see
/// `outside::fake::jj`, built only for tests).
pub type Runner = Box<dyn Fn(&ProgramCall) -> Result<ProgramOutput, OutsideError> + Send + Sync>;

/// The `jj` program.
pub struct JjCli {
    program: PathBuf,
    runner: Runner,
    /// Each successful [`Jj::read_at`] answer, by folder, operation, and
    /// arguments, for the rest of this run. See [`JjCli::read_at`].
    reads: Mutex<HashMap<ReadKey, ProgramOutput>>,
}

/// The most answers a [`JjCli`] keeps. One command makes far fewer reads.
const MAX_READS: usize = 256;

/// What a [`Jj::read_at`] answer depends on: the folder, which names the
/// workspace that `@` means, the operation, and the arguments.
type ReadKey = (PathBuf, String, Vec<String>);

impl JjCli {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        JjCli {
            program: program.into(),
            runner: Box::new(|call| run_program(call, None, None)),
            reads: Mutex::new(HashMap::new()),
        }
    }

    /// Starts each call with `runner` instead.
    pub fn with_runner(mut self, runner: Runner) -> Self {
        self.runner = runner;
        self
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
        (self.runner)(&call)?.check("jj")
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

    /// Asks jj once for each question. An operation never changes, and
    /// the read ignores the files on disk, so the same read gives the same
    /// answer for as long as the operation exists. Like a page of a printed
    /// book, it can be looked up once and remembered. A failure is not
    /// kept, so the next try asks jj again.
    fn read_at(&self, dir: &Path, op: &str, args: &[&str]) -> Result<ProgramOutput, OutsideError> {
        let key: ReadKey = (
            dir.to_path_buf(),
            op.to_string(),
            args.iter().map(|arg| arg.to_string()).collect(),
        );
        if let Some(known) = self
            .reads
            .lock()
            .ok()
            .and_then(|reads| reads.get(&key).cloned())
        {
            return Ok(known);
        }
        let output = self.call(
            dir,
            &[format!("--at-op={op}"), "--ignore-working-copy".to_string()],
            args,
            &[],
        )?;
        if let Ok(mut reads) = self.reads.lock() {
            // `kk watch` runs for hours and reads at each new operation, so
            // it starts over now and then instead of keeping every answer.
            if reads.len() >= MAX_READS {
                reads.clear();
            }
            reads.insert(key, output.clone());
        }
        Ok(output)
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
    let (_, repo) = dot_jj_repo(dir)?;
    Some(repo.join("op_heads").join("heads"))
}

/// Finds the nearest folder at or above `dir` that holds `.jj`, and the
/// shared `.jj/repo` folder it points to. Neither has its links resolved.
fn dot_jj_repo(dir: &Path) -> Option<(PathBuf, PathBuf)> {
    let workspace = dir
        .ancestors()
        .find(|folder| folder.join(".jj").is_dir())?
        .to_path_buf();
    let pointer = workspace.join(".jj").join("repo");
    let repo = if pointer.is_dir() {
        pointer
    } else {
        let text = std::fs::read_to_string(&pointer).ok()?;
        // `join` keeps an absolute path as it is.
        workspace.join(".jj").join(text.trim())
    };
    Some((workspace, repo))
}

/// The jj operation at which a workspace's files were last written or
/// saved, or `None` if kiki cannot read it.
///
/// jj keeps it in `.jj/working_copy/checkout`, a small file in the
/// [Protocol Buffers] format, where field 2 holds the operation id. jj
/// compares it with the repo to tell that a workspace is [stale]: like a
/// bookmark left in an old copy of a book, it shows which version the
/// folder's files came from. jj 0.46.0 has no command that reads it
/// without saving the files first, so kiki reads the file, as
/// [`op_heads_dir`] does.
///
/// [Protocol Buffers]: https://protobuf.dev/programming-guides/encoding/
/// [stale]: https://docs.jj-vcs.dev/latest/working-copy/#stale-working-copy
pub fn checkout_operation(workspace: &Path) -> Option<String> {
    let bytes = std::fs::read(workspace.join(".jj").join("working_copy").join("checkout")).ok()?;
    let mut at = 0;
    let varint = |at: &mut usize| -> Option<u64> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = *bytes.get(*at)?;
            *at += 1;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    };
    while at < bytes.len() {
        let key = varint(&mut at)?;
        let (field, wire) = (key >> 3, key & 7);
        match wire {
            0 => {
                varint(&mut at)?;
            }
            2 => {
                let len = usize::try_from(varint(&mut at)?).ok()?;
                let value = bytes.get(at..at.checked_add(len)?)?;
                at += len;
                if field == 2 {
                    return (!value.is_empty())
                        .then(|| value.iter().map(|byte| format!("{byte:02x}")).collect());
                }
            }
            // Fixed-size fields: jj writes none, so the file is not one
            // kiki knows.
            _ => return None,
        }
    }
    None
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
    let (workspace, repo) = dot_jj_repo(dir)?;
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

/// The line where jj starts listing new files too large to save. jj prints
/// it as a warning on standard error after any [snapshot](https://docs.jj-vcs.dev/latest/working-copy/),
/// and still exits with 0 (measured on jj 0.46.0).
const REFUSED_HEADER: &str = "Refused to snapshot some files:";

/// The part of each refused line that follows the file's own size, as in
/// `big.bin: 2.0MiB (2097152 bytes); the maximum size allowed is 1.0MiB (1048576 bytes)`.
const REFUSED_LIMIT: &str = "; the maximum size allowed is ";

/// The heading of `jj status`'s list of files that jj does not track and
/// does not ignore.
const UNTRACKED_HEADER: &str = "Untracked paths:";

/// What one `jj status` run said about files it did not save.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Unsaved {
    /// The files, relative to the workspace folder, sorted.
    pub paths: Vec<String>,
    /// The size in bytes of the largest file that jj refused because it
    /// was too large: the smallest `snapshot.max-new-file-size` that would
    /// save them all. `None` if jj refused none for size.
    pub largest: Option<u64>,
}

/// The files that one `jj status` run did not save and that are not
/// ignored: kiki's **unsaved files**
/// (`docs/reference/book/02-invariants.md#unsaved-files`). Paths are
/// relative to `root`, the workspace folder where jj ran, and sorted.
///
/// jj tells of them in two places, and kiki reads both
/// (`docs/reference/book/05-cascade.md#saving-before-moving`):
///
/// - The "Refused to snapshot" warning on standard error names each new
///   file above `snapshot.max-new-file-size`, one per line.
/// - The "Untracked paths" list on standard output also names files that
///   `snapshot.auto-track` told jj not to track. When every file in a
///   folder is untracked, jj names only the folder, as `drafts/`.
///
/// A folder in the second list that holds a refused file is left out,
/// because the refused file already names it. Known gap: with a custom
/// `auto-track`, that folder could also hold an untracked small file that
/// goes unnamed. The thread still has unsaved files, so every refusal
/// still happens.
///
/// A file name may hold a line break. In the warning, a line that does not
/// yet end like a refused line goes on to the next one. In the list, a
/// name that does not exist under `root` was cut at a line break, and the
/// warning names that file in full.
///
/// A warning that kiki cannot read is an error, not an empty answer. So a
/// change in jj's wording can never make an unsaved file look saved. The
/// error is one plain sentence for a person.
pub fn unsaved_files(root: &Path, stdout: &str, stderr: &str) -> Result<Unsaved, String> {
    let mut refused = std::collections::BTreeSet::new();
    let mut largest = None;
    let mut lines = stderr.split('\n').peekable();
    while let Some(line) = lines.next() {
        if !line.trim_end().ends_with(REFUSED_HEADER) {
            continue;
        }
        let before = refused.len();
        // Each file's line starts with two spaces. The hint that follows
        // starts with `Hint:`, which ends the list.
        while let Some(next) = lines.next_if(|next| next.starts_with("  ")) {
            let mut entry = next[2..].to_string();
            while !(entry.contains(REFUSED_LIMIT) && entry.trim_end().ends_with(" bytes)")) {
                let Some(more) = lines.next() else {
                    return Err(format!(
                        "could not read jj's warning about a file it refused to save: {entry:?}"
                    ));
                };
                entry.push('\n');
                entry.push_str(more);
            }
            let (path, size) = refused_entry(&entry).ok_or_else(|| {
                format!("could not read jj's warning about a file it refused to save: {entry:?}")
            })?;
            refused.insert(path);
            largest = largest.max(Some(size));
        }
        if refused.len() == before {
            return Err(
                "jj warned that it refused to save some files, but kiki could not read which"
                    .to_string(),
            );
        }
    }

    let mut unsaved = refused.clone();
    // After the heading, every line that starts with `? ` names a path.
    // No later part of `jj status` starts that way, and a line without it
    // is either another part or the rest of a name with a line break.
    let listed = stdout
        .split_once(&format!("\n{UNTRACKED_HEADER}\n"))
        .or_else(|| {
            stdout
                .strip_prefix(&format!("{UNTRACKED_HEADER}\n"))
                .map(|rest| ("", rest))
        })
        .map_or("", |(_, rest)| rest);
    for name in listed
        .split('\n')
        .filter_map(|line| line.strip_prefix("? "))
    {
        let covered = refused.contains(name)
            || (name.ends_with('/') && refused.iter().any(|file| file.starts_with(name)));
        if !covered && root.join(name).symlink_metadata().is_ok() {
            unsaved.insert(name.to_string());
        }
    }
    Ok(Unsaved {
        paths: unsaved.into_iter().collect(),
        largest,
    })
}

/// The path and size in one refused line, such as `big.bin` and 2097152 in
/// `big.bin: 2.0MiB (2097152 bytes); the maximum size allowed is …`. It
/// reads from the end, because the name itself may hold `: ` or ` (`.
fn refused_entry(entry: &str) -> Option<(String, u64)> {
    let own = &entry[..entry.rfind(REFUSED_LIMIT)?];
    let open = own.rfind(" (")?;
    let size = own[open + 2..].strip_suffix(" bytes)")?.parse().ok()?;
    let own = &own[..open];
    let path = &own[..own.rfind(": ")?];
    (!path.is_empty()).then(|| (path.to_string(), size))
}
