//! The harness adapters: Claude Code and Codex.
//!
//! An adapter hides how the two harnesses differ, the way a travel plug lets
//! one charger fit two kinds of wall outlet. It builds command lines, writes
//! settings for one launch, and reads and answers hooks. It starts no
//! program by itself, except to ask a harness a question, such as whether
//! an account is signed in. See `docs/reference/book/13-architecture/harness-adapter.md`.
//!
//! Nothing here has been tried against a real harness yet. It follows the
//! book, which follows each harness's documentation. The scripted harness
//! in `kk-test` follows the same shapes.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{OutsideError, ProgramCall};

mod claude;
mod codex;

pub use claude::ClaudeCode;
pub use codex::{Codex, definition_hash, hook_definition};

/// Which harness a thread runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HarnessKind {
    ClaudeCode,
    Codex,
}

impl HarnessKind {
    /// The name in the database and the settings file.
    pub fn as_str(self) -> &'static str {
        match self {
            HarnessKind::ClaudeCode => "claude-code",
            HarnessKind::Codex => "codex",
        }
    }

    pub fn parse(name: &str) -> Option<HarnessKind> {
        match name {
            "claude-code" => Some(HarnessKind::ClaudeCode),
            "codex" => Some(HarnessKind::Codex),
            _ => None,
        }
    }
}

/// A thread's permission setting. `docs/reference/book/04-authority.md#permission-settings`
/// says what each means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permissions {
    Ask,
    Reviewed,
    Unchecked,
}

impl Permissions {
    pub fn parse(name: &str) -> Option<Permissions> {
        match name {
            "ask" => Some(Permissions::Ask),
            "reviewed" => Some(Permissions::Reviewed),
            "unchecked" => Some(Permissions::Unchecked),
            _ => None,
        }
    }

    /// The word the database and `--permissions` use.
    pub fn as_str(self) -> &'static str {
        match self {
            Permissions::Ask => "ask",
            Permissions::Reviewed => "reviewed",
            Permissions::Unchecked => "unchecked",
        }
    }
}

/// Everything an adapter needs to start one thread's harness.
#[derive(Debug, Clone)]
pub struct LaunchSpec {
    /// The `kk` program, which the hooks run.
    pub kk: PathBuf,
    pub thread_id: String,
    pub workspace: PathBuf,
    /// Kiki's state folder, `~/.local/share/kiki`.
    pub state_dir: PathBuf,
    pub permissions: Permissions,
    /// The account's name, such as `default`.
    pub account: String,
    /// How many accounts are listed for this harness.
    pub accounts_listed: usize,
    /// Extra arguments from `[harness.<name>] args`.
    pub extra_args: Vec<String>,
}

impl LaunchSpec {
    /// The folder of generated settings for this thread.
    pub fn thread_dir(&self) -> PathBuf {
        self.state_dir.join("threads").join(&self.thread_id)
    }
}

/// What a hook reported, in kiki's own words.
#[derive(Debug, Clone, PartialEq)]
pub struct HookEvent {
    /// The harness's own session id. It may change, for example after
    /// `/clear`.
    pub session_id: Option<String>,
    pub cwd: Option<PathBuf>,
    /// The permission mode the harness says it is in.
    pub permission_mode: Option<String>,
    /// Set when the event comes from a subagent.
    pub agent_id: Option<String>,
    pub kind: HookKind,
    /// The whole payload, as the harness sent it.
    pub raw: Value,
}

/// The kinds of hook event kiki listens to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookKind {
    SessionStarted {
        /// `startup`, `resume`, `clear`, or `compact`.
        source: Option<String>,
    },
    PromptSubmitted {
        prompt: String,
    },
    /// Claude Code's `PostToolBatch`: every call in a batch ended.
    ToolBatchEnded {
        /// Calls in the batch that may go on working after it, or `None`
        /// when the payload has no list kiki can read. Unknown counts as
        /// background work (`05-cascade.md#safe-moments`).
        background_calls: Option<usize>,
    },
    /// Codex's `PostToolUse`.
    ToolUsed {
        tool: Option<String>,
    },
    /// Codex's `PermissionRequest`. Kiki only watches it.
    PermissionRequested,
    Stopped {
        last_message: Option<String>,
        /// Background tasks still listed. `None` means unknown, as with
        /// Codex, so a turn's end is not a safe moment by that alone.
        background_tasks: Option<usize>,
        /// True when a `Stop` hook already continued this turn.
        continued: bool,
    },
    /// Claude Code's `StopFailure`: an error ended the turn.
    StopFailed {
        error: Option<String>,
    },
    /// Claude Code's `Notification`, such as `permission_prompt`.
    Notified {
        kind: Option<String>,
    },
    SubagentStarted,
    SubagentStopped,
    SessionEnded {
        reason: Option<String>,
    },
}

/// What kiki wants a hook to say back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookReply {
    /// Nothing; the agent goes on.
    Nothing,
    /// Text that reaches the model with its next request, such as a note.
    Context(String),
    /// Continue a turn that was about to end, with this message.
    ContinueTurn(String),
    /// Refuse one prompt, telling the sender why. Kiki does this only for
    /// a prompt that would enter a folder whose files are still moving.
    RefusePrompt(String),
    /// From `kk hook wait`: start a turn in an idle agent.
    Wake(String),
}

