//! The one error type that a command reports to its caller.
//!
//! Each failure carries the exit code and the short reason that scripts read.
//! The codes are listed in `docs/reference/book/09-commands.md#exit-codes`.

use std::fmt;

/// Why a command stopped, in a form that both people and scripts can read.
#[derive(Debug)]
pub struct Failure {
    /// The program's exit code, from 1 to 6.
    pub code: u8,
    /// A short, stable word for scripts, such as `schema_newer`.
    pub reason: &'static str,
    /// One plain sentence for a person.
    pub message: String,
    /// Commands that may help next.
    pub next: Vec<String>,
}

impl Failure {
    /// "The operation failed": exit code 1.
    pub fn failed(reason: &'static str, message: impl Into<String>) -> Self {
        Failure {
            code: 1,
            reason,
            message: message.into(),
            next: Vec::new(),
        }
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}
