//! Works out who is calling `kk`, the owner or an agent, and what they may
//! do. See `docs/reference/book/04-authority.md#who-is-calling`.
//!
//! Only the second sign of an agent is built so far: the `KIKI_THREAD`
//! environment variable. The first sign, a harness among the caller's
//! parent processes, comes with Stage 3, step 1 of
//! `docs/reference/book/15-build-sequencing.md#stage-3-autonomy`. Until
//! then an agent that clears `KIKI_THREAD` looks like the owner.

use crate::failure::Failure;

/// Whether `kk` runs inside an agent. `kk launch` sets `KIKI_THREAD` for
/// the harness, and the agent's commands inherit it.
pub fn is_agent() -> bool {
    std::env::var_os("KIKI_THREAD").is_some_and(|thread| !thread.is_empty())
}

/// Refuses with exit code 3 unless the owner is calling. `command` names
/// the command for the message, such as `kk init`.
pub fn require_owner(command: &str) -> Result<(), Failure> {
    if is_agent() {
        return Err(Failure::new(
            3,
            "owner_only",
            format!("only the owner may run {command}, from their own shell, not an agent"),
        ));
    }
    Ok(())
}