/// What `kk hook` prints and how it exits.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HookOutput {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
}

/// How a wake was handed over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WakeRoute {
    /// Claude Code: the waiting `kk hook wait` delivers it; the adapter
    /// has nothing to run.
    WaitingHook,
    /// Codex: `codex queue` accepted it.
    Queued,
}

/// One harness, as kiki drives it.
pub trait Harness: Send + Sync {
    fn kind(&self) -> HarnessKind;

    /// Whether the harness's program can be found, so `kk new` can refuse
    /// with code 5 before it makes anything.
    fn installed(&self) -> bool;

    /// The environment variable that names an account's folder.
    fn account_variable(&self) -> &'static str;

    /// The folder for `account`, or `None` when the harness should use its
    /// own folder with the variable unset.
    fn account_folder(&self, state_dir: &Path, account: &str) -> Option<PathBuf>;

    /// Writes the settings for this launch, under kiki's state folder only.
    fn settings(&self, spec: &LaunchSpec) -> Result<(), OutsideError>;

    /// For a harness that runs only hooks you have trusted, a fingerprint of
    /// kiki's hook definition when `kk` is the program `kk`. `None` when no
    /// trust is needed.
    fn hook_trust_hash(&self, _kk: &Path) -> Option<String> {
        None
    }

    /// The command that starts a new conversation, with an optional first
    /// prompt.
    fn launch(&self, spec: &LaunchSpec, prompt: Option<&str>) -> ProgramCall;

    /// The command that continues conversation `session` with `message`.
    fn resume(&self, spec: &LaunchSpec, session: &str, message: &str) -> ProgramCall;

    /// Reads one hook's input.
    fn parse_hook(&self, event: &str, input: &[u8]) -> Result<HookEvent, String>;

    /// Turns kiki's answer into what this harness reads.
    fn reply(&self, event: &HookEvent, reply: &HookReply) -> HookOutput;

    /// Starts a turn in an idle agent by the harness's own route. `folder`
    /// is the account's folder, or `None` for the harness's own.
    fn wake(
        &self,
        folder: Option<&Path>,
        session: &str,
        message: &str,
    ) -> Result<WakeRoute, OutsideError>;

    /// The command that signs in to an account, for `kk account login`.
    fn login(&self, folder: Option<&Path>) -> ProgramCall;

    /// Asks the harness whether an account is signed in on this Mac, as
    /// whom, and until when. This asks a question and never reads the
    /// login itself (`docs/reference/book/02-invariants.md#logins-belong-to-the-harness`).
    fn login_status(&self, folder: Option<&Path>) -> Result<LoginStatus, OutsideError>;

    /// Asks the harness whether an account is signed in on this Mac.
    fn signed_in(&self, folder: Option<&Path>) -> Result<bool, OutsideError> {
        Ok(self.login_status(folder)?.signed_in)
    }

    /// The harness's own settings folder, such as `~/.claude`, which kiki
    /// shares with each account folder it makes.
    fn own_folder(&self, home: &Path) -> PathBuf;

    /// Makes the folder for `account`, and its links into the harness's
    /// own folder, if they are missing. Returns the folder, or `None` for
    /// an account that uses the harness's own folder.
    ///
    /// It writes only inside the account folder. It never opens, copies,
    /// or changes a login, and never writes in [`Harness::own_folder`].
    fn prepare_account(
        &self,
        state_dir: &Path,
        home: &Path,
        account: &str,
    ) -> Result<Option<PathBuf>, OutsideError> {
        let Some(folder) = self.account_folder(state_dir, account) else {
            return Ok(None);
        };
        let shared = self.own_folder(home);
        let (files, folders) = self.shared_names();
        make_account_folder(&folder, &shared, files, folders)?;
        Ok(Some(folder))
    }

    /// The files and the folders that an account folder links to in
    /// [`Harness::own_folder`], as `(files, folders)`.
    fn shared_names(&self) -> (&'static [&'static str], &'static [&'static str]);
}

/// What a harness reports about one account's login.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LoginStatus {
    pub signed_in: bool,
    /// Who is signed in, such as an email address, if the harness says.
    pub signed_in_as: Option<String>,
    /// When the login ends, as `2027-01-30T17:04:11Z`, if the harness says.
    pub login_ends: Option<String>,
}

/// Makes an account folder that only you may open, then links each shared
/// name in it to the same name in `shared`.
///
/// A link that is already there, even one that points nowhere, is left as
/// it is: kiki makes the links once. A link to a name that `shared` does
/// not have yet points nowhere until the harness makes it there.
fn make_account_folder(
    folder: &Path,
    shared: &Path,
    files: &[&str],
    folders: &[&str],
) -> Result<(), OutsideError> {
    use std::os::unix::fs::DirBuilderExt;
    let io = |error| OutsideError::Io {
        program: "kk".to_string(),
        error,
    };
    // The folder may come to hold a login file, so only you may open it.
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)
        .map_err(io)?;
    for name in files.iter().chain(folders) {
        let link = folder.join(name);
        if link.symlink_metadata().is_ok() {
            continue;
        }
        std::os::unix::fs::symlink(shared.join(name), &link).map_err(io)?;
    }
    Ok(())
}

