//! Starts the watcher, `kk watch`, as a program of its own in the
//! background. See
//! `docs/reference/book/13-architecture/op-log-watcher.md#starting-and-stopping-the-watcher`.

use super::{OsProcesses, OutsideError, ProcessId, Processes, ProgramCall};

/// A way to start the watcher.
pub trait Starter: Send + Sync {
    /// Starts `kk watch` in the background. Returns its process, or `None`
    /// if this starter chose not to start one.
    fn start(&self) -> Result<Option<ProcessId>, OutsideError>;
}

/// Starts this same program as `kk watch`.
pub struct StartWatcher;

impl Starter for StartWatcher {
    fn start(&self) -> Result<Option<ProcessId>, OutsideError> {
        spawn_watcher().map(Some)
    }
}

/// Starts `<this program> watch`, detached: in its own session, in `/`,
/// with no terminal, and with every file it would inherit closed.
///
/// It runs as this program's file on disk, so a watcher started after an
/// upgrade runs the new kiki.
pub fn spawn_watcher() -> Result<ProcessId, OutsideError> {
    let program = std::env::current_exe().map_err(|error| OutsideError::Io {
        program: "kk".to_string(),
        error,
    })?;
    let mut call = ProgramCall::new(program)
        .arg("watch")
        .cwd("/")
        // A hook inside an agent starts it, but the watcher is nobody's
        // agent.
        .remove("KIKI_THREAD");
    call.close_inherited = true;
    OsProcesses.spawn_detached(&call, None)
}
