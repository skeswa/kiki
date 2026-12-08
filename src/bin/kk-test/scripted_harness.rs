//! The scripted harness: a stand-in for Claude Code or Codex that follows a
//! fixed list of steps instead of asking a model. It edits real files and
//! runs the real hooks, with the payload shapes in
//! `docs/reference/book/13-architecture/harness-adapter.md`. Those shapes
//! are read from documentation and not yet tested against the real
//! programs, so this fake follows the book.
//!
//! It reads hooks the way the real harness does: Claude Code from the file
//! given with `--settings`, Codex from `-c hooks=<TOML inline table>`.
//!
//! As Codex it runs those hooks only if its account trusts their exact
//! text. The trusted texts live in `$HOME/fakes/harness/codex-trust.json`,
//! as `{"<CODEX_HOME or default>": ["<text>", ...]}`. Typing `/hooks`
//! trusts the hooks it was started with, as you would in Codex's own
//! `/hooks` screen. Typing `/clear` starts a new conversation, which runs
//! `SessionStart` with the source `clear`.
//!
//! Its steps come from the first file that exists in
//! `$HOME/fakes/harness/scripts/`: `<KIKI_THREAD>.json`, then
//! `<workspace folder name>.json`, then `default.json`. Without one it
//! starts, then answers each prompt with an empty turn. A script looks
//! like this:
//!
//! ```json
//! {"steps": [
//!   {"do": "prompt"},
//!   {"do": "write", "path": "a.txt", "text": "hello\n"},
//!   {"do": "tool_batch", "calls": [{"tool_name": "Edit", "tool_input": {}}]},
//!   {"do": "stop", "message": "Wrote a.txt"}
//! ], "then": "idle"}
//! ```
//!
//! | Step                     | What it does                                          |
//! | ------------------------ | ----------------------------------------------------- |
//! | `prompt`                 | waits for the next prompt or wake, then starts a turn |
//! | `prompt` with `text`     | starts a turn with that text, as if you typed it      |
//! | `write`, `delete`        | changes a file in the workspace                       |
//! | `run`                    | runs `argv` as the agent would, in the workspace      |
//! | `tool_batch`             | Claude Code's `PostToolBatch`, with `calls`           |
//! | `tool_use`               | Codex's `PostToolUse`                                 |
//! | `background_start`, `_end` | starts or ends a background task named `id`         |
//! | `subagent_start`, `_stop`  | a subagent named `agent_id`                         |
//! | `stop`                   | ends the turn with `message`                          |
//! | `stop_failure`           | an error ends the turn, such as `rate_limit`          |
//! | `notification`           | a `notification_type`, such as `permission_prompt`    |
//! | `permission_request`     | Codex's `PermissionRequest`                           |
//! | `hook`                   | any `event` with any `payload`, `times` times         |
//! | `wait_file`              | waits until `path` exists                             |
//! | `ignore_hangup`          | keeps running when its terminal closes                |
//! | `crash`                  | dies at once, with no `SessionEnd`                    |
//! | `exit`                   | sends `SessionEnd` and ends                           |
//!
//! After the last step, `"then": "idle"` (the default) waits for prompts
//! and answers each with an empty turn; `"then": "exit"` ends.
//!
//! Prompts arrive in `$HOME/fakes/harness/inbox/<session id>/`, one file
//! each, from the test or from the fake `codex queue`. A wake from an
//! `asyncRewake` hook starts a turn without a prompt event. The files
//! `drop-wake` and `double-wake` in `$HOME/fakes/harness/faults/` lose or
//! repeat the next wake; `queue-fail` and `queue-drop` fail or lose the
//! next `codex queue`. Everything it does is logged to
//! `$HOME/fakes/harness/log.jsonl`.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kiki::outside::fake::{Layout, append_line, bump_counter, start_time_of, take_once};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plays {
    ClaudeCode,
    Codex,
}

impl Plays {
    fn name(self) -> &'static str {
        match self {
            Plays::ClaudeCode => "claude",
            Plays::Codex => "codex",
        }
    }

    fn account_variable(self) -> &'static str {
        match self {
            Plays::ClaudeCode => "CLAUDE_CONFIG_DIR",
            Plays::Codex => "CODEX_HOME",
        }
    }
}

/// Claude Code ends a turn anyway after 8 continuations in a row.
const MAX_CONTINUATIONS: usize = 8;

