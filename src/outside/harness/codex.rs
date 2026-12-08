//! The Codex adapter.
//!
//! Codex runs a hook only after you trust its exact definition. Kiki gives
//! its hooks on the command line, for one launch only (`-c hooks=...`), and
//! you trust them once for each account with `kk account trust`. That is
//! the first choice in
//! `docs/reference/book/13-architecture/harness-adapter.md#hook-trust`, which
//! the owner chose in D-0035 (issue #7). So the account `default` is your
//! own `~/.codex`, with `CODEX_HOME` unset.
//!
//! The definition must be the same, byte for byte, in every thread, or each
//! thread would need its own trust. So it names only the `kk` program and
//! the event. `kk hook` learns the thread from `KIKI_THREAD`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;
use sha1::{Digest, Sha1};

use super::{
    Harness, HarnessKind, HookEvent, HookKind, HookOutput, HookReply, LaunchSpec, LoginStatus,
    Permissions, WakeRoute, block_output, context_output, event_name, field, hooks_file,
    launch_environment, parse_common, without_overrides,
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
        // The hooks come first, so they apply to `resume` as well.
        let call = ProgramCall::new(&self.program)
            .arg("-c")
            .arg(format!("hooks={}", hook_definition(&spec.kk)));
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
        // `default` is your own `~/.codex` (D-0035). Only an extra account
        // gets a folder that kiki makes, because it needs its own login.
        (account != "default").then(|| state_dir.join("accounts/codex").join(account))
    }

    fn settings(&self, _spec: &LaunchSpec) -> Result<(), OutsideError> {
        // Nothing to write: the hooks go on the command line.
        Ok(())
    }

    fn hook_trust_hash(&self, kk: &Path) -> Option<String> {
        Some(definition_hash(kk))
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
        // Only an extra account has a folder. The book leaves this choice
        // open (`harness-adapter.md#the-account-folder`); kiki shares your
        // own instructions, prompts, and skills. `config.toml` stays the
        // folder's own, because Codex may keep the hooks' trust there, and
        // each account is trusted on its own. The login, `auth.json`, is
        // made by signing in here and is never a copy.
        (&["AGENTS.md"], &["prompts", "skills"])
    }
}

fn with_home(call: ProgramCall, folder: Option<&Path>) -> ProgramCall {
    match folder {
        Some(folder) => call.env("CODEX_HOME", folder.display().to_string()),
        None => call.remove("CODEX_HOME"),
    }
}

/// Kiki's hooks as one [TOML](https://toml.io/en/v1.0.0#inline-table)
/// inline table, the value of `-c hooks=...`. The same `kk` always gives the
/// same bytes. Codex's exact key and shape are not tested yet (probe #11).
pub fn hook_definition(kk: &Path) -> String {
    toml_inline(&hooks_file(kk, EVENTS, false)["hooks"])
}

/// A short fingerprint of [`hook_definition`], which kiki stores when you
/// trust the hooks. A new `kk` path or a changed hook list changes it, so
/// you trust once more.
pub fn definition_hash(kk: &Path) -> String {
    Sha1::digest(hook_definition(kk).as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Writes a JSON value as a TOML value. The keys kiki uses are all plain
/// words, so none needs quotes. A JSON string is also a valid TOML string.
fn toml_inline(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let fields: Vec<String> = map
                .iter()
                .map(|(key, value)| format!("{key} = {}", toml_inline(value)))
                .collect();
            format!("{{ {} }}", fields.join(", "))
        }
        Value::Array(items) => {
            let items: Vec<String> = items.iter().map(toml_inline).collect();
            format!("[{}]", items.join(", "))
        }
        other => other.to_string(),
    }
}
