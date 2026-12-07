//! The Codex adapter.
//!
//! Codex runs a hook only after you trust its exact definition. Until the
//! probe decides how (issue #7), kiki uses the second choice in the book: a
//! generated `CODEX_HOME` for each account, holding kiki's hooks and their
//! trust. So even the account `default` is a folder that kiki makes. See
//! `docs/reference/book/13-architecture/harness-adapter.md#hook-trust`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::{
    Harness, HarnessKind, HookEvent, HookKind, HookOutput, HookReply, LaunchSpec, Permissions,
    WakeRoute, block_output, context_output, event_name, field, hooks_file, launch_environment,
    parse_common, write_json,
};
use crate::outside::{OutsideError, ProgramCall, run_program};

const EVENTS: &[(&str, Option<u64>)] = &[
    ("SessionStart", None),
    ("UserPromptSubmit", Some(120)),
    ("PostToolUse", None),
    ("PermissionRequest", None),
    ("Stop", None),
    ("SessionEnd", None),
];

/// Codex, run as the `codex` program.
pub struct Codex {
    program: PathBuf,
}

impl Codex {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Codex {
            program: program.into(),
        }
    }

    fn base_call(&self, spec: &LaunchSpec) -> ProgramCall {
        let call = ProgramCall::new(&self.program);
        let call = match spec.permissions {
            // Its ordinary sandbox, which asks.
            Permissions::Ask => call,
            Permissions::Reviewed => call.arg("--approve-for-me"),
            Permissions::Unchecked => call.args(["--sandbox", "danger-full-access"]),
        };
        launch_environment(call, self, spec)
    }
}

impl Harness for Codex {
    fn kind(&self) -> HarnessKind {
        HarnessKind::Codex
    }

    fn account_variable(&self) -> &'static str {
        "CODEX_HOME"
    }

    fn account_folder(&self, state_dir: &Path, account: &str) -> Option<PathBuf> {
        // Provisional for issue #7: every account, `default` included, is a
        // folder that kiki makes.
        Some(state_dir.join("accounts/codex").join(account))
    }

    fn settings(&self, spec: &LaunchSpec) -> Result<(), OutsideError> {
        // The hooks do not depend on the thread: `kk hook` learns the thread
        // from `KIKI_THREAD`. So one file per account is enough. Its exact
        // name and shape are not verified against Codex yet.
        let folder = self
            .account_folder(&spec.state_dir, &spec.account)
            .unwrap_or_else(|| spec.thread_dir());
        write_json(
            &folder.join("hooks.json"),
            &hooks_file(&spec.kk, EVENTS, false),
        )
    }

    fn launch(&self, spec: &LaunchSpec, prompt: Option<&str>) -> ProgramCall {
        let mut call = self.base_call(spec).args(spec.extra_args.iter().cloned());
        if let Some(prompt) = prompt {
            call = call.arg(prompt);
        }
        call
    }

    fn resume(&self, spec: &LaunchSpec, session: &str, message: &str) -> ProgramCall {
        self.base_call(spec)
            .args(spec.extra_args.iter().cloned())
            .arg("resume")
            .arg(session)
            .arg(message)
    }

    fn parse_hook(&self, event: &str, input: &[u8]) -> Result<HookEvent, String> {
        parse_common(event, input, |raw| {
            Some(match event {
                "SessionStart" => HookKind::SessionStarted {
                    source: field(raw, "source"),
                },
                "UserPromptSubmit" => HookKind::PromptSubmitted {
                    prompt: field(raw, "prompt").unwrap_or_default(),
                },
                "PostToolUse" => HookKind::ToolUsed {
                    tool: field(raw, "tool_name"),
                },
                "PermissionRequest" => HookKind::PermissionRequested,
                // Codex lists no background tasks at `Stop`, so kiki looks
                // at processes before it updates (`05-cascade.md#idle-agents`).
                "Stop" => HookKind::Stopped {
                    last_message: field(raw, "last_assistant_message"),
                    background_tasks: None,
                    continued: raw
                        .get("stop_hook_active")
                        .and_then(serde_json::Value::as_bool)
                        .unwrap_or(false),
                },
                "SessionEnd" => HookKind::SessionEnded {
                    reason: field(raw, "reason"),
                },
                _ => return None,
            })
        })
    }

    fn reply(&self, event: &HookEvent, reply: &HookReply) -> HookOutput {
        match reply {
            HookReply::Nothing => HookOutput::default(),
            HookReply::Context(text) => HookOutput {
                stdout: context_output(&event_name(event), text),
                ..HookOutput::default()
            },
            // `Stop` cannot add text quietly: a block continues the turn,
            // and its reason becomes a new prompt.
            HookReply::ContinueTurn(text) | HookReply::RefusePrompt(text) => HookOutput {
                stdout: block_output(text),
                ..HookOutput::default()
            },
            // Codex has no waiting hook; kiki wakes it with `codex queue`.
            HookReply::Wake(_) => HookOutput::default(),
        }
    }

    fn wake(&self, session: &str, message: &str) -> Result<WakeRoute, OutsideError> {
        let call = ProgramCall::new(&self.program).args([
            "queue",
            "--thread",
            session,
            "--message",
            message,
        ]);
        run_program(&call, None, Some(Duration::from_secs(20)))?.check("codex")?;
        Ok(WakeRoute::Queued)
    }

    fn login(&self, folder: Option<&Path>) -> ProgramCall {
        with_home(ProgramCall::new(&self.program).arg("login"), folder)
    }

    fn signed_in(&self, folder: Option<&Path>) -> Result<bool, OutsideError> {
        let call = with_home(
            ProgramCall::new(&self.program).args(["login", "status"]),
            folder,
        );
        Ok(run_program(&call, None, Some(Duration::from_secs(20)))?.success())
    }
}

fn with_home(call: ProgramCall, folder: Option<&Path>) -> ProgramCall {
    match folder {
        Some(folder) => call.env("CODEX_HOME", folder.display().to_string()),
        None => call.remove("CODEX_HOME"),
    }
}