/// How long a scripted step waits for a prompt or a file before the fake
/// gives up, so that a broken test fails instead of hanging.
const STEP_LIMIT: Duration = Duration::from_secs(30);

pub fn main(layout: &Layout, plays: Plays) -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match (plays, words.as_slice()) {
        (Plays::ClaudeCode, ["auth", "status", ..]) | (Plays::Codex, ["login", "status", ..]) => {
            auth_status(layout, plays)
        }
        (Plays::ClaudeCode, ["auth", "login", ..]) | (Plays::Codex, ["login", ..]) => {
            sign_in(layout, plays)
        }
        (Plays::Codex, ["queue", rest @ ..]) => queue(layout, rest),
        _ => Agent::start(layout, plays, &words).run(),
    }
}

/// The account a call is about: its folder variable, or `default`.
fn account_key(plays: Plays) -> String {
    std::env::var(plays.account_variable()).unwrap_or_else(|_| "default".to_string())
}

/// `claude auth status --json` or `codex login status`. Every account is
/// signed in unless `$HOME/fakes/harness/auth.json` says otherwise. Its
/// keys are folders (or `default`), and each value is `true`, `false`, or
/// `{"signed_in": true, "email": "...", "expires": "2027-01-30T17:04:11Z"}`.
fn auth_status(layout: &Layout, plays: Plays) -> ExitCode {
    let key = account_key(plays);
    let auth = read_json(&layout.harness().join("auth.json"));
    let entry = &auth[&key];
    let signed_in = entry
        .as_bool()
        .or_else(|| entry["signed_in"].as_bool())
        .unwrap_or(true);
    append_line(
        &layout.harness().join("log.jsonl"),
        &json!({"kind": "auth_status", "plays": plays.name(), "account": key, "signed_in": signed_in}),
    );
    match plays {
        // The shape of `claude auth status --json`, as far as the harness
        // accounts investigation read it.
        Plays::ClaudeCode => println!(
            "{}",
            json!({
                "loggedIn": signed_in,
                "email": if signed_in { entry["email"].clone() } else { Value::Null },
                "loginExpiresAt": if signed_in { entry["expires"].clone() } else { Value::Null },
            })
        ),
        Plays::Codex if signed_in => println!("Logged in using ChatGPT"),
        Plays::Codex => println!("Not logged in"),
    }
    if signed_in {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// `claude auth login` or `codex login`: asks for a code at the terminal,
/// as a real sign-in asks you to finish in a browser, then marks the
/// account signed in. A typed line that is not empty becomes the email.
/// The line `fail` makes the sign-in fail.
fn sign_in(layout: &Layout, plays: Plays) -> ExitCode {
    use std::io::{BufRead, IsTerminal, Write};
    let key = account_key(plays);
    let mut typed = String::new();
    if std::io::stdin().is_terminal() {
        let mut stderr = std::io::stderr();
        let _ = write!(stderr, "Paste the code from your browser: ");
        let _ = stderr.flush();
        let _ = std::io::stdin().lock().read_line(&mut typed);
    }
    let typed = typed.trim().to_string();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let overrides: Vec<&str> = ["ANTHROPIC_API_KEY", "CLAUDE_CODE_OAUTH_TOKEN"]
        .into_iter()
        .filter(|name| std::env::var_os(name).is_some())
        .collect();
    append_line(
        &layout.harness().join("log.jsonl"),
        &json!({
            "kind": "login",
            "plays": plays.name(),
            "account": key,
            "args": args,
            "terminal": std::io::stdin().is_terminal(),
            "overrides": overrides,
        }),
    );
    if typed == "fail" {
        eprintln!("sign-in failed");
        return ExitCode::FAILURE;
    }
    let path = layout.harness().join("auth.json");
    let mut auth = read_json(&path);
    if !auth.is_object() {
        auth = json!({});
    }
    auth[&key] = if typed.is_empty() {
        true.into()
    } else {
        json!({"signed_in": true, "email": typed})
    };
    write_json(&path, &auth);
    ExitCode::SUCCESS
}

/// `codex queue --thread <id> --message <text>`: leaves the message in that
/// session's inbox. The file `queue-fail` in the faults folder makes the
/// next one fail, and `queue-drop` makes the next one say it worked and
/// lose the message. Each call is logged, with its account.
fn queue(layout: &Layout, args: &[&str]) -> ExitCode {
    let value = |name: &str| {
        args.iter()
            .position(|arg| *arg == name)
            .and_then(|at| args.get(at + 1).copied())
    };
    let (Some(thread), Some(message)) = (value("--thread"), value("--message")) else {
        eprintln!("codex queue: --thread and --message are required");
        return ExitCode::from(2);
    };
    let failed = take_once(&layout.harness().join("faults/queue-fail"));
    let dropped = !failed && take_once(&layout.harness().join("faults/queue-drop"));
    append_line(
        &layout.harness().join("log.jsonl"),
        &json!({
            "kind": "queue",
            "thread": thread,
            "message": message,
            "account": account_key(Plays::Codex),
            "failed": failed,
            "dropped": dropped,
        }),
    );
    if failed {
        eprintln!("codex queue: failed on purpose");
        return ExitCode::FAILURE;
    }
    if !dropped {
        deliver(layout, thread, message);
    }
    ExitCode::SUCCESS
}

/// Puts a prompt in a session's inbox, as one file.
fn deliver(layout: &Layout, session: &str, text: &str) {
    let inbox = layout.harness().join("inbox").join(session);
    let _ = std::fs::create_dir_all(&inbox);
    let number = bump_counter(&layout.harness().join("inbox-counter"));
    let partial = inbox.join(format!(".{number:08}.partial"));
    if std::fs::write(&partial, text).is_ok() {
        let _ = std::fs::rename(&partial, inbox.join(format!("{number:08}.txt")));
    }
}

/// One running agent.
struct Agent {
    layout: Layout,
    plays: Plays,
    session: String,
    resumed: bool,
    cwd: PathBuf,
    permission_mode: Option<String>,
    hooks: Value,
    script: Value,
    /// Prompts given on the command line, used first.
    pending: VecDeque<String>,
    /// Wakes from `asyncRewake` hooks.
    wakes: Arc<Mutex<VecDeque<String>>>,
    background: HashMap<String, Child>,
    subagents: Vec<String>,
    /// Codex's hooks from `-c hooks=...`, as given.
    codex_hooks: Option<String>,
}

/// What a hook's answers mean for the agent.
#[derive(Default)]
struct HookResult {
    continued: Option<String>,
    refused: bool,
}

impl Agent {
    fn start(layout: &Layout, plays: Plays, args: &[&str]) -> Agent {
        let mut settings = None;
        let mut codex_hooks = None;
        let mut permission_mode = None;
        let mut resume = None;
        let mut prompts = Vec::new();
        let mut rest = args.iter();
        while let Some(arg) = rest.next() {
            match (plays, *arg) {
                (Plays::ClaudeCode, "--settings") => settings = rest.next().map(PathBuf::from),
                (Plays::ClaudeCode, "--permission-mode") => {
                    permission_mode = rest.next().map(|mode| mode.to_string());
                }
                (Plays::ClaudeCode, "--resume") | (Plays::Codex, "resume") => {
                    resume = rest.next().map(|id| id.to_string());
                }
                (Plays::Codex, "--sandbox") => {
                    permission_mode = rest.next().map(|mode| mode.to_string());
                }
                (Plays::Codex, "--approve-for-me") => {
                    permission_mode = Some("approve-for-me".into())
                }
                (Plays::Codex, "-c") => {
                    if let Some(text) = rest.next().and_then(|pair| pair.strip_prefix("hooks=")) {
                        codex_hooks = Some(text.to_string());
                    }
                }
                (_, flag) if flag.starts_with("--") => {}
                (_, prompt) => prompts.push(prompt.to_string()),
            }
        }
        let hooks = match plays {
            Plays::ClaudeCode => settings.map(|path| read_json(&path)).unwrap_or(Value::Null),
            Plays::Codex => Value::Null,
        };
        let cwd = std::env::current_dir().unwrap_or_default();
        let resumed = resume.is_some();
        let session = resume.unwrap_or_else(|| {
            let number = bump_counter(&layout.harness().join("sessions"));
            format!("00000000-0000-4000-8000-{number:012x}")
        });
        let mut agent = Agent {
            layout: layout.clone(),
            plays,
            session,
            resumed,
            script: find_script(layout, &cwd),
            cwd,
            permission_mode,
            hooks,
            pending: prompts.into(),
            wakes: Arc::new(Mutex::new(VecDeque::new())),
            background: HashMap::new(),
            subagents: Vec::new(),
            codex_hooks,
        };
        agent.log(json!({
            "kind": "start",
            "args": args,
            "cwd": agent.cwd,
            "env": std::env::vars().collect::<HashMap<_, _>>(),
            "resumed": resumed,
        }));
        if plays == Plays::Codex {
            agent.load_codex_hooks();
        }
        agent
    }

    fn run(mut self) -> ExitCode {
        if self.script["session_start"] != Value::Bool(false) {
            let source = if self.resumed { "resume" } else { "startup" };
            self.hook(
                "SessionStart",
                json!({"source": source, "model": "scripted"}),
            );
        }
        let steps = self.script["steps"].as_array().cloned().unwrap_or_default();
        for step in &steps {
            if let Err(problem) = self.step(step) {
                self.log(json!({"kind": "step_failed", "step": step, "problem": problem}));
                eprintln!("scripted harness: {problem}");
                return ExitCode::FAILURE;
            }
        }
        if self.script["then"] == "exit" {
            return self.exit("other");
        }
        // Idle: answer each prompt with an empty turn, until the terminal
        // closes.
        loop {
            if self.take_turn(None).is_err() {
                return ExitCode::FAILURE;
            }
            self.stop("", true);
        }
    }

    fn step(&mut self, step: &Value) -> Result<(), String> {
        let text = |key: &str| step[key].as_str().unwrap_or_default().to_string();
        match step["do"].as_str().unwrap_or_default() {
            "prompt" => self.take_turn(step["text"].as_str().map(str::to_string))?,
            "write" => {
                let path = self.cwd.join(text("path"));
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
                }
                std::fs::write(&path, text("text")).map_err(|e| e.to_string())?;
            }
            "delete" => {
                let _ = std::fs::remove_file(self.cwd.join(text("path")));
            }
            "run" => {
                let argv: Vec<String> = step["argv"]
                    .as_array()
                    .map(|args| {
                        args.iter()
                            .filter_map(|a| a.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                let Some((program, args)) = argv.split_first() else {
                    return Err("run needs argv".to_string());
                };
                let output = Command::new(program)
                    .args(args)
                    .current_dir(&self.cwd)
                    .stdin(Stdio::null())
                    .output()
                    .map_err(|error| format!("could not run {program}: {error}"))?;
                self.log(json!({
                    "kind": "run",
                    "argv": argv,
                    "code": output.status.code(),
                    "stdout": String::from_utf8_lossy(&output.stdout),
                    "stderr": String::from_utf8_lossy(&output.stderr),
                }));
            }
            "tool_batch" => {
                let mut payload = json!({"tool_calls": step["calls"].clone()});
                if let Some(agent) = step["agent_id"].as_str() {
                    payload["agent_id"] = agent.into();
                }
                self.hook("PostToolBatch", payload);
            }
            "tool_use" => {
                self.hook(
                    "PostToolUse",
                    json!({"tool_name": text("tool_name"), "tool_input": step["tool_input"].clone(), "tool_response": {}}),
                );
            }
            "background_start" => {
                let argv: Vec<String> = step["argv"]
                    .as_array()
                    .map(|args| {
                        args.iter()
                            .filter_map(|a| a.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_else(|| vec!["/bin/sleep".to_string(), "3600".to_string()]);
                let child = Command::new(&argv[0])
                    .args(&argv[1..])
                    .current_dir(&self.cwd)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .map_err(|error| error.to_string())?;
                self.log(json!({"kind": "background_start", "id": text("id"), "pid": child.id()}));
                self.background.insert(text("id"), child);
            }
            "background_end" => {
                if let Some(mut child) = self.background.remove(&text("id")) {
                    let _ = child.kill();
                    let _ = child.wait();
                }
            }
            "subagent_start" => {
                self.subagents.push(text("agent_id"));
                self.hook(
                    "SubagentStart",
                    json!({"agent_id": text("agent_id"), "agent_type": "general-purpose"}),
                );
            }
            "subagent_stop" => {
                let id = text("agent_id");
                self.subagents.retain(|agent| *agent != id);
                self.hook(
                    "SubagentStop",
                    json!({"agent_id": id, "agent_type": "general-purpose", "stop_hook_active": false}),
                );
            }
            "stop" => {
                let repeat = step["repeat_while_continued"].as_bool().unwrap_or(true);
                self.stop(&text("message"), repeat);
            }
            "stop_failure" => {
                self.hook(
                    "StopFailure",
                    json!({"error": text("error"), "error_message": text("message")}),
                );
            }
            "notification" => {
                self.hook(
                    "Notification",
                    json!({"notification_type": text("notification_type"), "message": text("message")}),
                );
            }
            "permission_request" => {
                self.hook(
                    "PermissionRequest",
                    json!({"tool_name": text("tool_name"), "tool_input": {}}),
                );
            }
            "hook" => {
                let times = step["times"].as_u64().unwrap_or(1);
                for _ in 0..times {
                    self.hook(&text("event"), step["payload"].clone());
                }
            }
            "wait_file" => {
                let path = PathBuf::from(text("path"));
                wait_until(|| path.exists().then_some(()))
                    .ok_or_else(|| format!("{} never appeared", path.display()))?;
            }
            "ignore_hangup" => {
                // SAFETY: changing how this process treats one signal.
                unsafe {
                    libc::signal(libc::SIGHUP, libc::SIG_IGN);
                }
            }
            "crash" => {
                self.log(json!({"kind": "crash"}));
                // SAFETY: this only sends a signal to this process.
                unsafe {
                    libc::kill(libc::getpid(), libc::SIGKILL);
                }
            }
            "exit" => {
                std::process::exit(match self.exit(&text("reason")) {
                    code if code == ExitCode::SUCCESS => 0,
                    _ => 1,
                });
            }
            other => return Err(format!("unknown step {other:?}")),
        }
        Ok(())
    }

    /// Codex runs its hooks only if its account trusts their exact text.
    fn load_codex_hooks(&mut self) {
        let Some(text) = &self.codex_hooks else {
            return;
        };
        let trusted = read_json(&self.layout.harness().join("codex-trust.json"));
        let key = account_key(Plays::Codex);
        let is_trusted = trusted[&key]
            .as_array()
            .is_some_and(|list| list.iter().any(|entry| entry == text.as_str()));
        if !is_trusted {
            self.log(json!({"kind": "hooks_untrusted", "account": key}));
            return;
        }
        match toml::from_str::<toml::Table>(&format!("hooks = {text}")) {
            Ok(table) => self.hooks = serde_json::to_value(&table).unwrap_or(Value::Null),
            Err(error) => self.log(json!({"kind": "hooks_unreadable", "error": error.to_string()})),
        }
    }

    /// Codex's `/hooks` (trust what it was started with) and `/clear` (a
    /// new conversation). Returns true when `text` was one of them.
    fn slash_command(&mut self, text: &str) -> bool {
        match (self.plays, text.trim()) {
            (Plays::Codex, "/hooks") => {
                let Some(hooks) = self.codex_hooks.clone() else {
                    return true;
                };
                let path = self.layout.harness().join("codex-trust.json");
                let mut trusted = read_json(&path);
                if !trusted.is_object() {
                    trusted = json!({});
                }
                let key = account_key(Plays::Codex);
                let mut list = trusted[&key].as_array().cloned().unwrap_or_default();
                list.push(hooks.into());
                trusted[&key] = list.into();
                write_json(&path, &trusted);
                self.log(json!({"kind": "hooks_trusted", "account": key}));
                self.load_codex_hooks();
                true
            }
            (Plays::Codex, "/clear") => {
                self.hook(
                    "SessionStart",
                    json!({"source": "clear", "model": "scripted"}),
                );
                true
            }
            _ => false,
        }
    }

    /// Starts a turn: with `given` text, or with the next prompt or wake.
    /// A slash command is done at once and starts no turn.
    fn take_turn(&mut self, given: Option<String>) -> Result<(), String> {
        let (text, woken) = match given {
            Some(text) => (text, false),
            None => loop {
                let (text, woken) = self.next_input().ok_or("no prompt arrived")?;
                if woken || !self.slash_command(&text) {
                    break (text, woken);
                }
            },
        };
        if woken {
            // A wake by `asyncRewake` starts a turn without a prompt event.
            self.log(json!({"kind": "woken", "text": text}));
            return Ok(());
        }
        let result = self.hook("UserPromptSubmit", json!({"prompt": text}));
        if result.refused {
            self.log(json!({"kind": "prompt_refused", "text": text}));
        }
        Ok(())
    }

    /// The next prompt: from the command line, a wake, or the inbox.
    /// Returns the text and whether it was a wake.
    fn next_input(&mut self) -> Option<(String, bool)> {
        if let Some(prompt) = self.pending.pop_front() {
            return Some((prompt, false));
        }
        let inbox = self.layout.harness().join("inbox").join(&self.session);
        let wakes = Arc::clone(&self.wakes);
        wait_until(|| {
            if let Some(wake) = wakes.lock().unwrap().pop_front() {
                return Some((wake, true));
            }
            let mut files: Vec<PathBuf> = std::fs::read_dir(&inbox)
                .ok()?
                .filter_map(|entry| Some(entry.ok()?.path()))
                .filter(|path| path.extension().is_some_and(|ext| ext == "txt"))
                .collect();
            files.sort();
            let first = files.into_iter().next()?;
            let text = std::fs::read_to_string(&first).ok()?;
            std::fs::remove_file(&first).ok()?;
            Some((text, false))
        })
    }

    /// Ends the turn with `Stop`. If a hook continues it, the agent
    /// stops again at once, up to Claude Code's limit.
    fn stop(&mut self, message: &str, repeat: bool) {
        let mut continued = false;
        for _ in 0..=MAX_CONTINUATIONS {
            let mut payload = json!({
                "stop_hook_active": continued,
                "last_assistant_message": message,
            });
            if self.plays == Plays::ClaudeCode {
                payload["background_tasks"] = self
                    .background
                    .iter()
                    .map(|(id, child)| json!({"id": id, "pid": child.id()}))
                    .collect::<Vec<_>>()
                    .into();
            }
            let result = self.hook("Stop", payload);
            match result.continued {
                Some(reason) => {
                    self.log(json!({"kind": "continued", "reason": reason}));
                    continued = true;
                    if !repeat {
                        return;
                    }
                }
                None => break,
            }
        }
        self.start_async(
            "Stop",
            json!({"stop_hook_active": false, "last_assistant_message": message}),
        );
    }

    fn exit(&mut self, reason: &str) -> ExitCode {
        self.hook(
            "SessionEnd",
            json!({"reason": if reason.is_empty() { "other" } else { reason }}),
        );
        for (_, mut child) in self.background.drain() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.log(json!({"kind": "exit"}));
        ExitCode::SUCCESS
    }

    fn payload(&self, event: &str, extra: Value) -> Value {
        let mut payload = json!({
            "session_id": self.session,
            "transcript_path": self.layout.harness().join("transcripts").join(format!("{}.jsonl", self.session)),
            "cwd": self.cwd,
            "hook_event_name": event,
        });
        if let Some(mode) = &self.permission_mode {
            payload["permission_mode"] = mode.clone().into();
        }
        if let Value::Object(extra) = extra {
            for (key, value) in extra {
                payload[key] = value;
            }
        }
        payload
    }

    /// The hooks listed for `event`, as `(command, timeout, async)`.
    fn hooks_for(&self, event: &str) -> Vec<(String, u64, bool)> {
        self.hooks["hooks"][event]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|group| group["hooks"].as_array().cloned().unwrap_or_default())
            .filter_map(|hook| {
                Some((
                    hook["command"].as_str()?.to_string(),
                    hook["timeout"].as_u64().unwrap_or(600),
                    hook["asyncRewake"].as_bool().unwrap_or(false),
                ))
            })
            .collect()
    }

    /// Runs every ordinary hook for `event`, together, and reads their
    /// answers.
    fn hook(&mut self, event: &str, extra: Value) -> HookResult {
        let payload = self.payload(event, extra);
        let hooks: Vec<_> = self
            .hooks_for(event)
            .into_iter()
            .filter(|(_, _, background)| !background)
            .collect();
        let runs: Vec<_> = hooks
            .into_iter()
            .map(|(command, timeout, _)| {
                let input = payload.to_string();
                let cwd = self.cwd.clone();
                std::thread::spawn(move || run_hook(&command, &input, &cwd, timeout))
            })
            .collect();
        let outputs: Vec<Value> = runs.into_iter().filter_map(|run| run.join().ok()).collect();

        let mut result = HookResult::default();
        for output in &outputs {
            let stdout: Value = serde_json::from_str(output["stdout"].as_str().unwrap_or_default())
                .unwrap_or(Value::Null);
            let blocked = stdout["decision"] == "block" || output["exit_code"] == 2;
            let reason = stdout["reason"]
                .as_str()
                .or_else(|| output["stderr"].as_str())
                .unwrap_or_default()
                .to_string();
            let context = stdout["hookSpecificOutput"]["additionalContext"].as_str();
            match event {
                "Stop" if blocked => result.continued = Some(reason),
                // In Claude Code, text added at `Stop` continues the turn,
                // as the book reads its documentation.
                "Stop" if self.plays == Plays::ClaudeCode && context.is_some() => {
                    result.continued = context.map(str::to_string);
                }
                "UserPromptSubmit" if blocked => result.refused = true,
                _ => {}
            }
        }
        self.log(json!({
            "kind": "hook",
            "event": event,
            "payload": payload,
            "outputs": outputs,
            "continued": result.continued,
            "refused": result.refused,
        }));
        result
    }

    /// Starts the `asyncRewake` hooks for `event` in the background. One
    /// that exits with 2 wakes the agent with its text.
    fn start_async(&self, event: &str, extra: Value) {
        let payload = self.payload(event, extra).to_string();
        for (command, timeout, background) in self.hooks_for(event) {
            if !background {
                continue;
            }
            let (input, cwd, wakes, layout) = (
                payload.clone(),
                self.cwd.clone(),
                Arc::clone(&self.wakes),
                self.layout.clone(),
            );
            std::thread::spawn(move || {
                let output = run_hook(&command, &input, &cwd, timeout);
                if output["exit_code"] != 2 {
                    return;
                }
                let text = output["stderr"].as_str().unwrap_or_default().to_string();
                let faults = layout.harness().join("faults");
                let copies = if take_once(&faults.join("drop-wake")) {
                    0
                } else if take_once(&faults.join("double-wake")) {
                    2
                } else {
                    1
                };
                append_line(
                    &layout.harness().join("log.jsonl"),
                    &json!({"kind": "wake_hook", "text": text, "copies": copies}),
                );
                let mut queue = wakes.lock().unwrap();
                for _ in 0..copies {
                    queue.push_back(text.clone());
                }
            });
        }
    }

    fn log(&self, mut entry: Value) {
        entry["session"] = self.session.clone().into();
        entry["plays"] = self.plays.name().into();
        entry["pid"] = std::process::id().into();
        entry["start_time"] = start_time_of(std::process::id()).into();
        entry["thread"] = std::env::var("KIKI_THREAD").ok().into();
        append_line(&self.layout.harness().join("log.jsonl"), &entry);
    }
}

/// Runs one hook command through a shell, as harnesses do, with the
/// payload on standard input.
fn run_hook(command: &str, input: &str, cwd: &Path, timeout: u64) -> Value {
    let call = kiki::outside::ProgramCall::new("/bin/sh")
        .args(["-c", command])
        .cwd(cwd)
        .env("CLAUDE_PROJECT_DIR", cwd.display().to_string());
    match kiki::outside::run_program(
        &call,
        Some(input.as_bytes()),
        Some(Duration::from_secs(timeout)),
    ) {
        Ok(output) => json!({
            "command": command,
            "exit_code": output.code,
            "stdout": output.stdout_text(),
            "stderr": output.stderr_text(),
        }),
        Err(error) => json!({"command": command, "exit_code": null, "error": error.to_string()}),
    }
}

fn find_script(layout: &Layout, cwd: &Path) -> Value {
    let scripts = layout.harness().join("scripts");
    let thread = std::env::var("KIKI_THREAD").unwrap_or_default();
    let folder = cwd
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    for name in [thread, folder, "default".to_string()] {
        if name.is_empty() {
            continue;
        }
        let path = scripts.join(format!("{name}.json"));
        if path.is_file() {
            let script = read_json(&path);
            // A bare list is the steps alone.
            return if script.is_array() {
                json!({"steps": script})
            } else {
                script
            };
        }
    }
    json!({"steps": []})
}

/// Checks `found` every few milliseconds until it gives an answer or the
/// step limit passes. Waiting for a condition, not for a fixed time.
fn wait_until<T>(mut found: impl FnMut() -> Option<T>) -> Option<T> {
    let deadline = Instant::now() + STEP_LIMIT;
    loop {
        if let Some(value) = found() {
            return Some(value);
        }
        if Instant::now() > deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(3));
    }
}

fn read_json(path: &Path) -> Value {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or(Value::Null)
}

fn write_json(path: &Path, value: &Value) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, value.to_string());
}
