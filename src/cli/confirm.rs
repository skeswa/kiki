//! Asking the owner before a command that is hard to undo.
//!
//! The rules are in `docs/reference/book/04-authority.md#confirming-destructive-commands`:
//! show the plan, ask at the terminal, and build the plan again just
//! before acting. With no terminal kiki never asks. It refuses with exit
//! code 3 and names the flag that answers the question, if there is one.
//! There is no `--yes`.

use std::io::{BufRead, IsTerminal, Write};

use crate::failure::Failure;

/// Shows `plan`, then asks `question` and waits for an answer.
///
/// Returns true only for `y` or `yes`. Anything else, or the end of the
/// input, is no. With no terminal on standard input it asks nothing and
/// refuses with exit code 3, naming `flag` if there is one.
///
/// The plan and the question go to standard error, so that `--json` still
/// leaves one JSON object on standard output.
pub(crate) fn ask(plan: &str, question: &str, flag: Option<&str>) -> Result<bool, Failure> {
    let stdin = std::io::stdin();
    if !stdin.is_terminal() {
        let message = match flag {
            Some(flag) => format!(
                "this needs your answer at a terminal, and there is none. Pass {flag} to answer it"
            ),
            None => "this needs your answer at a terminal, and there is none, so nothing was done"
                .to_string(),
        };
        return Err(Failure::new(3, "needs_terminal", message));
    }
    let mut stderr = std::io::stderr().lock();
    let _ = write!(stderr, "{plan}\n{question} [y/N] ");
    let _ = stderr.flush();
    drop(stderr);
    let mut answer = String::new();
    if stdin.lock().read_line(&mut answer).is_err() {
        return Ok(false);
    }
    let answer = answer.trim().to_ascii_lowercase();
    Ok(answer == "y" || answer == "yes")
}

/// The failure for "you said no": nothing changed.
pub(crate) fn declined() -> Failure {
    Failure::failed("declined", "nothing was done")
}

/// The failure for a plan that changed while the owner read it. The
/// answer was about the old plan, so it does not count.
pub(crate) fn plan_changed(new_plan: &str) -> Failure {
    Failure::new(
        4,
        "plan_changed",
        format!(
            "the plan changed while you read it, so nothing was done. The new plan:\n{new_plan}"
        ),
    )
}
