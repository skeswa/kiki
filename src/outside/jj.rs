//! jj, the version-control tool that kiki drives through its command line.
//!
//! Kiki uses the `jj` you installed instead of linking jj's code, so it
//! works with your version (`docs/reference/book/13-architecture/crates.md#stack`).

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
    fn run(&self, dir: &Path, args: &[&str]) -> Result<ProgramOutput, OutsideError>;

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
    ) -> Result<ProgramOutput, OutsideError> {
        let call = ProgramCall::new(&self.program)
            .args(["--no-pager", "--color=never"])
            .args(flags.iter().cloned())
            .args(args.iter().copied())
            .cwd(dir);
        run_program(&call, None, None)?.check("jj")
    }
}

impl Jj for JjCli {
    fn run(&self, dir: &Path, args: &[&str]) -> Result<ProgramOutput, OutsideError> {
        // Turn off jj's file-monitor helper. It would keep running in the
        // background, holding kiki's lock files open after jj ends
        // (`docs/reference/book/13-architecture/op-log-watcher.md#locks`).
        self.call(dir, &["--config=fsmonitor.backend=none".to_string()], args)
    }

    fn read_at(&self, dir: &Path, op: &str, args: &[&str]) -> Result<ProgramOutput, OutsideError> {
        self.call(
            dir,
            &[format!("--at-op={op}"), "--ignore-working-copy".to_string()],
            args,
        )
    }
}
