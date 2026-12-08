//! The Claude Code adapter.
//!
//! Kiki passes a generated settings file with `--settings`, and Claude Code
//! merges its hooks with yours. See
//! `docs/reference/book/13-architecture/harness-adapter.md#claude-code`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

use super::{
    Harness, HarnessKind, HookEvent, HookKind, HookOutput, HookReply, LaunchSpec, LoginStatus,
    Permissions, WakeRoute, block_output, context_output, event_name, field, hooks_file,
    launch_environment, parse_common, without_overrides, write_json,
};
use crate::outside::clock::utc_text;
use crate::outside::{OutsideError, ProgramCall, run_program};

/// The events kiki hooks, with each one's time limit in seconds. The prompt
/// hook gets 120 seconds, because it may wait for files that are moving.
const EVENTS: &[(&str, Option<u64>)] = &[
    ("SessionStart", None),
    ("UserPromptSubmit", Some(120)),
    ("PostToolBatch", None),
    ("Stop", None),
    ("StopFailure", None),
    ("Notification", None),
    ("SubagentStart", None),
    ("SubagentStop", None),
    ("SessionEnd", None),
];

/// Claude Code, run as the `claude` program.
pub struct ClaudeCode {
    program: PathBuf,
}

impl ClaudeCode {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        ClaudeCode {
            program: program.into(),
        }
    }

    fn settings_file(spec: &LaunchSpec) -> PathBuf {
        spec.thread_dir().join("claude-settings.json")
    }

    fn base_call(&self, spec: &LaunchSpec) -> ProgramCall {
        // Kiki always passes the mode: Claude Code's own default is `auto`
        // since 2.1.283, so leaving it out would not mean `ask`.
        let mode = match spec.permissions {
            Permissions::Ask => "default",
            Permissions::Reviewed => "auto",
            Permissions::Unchecked => "bypassPermissions",
        };
        let mut call = ProgramCall::new(&self.program)
            .arg("--settings")
            .arg(Self::settings_file(spec).display().to_string())
            .arg("--permission-mode")
            .arg(mode);
        if spec.accounts_listed > 1 {
            // Skips the question before another account continues a
            // conversation. Listing the accounts together is the consent.
            call = call.env("CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG", "1");
        }
        launch_environment(call, self, spec)
    }
}

impl Harness for ClaudeCode {
    fn installed(&self) -> bool {
        crate::outside::program_exists(&self.program)
    }

    fn kind(&self) -> HarnessKind {
        HarnessKind::ClaudeCode
    }

