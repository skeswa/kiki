//! Notifications for attention events.
//!
//! The watcher sends them. The providers are described in
//! `docs/reference/book/12-observability.md#notifications`.

use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;

use super::{OutsideError, ProgramCall, run_program};

/// How loud a notification is. A `silent` event sends none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotifyLevel {
    /// With a sound.
    Loud,
    /// Without a sound.
    Soft,
}

/// One notification about one event.
#[derive(Debug, Clone)]
pub struct Notification {
    pub level: NotifyLevel,
    /// A short title, such as the thread's name.
    pub title: String,
    /// One plain sentence.
    pub body: String,
    /// The event as `kk events --json` prints it. A notification command
    /// gets this on its standard input.
    pub event: Value,
}

/// A way to tell the owner something.
pub trait Notifier: Send + Sync {
    fn notify(&self, notification: &Notification) -> Result<(), OutsideError>;
}

/// A notification program gets 10 seconds, then kiki stops it.
const COMMAND_LIMIT: Duration = Duration::from_secs(10);

/// `provider = "macos"`: a macOS notification.
pub struct MacNotifier;

impl Notifier for MacNotifier {
    fn notify(&self, notification: &Notification) -> Result<(), OutsideError> {
        // The title and body go in as arguments, never pasted into the
        // script, so no text from an agent can change what the script does
        // (an "injection").
        // injection: https://en.wikipedia.org/wiki/Code_injection
        let sound = match notification.level {
            NotifyLevel::Loud => " sound name \"default\"",
            NotifyLevel::Soft => "",
        };
        let call = ProgramCall::new("/usr/bin/osascript")
            .arg("-e")
            .arg("on run argv")
            .arg("-e")
            .arg(format!(
                "display notification (item 2 of argv) with title (item 1 of argv){sound}"
            ))
            .arg("-e")
            .arg("end run")
            .arg(&notification.title)
            .arg(&notification.body);
        run_program(&call, None, Some(COMMAND_LIMIT))?.check("osascript")?;
        Ok(())
    }
}

/// `provider = "command"`: runs your program, with no shell, and writes the
/// event to its standard input as one JSON object.
pub struct CommandNotifier {
    pub command: Vec<String>,
}

impl CommandNotifier {
    pub fn new(command: Vec<String>) -> Self {
        CommandNotifier { command }
    }
}

impl Notifier for CommandNotifier {
    fn notify(&self, notification: &Notification) -> Result<(), OutsideError> {
        let Some((program, args)) = self.command.split_first() else {
            return Err(OutsideError::Missing {
                program: "the notification command".to_string(),
            });
        };
        let call = ProgramCall::new(PathBuf::from(program)).args(args.iter().cloned());
        let input = notification.event.to_string();
        run_program(&call, Some(input.as_bytes()), Some(COMMAND_LIMIT))?.check(&call.name())?;
        Ok(())
    }
}

/// `provider = "off"`: sends nothing.
pub struct NoNotifier;

impl Notifier for NoNotifier {
    fn notify(&self, _notification: &Notification) -> Result<(), OutsideError> {
        Ok(())
    }
}
