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
    Harness, HarnessKind, HookEvent, HookKind, HookOutput, HookReply, LaunchSpec, LoginStatus,
    Permissions, WakeRoute, block_output, context_output, event_name, field, hooks_file,
    launch_environment, parse_common, without_overrides, write_json,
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
    fn installed(&self) -> bool {
        crate::outside::program_exists(&self.program)
    }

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
        //
        // Codex trusts the exact definition you reviewed, so the file is
        // written only when its bytes would change. Then one review covers
        // every thread under this account, until `kk` moves.
        let folder = self
            .account_folder(&spec.state_dir, &spec.account)
            .unwrap_or_else(|| spec.thread_dir());
        let path = folder.join("hooks.json");
        let hooks = hooks_file(&spec.kk, EVENTS, false);
        let same = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .is_some_and(|found| found == hooks);
        if same {
            return Ok(());
        }
        write_json(&path, &hooks)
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

    fn wake(
        &self,
        folder: Option<&Path>,
        session: &str,
        message: &str,
    ) -> Result<WakeRoute, OutsideError> {
        // The queue lives with the account's conversations, so the call
        // gets the same folder as the run it wakes.
        let call = with_home(
            without_overrides(ProgramCall::new(&self.program).args([
                "queue",
                "--thread",
                session,
                "--message",
                message,
            ])),
            folder,
        );
        run_program(&call, None, Some(Duration::from_secs(20)))?.check("codex")?;
        Ok(WakeRoute::Queued)
    }

    fn login(&self, folder: Option<&Path>) -> ProgramCall {
        with_home(
            without_overrides(ProgramCall::new(&self.program).arg("login")),
            folder,
        )
    }

    fn login_status(&self, folder: Option<&Path>) -> Result<LoginStatus, OutsideError> {
        let call = with_home(
            without_overrides(ProgramCall::new(&self.program).args(["login", "status"])),
            folder,
        );
        // `codex login status` answers in words for people, so only its
        // exit code is read. It names no account and no end date.
        let output = run_program(&call, None, Some(Duration::from_secs(20)))?;
        Ok(LoginStatus {
            signed_in: output.success(),
            ..LoginStatus::default()
        })
    }

    fn own_folder(&self, home: &Path) -> PathBuf {
        home.join(".codex")
    }

    fn shared_names(&self) -> (&'static [&'static str], &'static [&'static str]) {
        // The book leaves this choice for the day a second Codex account
        // comes (`harness-adapter.md#the-account-folder`). Provisional for
        // issue #7: share your own instructions, prompts, and skills.
        // `config.toml` stays the folder's own, because Codex may keep the
        // hooks' trust there, and that must not reach `~/.codex`. The login,
        // `auth.json`, is made by signing in here and is never a copy.
        (&["AGENTS.md"], &["prompts", "skills"])
    }
}

fn with_home(call: ProgramCall, folder: Option<&Path>) -> ProgramCall {
    match folder {
        Some(folder) => call.env("CODEX_HOME", folder.display().to_string()),
        None => call.remove("CODEX_HOME"),
    }
}