    fn account_variable(&self) -> &'static str {
        "CLAUDE_CONFIG_DIR"
    }

    fn account_folder(&self, state_dir: &Path, account: &str) -> Option<PathBuf> {
        (account != "default").then(|| state_dir.join("accounts/claude-code").join(account))
    }

    fn settings(&self, spec: &LaunchSpec) -> Result<(), OutsideError> {
        write_json(
            &Self::settings_file(spec),
            &hooks_file(&spec.kk, EVENTS, true),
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
            .arg("--resume")
            .arg(session)
            .args(spec.extra_args.iter().cloned())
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
                "PostToolBatch" => HookKind::ToolBatchEnded {
                    background_calls: background_calls(raw),
                },
                "Stop" => HookKind::Stopped {
                    last_message: field(raw, "last_assistant_message"),
                    background_tasks: raw
                        .get("background_tasks")
                        .and_then(Value::as_array)
                        .map(Vec::len),
                    continued: raw
                        .get("stop_hook_active")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                },
                "StopFailure" => HookKind::StopFailed {
                    error: field(raw, "error"),
                },
                "Notification" => HookKind::Notified {
                    kind: field(raw, "notification_type"),
                },
                "SubagentStart" => HookKind::SubagentStarted,
                "SubagentStop" => HookKind::SubagentStopped,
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
            // At `Stop`, added text continues the turn, as the book reads
            // Claude Code's documentation (not yet tested).
            HookReply::Context(text) | HookReply::ContinueTurn(text) => HookOutput {
                stdout: context_output(&event_name(event), text),
                ..HookOutput::default()
            },
            HookReply::RefusePrompt(text) => HookOutput {
                stdout: block_output(text),
                ..HookOutput::default()
            },
            // An `asyncRewake` hook that exits with 2 shows its text to the
            // model and starts a turn.
            HookReply::Wake(text) => HookOutput {
                stderr: text.clone(),
                exit_code: 2,
                ..HookOutput::default()
            },
        }
    }

    fn wake(
        &self,
        _folder: Option<&Path>,
        _session: &str,
        _message: &str,
    ) -> Result<WakeRoute, OutsideError> {
        Ok(WakeRoute::WaitingHook)
    }

    fn login(&self, folder: Option<&Path>) -> ProgramCall {
        with_folder(
            without_overrides(ProgramCall::new(&self.program).args(["auth", "login"])),
            folder,
        )
    }

    fn login_status(&self, folder: Option<&Path>) -> Result<LoginStatus, OutsideError> {
        let call = with_folder(
            without_overrides(ProgramCall::new(&self.program).args(["auth", "status", "--json"])),
            folder,
        );
        let output = run_program(&call, None, Some(Duration::from_secs(20)))?;
        // `claude auth status --json` names the login's end `loginExpiresAt`
        // (tested, `journal/investigations/2026/2026-12-07-harness-accounts.md`).
        // The other names are read from its documentation. Without JSON,
        // the exit code is the only answer.
        let Ok(report) = serde_json::from_slice::<Value>(&output.stdout) else {
            return Ok(LoginStatus {
                signed_in: output.success(),
                ..LoginStatus::default()
            });
        };
        let signed_in = report
            .get("loggedIn")
            .and_then(Value::as_bool)
            .unwrap_or_else(|| output.success());
        Ok(LoginStatus {
            signed_in,
            signed_in_as: field(&report, "email"),
            login_ends: report.get("loginExpiresAt").and_then(time_text),
        })
    }

    fn own_folder(&self, home: &Path) -> PathBuf {
        home.join(".claude")
    }

    fn shared_names(&self) -> (&'static [&'static str], &'static [&'static str]) {
        // The list claude-swap shares, as the account folder table in
        // `harness-adapter.md#the-account-folder` gives it. `plugins/`,
        // `.claude.json`, and any login file stay the folder's own.
        (
            &[
                "settings.json",
                "keybindings.json",
                "CLAUDE.md",
                "history.jsonl",
            ],
            &["skills", "commands", "agents", "rules", "projects"],
        )
    }
}

/// A time that a harness reported, as `--json` output writes times. Text
/// is kept as it came; a number is read as milliseconds, or as seconds if
/// it is too small to be milliseconds.
fn time_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => {
            let number = number.as_i64()?;
            let ms = if number < 100_000_000_000 {
                number * 1000
            } else {
                number
            };
            Some(utc_text(ms))
        }
        _ => None,
    }
}

fn with_folder(call: ProgramCall, folder: Option<&Path>) -> ProgramCall {
    match folder {
        Some(folder) => call.env("CLAUDE_CONFIG_DIR", folder.display().to_string()),
        None => call.remove("CLAUDE_CONFIG_DIR"),
    }
}

/// Counts the calls in a batch that may go on working after it: those
/// that asked to run in the background, and `Agent` calls, which start a
/// subagent (`docs/reference/book/05-cascade.md#background-tasks-and-subagents`).
/// Older Claude Code names the subagent tool `Task`.
///
/// The book says `PostToolBatch` lists each call with its input, such as
/// `run_in_background`, but not the list's name. Kiki reads `tool_calls`,
/// and is ready for `tools`. Observation 1 checks this
/// (`docs/reference/book/15-build-sequencing.md#observations`). With
/// neither list, the answer is `None`: kiki cannot tell, and a batch it
/// cannot read is never a safe moment.
fn background_calls(raw: &Value) -> Option<usize> {
    raw.get("tool_calls")
        .or_else(|| raw.get("tools"))
        .and_then(Value::as_array)
        .map(|calls| {
            calls
                .iter()
                .filter(|call| {
                    call["tool_input"]["run_in_background"] == Value::Bool(true)
                        || matches!(call["tool_name"].as_str(), Some("Agent" | "Task"))
                })
                .count()
        })
}
