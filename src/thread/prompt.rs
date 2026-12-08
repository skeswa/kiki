//! Giving an agent a new message: `kk prompt`. See
//! `docs/reference/book/09-commands.md#kk-prompt` and
//! [D-0012](https://github.com/skeswa/kiki/blob/main/journal/decisions/0012-submit-follow-up-prompts-as-user-turns.md),
//! which [D-0027](https://github.com/skeswa/kiki/blob/main/journal/decisions/0027-start-turns-through-the-harness.md)
//! replaced while keeping its rule against typing.
//!
//! The message becomes a user turn, as if the person had typed it. But
//! kiki never types into a terminal, because typed text could land in a
//! permission question or in another program. Instead it saves the
//! message and its wake ([`crate::note::save_message`]) and returns. The
//! harness's own route then starts the turn
//! (`docs/reference/book/13-architecture/harness-adapter.md#starting-a-turn`).

use std::path::Path;

use serde_json::json;

use super::{view, which};
use crate::failure::Failure;
use crate::operations::Context;
use crate::store::{Event, Store, record_event};

/// What `kk prompt` saved.
#[derive(Debug, Clone)]
pub struct Prompted {
    pub thread_id: String,
    pub name: String,
    pub message_id: String,
    pub wake_id: Option<String>,
    /// The agent display state when the message was saved.
    pub agent: &'static str,
}

/// Saves `text` for the agent of the thread that `word` names.
///
/// Who: the owner for any thread, and an autonomous agent for threads in
/// its reach, never its own (`docs/reference/book/04-authority.md#what-an-agent-may-do`).
/// It refuses with code 4 when the thread is not `active` or no harness
/// runs for it, because then no turn can start. For that case it names
/// `kk restart`, which resumes the conversation.
pub fn prompt(
    cx: &Context<'_>,
    store: &mut Store,
    cwd: &Path,
    word: &str,
    text: &str,
) -> Result<Prompted, Failure> {
    let thread_id = which::one(store, Some(word), cwd, "kk prompt")?;
    crate::caller::require_descendant(store, &thread_id, "kk prompt")?;
    if text.trim().is_empty() {
        return Err(Failure::new(
            2,
            "empty_message",
            "kk prompt needs a message: -m \"<text>\"",
        ));
    }
    let row = view::row(store.reader(), &thread_id)?
        .ok_or_else(|| Failure::new(2, "no_thread", format!("there is no thread {thread_id}")))?;
    let name = row.slug.clone();
    if row.lifecycle != "active" {
        return Err(Failure::new(
            4,
            "not_active",
            format!(
                "{name} is {}, so its agent takes no new message",
                row.lifecycle
            ),
        )
        .with_next("kk status ".to_string() + &name));
    }
    let agent = view::agent(store.reader(), &thread_id)?;
    // A crashed agent shows `blocked`, but like a stopped one it has no
    // harness to start a turn in. Both need `kk restart`.
    if !agent.live {
        return Err(Failure::new(
            4,
            "agent_stopped",
            format!("{name}'s agent is not running; start it again, and then send the message"),
        )
        .with_next(format!("kk restart {name}")));
    }
    let now = cx.now();
    let actor = crate::caller::actor();
    let repo_id = row.repo_id.clone();
    let saved = store.write(|tx| {
        let saved = crate::note::save_message(tx, &thread_id, text, now)?;
        record_event(
            tx,
            &Event {
                at: now,
                repo_id: Some(&repo_id),
                thread_id: Some(&thread_id),
                actor: &actor,
                kind: "message_saved",
                level: "silent",
                detail: json!({
                    "message_id": saved.message_id,
                    "wake_id": saved.wake_id,
                    "agent": agent.display,
                }),
            },
        )?;
        Ok(saved)
    })?;
    Ok(Prompted {
        thread_id,
        name,
        message_id: saved.message_id,
        wake_id: saved.wake_id,
        agent: agent.display,
    })
}