/// Removes the variables that would override an account folder's login,
/// for a call that asks about or signs in to one.
fn without_overrides(mut call: ProgramCall) -> ProgramCall {
    call.remove_env
        .extend(LOGIN_OVERRIDES.iter().map(|name| name.to_string()));
    call.remove_env_prefixes
        .push("CLAUDE_CODE_USE_".to_string());
    call
}

/// Variables that would override an account folder's login. `kk launch`
/// removes them; the Rex server's fixed environment already keeps them out.
/// See `docs/reference/book/13-architecture/harness-adapter.md#launching-under-an-account`.
const LOGIN_OVERRIDES: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_SECURESTORAGE_CONFIG_DIR",
];

/// The environment changes both adapters make at launch.
fn launch_environment(
    mut call: ProgramCall,
    harness: &dyn Harness,
    spec: &LaunchSpec,
) -> ProgramCall {
    call.remove_env
        .extend(LOGIN_OVERRIDES.iter().map(|name| name.to_string()));
    call.remove_env_prefixes
        .extend(["CLAUDE_CODE_USE_".to_string(), "REX_".to_string()]);
    call.set_env
        .push(("KIKI_THREAD".to_string(), spec.thread_id.clone()));
    let variable = harness.account_variable();
    match harness.account_folder(&spec.state_dir, &spec.account) {
        Some(folder) => call
            .set_env
            .push((variable.to_string(), folder.display().to_string())),
        None => call.remove_env.push(variable.to_string()),
    }
    call.cwd = Some(spec.workspace.clone());
    call
}

/// Quotes a path for a shell, because harnesses run hook commands through
/// one. `'it''s'` style: close the quote, add an escaped quote, reopen.
fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// The hooks file that both adapters write, in Claude Code's shape:
/// `{"hooks": {"<Event>": [{"hooks": [{"type": "command", ...}]}]}}`.
fn hooks_file(kk: &Path, events: &[(&str, Option<u64>)], wait_at_stop: bool) -> Value {
    let kk = shell_quote(&kk.display().to_string());
    let mut hooks = serde_json::Map::new();
    for (event, timeout) in events {
        let mut entry = serde_json::json!({
            "type": "command",
            "command": format!("{kk} hook {event}"),
        });
        if let Some(timeout) = timeout {
            entry["timeout"] = (*timeout).into();
        }
        let mut list = vec![entry];
        if wait_at_stop && *event == "Stop" {
            // The second Stop hook waits in the background for a message.
            // When it exits with 2, its text wakes the agent
            // (`harness-adapter.md#the-native-route`).
            list.push(serde_json::json!({
                "type": "command",
                "command": format!("{kk} hook wait"),
                "asyncRewake": true,
                "timeout": 86_400,
            }));
        }
        hooks.insert(event.to_string(), serde_json::json!([{ "hooks": list }]));
    }
    serde_json::json!({ "hooks": hooks })
}

fn write_json(path: &Path, value: &Value) -> Result<(), OutsideError> {
    let io = |error| OutsideError::Io {
        program: "kk".to_string(),
        error,
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(io)?;
    }
    // Write a new file and rename it into place, so a reader never sees
    // half a file.
    let partial = path.with_extension("json.partial");
    std::fs::write(
        &partial,
        serde_json::to_vec_pretty(value).unwrap_or_default(),
    )
    .map_err(io)?;
    std::fs::rename(&partial, path).map_err(io)
}

/// Reads the fields that every hook payload shares.
fn parse_common(
    event: &str,
    input: &[u8],
    kind: impl FnOnce(&Value) -> Option<HookKind>,
) -> Result<HookEvent, String> {
    let raw: Value = serde_json::from_slice(input).map_err(|error| error.to_string())?;
    let text = |key: &str| raw.get(key).and_then(Value::as_str).map(str::to_string);
    let kind =
        kind(&raw).ok_or_else(|| format!("kiki does not listen to the hook event {event}"))?;
    Ok(HookEvent {
        session_id: text("session_id"),
        cwd: text("cwd").map(PathBuf::from),
        permission_mode: text("permission_mode"),
        agent_id: text("agent_id"),
        kind,
        raw,
    })
}

fn field(raw: &Value, key: &str) -> Option<String> {
    raw.get(key).and_then(Value::as_str).map(str::to_string)
}

/// The JSON that adds text for the model: `hookSpecificOutput.additionalContext`.
fn context_output(event: &str, text: &str) -> String {
    serde_json::json!({
        "hookSpecificOutput": {"hookEventName": event, "additionalContext": text}
    })
    .to_string()
}

fn block_output(text: &str) -> String {
    serde_json::json!({"decision": "block", "reason": text}).to_string()
}

/// The event's name as the harness spells it, from the payload.
fn event_name(event: &HookEvent) -> String {
    field(&event.raw, "hook_event_name").unwrap_or_default()
}
