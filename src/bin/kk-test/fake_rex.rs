//! The fake Rex server. It speaks the same control protocol as the real
//! one, so kiki's real client talks to it: JSON messages over a WebSocket
//! on a Unix socket, protocol `rex.control.v1`, API revision 24. The shapes
//! follow the probe of Rex 0.1.0-preview.25 (`journal/tools/rex-runtime/`).
//!
//! It takes the same command line that kiki gives the real server:
//! `rex --autostart=false server run --listen unix://<socket> ...`.
//!
//! A "terminal" here is a plain child process, with no screen. Like the real
//! server, it:
//!
//! - starts a missing folder's program in the home folder instead;
//! - fails a whole `session.create` when the program is missing;
//! - closes a terminal's block and window when its program ends, and keeps
//!   the session;
//! - sends hang-up to a terminal's process group when it is closed, so a
//!   program that left its group survives;
//! - accepts unknown parameters silently, and lets labels repeat;
//! - numbers events from 1 on each connection.
//!
//! One difference: if the fake server is killed with `SIGKILL`, its
//! programs keep running. The real server's terminals would hang up the
//! ordinary ones. Tests that need that must end the programs themselves.
//!
//! The fake records every request in `$HOME/fakes/rex/requests.jsonl` and
//! each start in `starts.jsonl`. A fault file in `$HOME/fakes/rex/faults/`
//! changes the next request with that method, once:
//!
//! ```json
//! {"method": "session.create", "action": "drop_reply"}
//! ```
//!
//! | Action         | Effect                                                  |
//! | -------------- | ------------------------------------------------------- |
//! | `drop_reply`   | do the work, send no reply                              |
//! | `fail`         | do nothing, reply with an error                         |
//! | `twice`        | do the work twice, reply about the first                |
//! | `wrong_cwd`    | start the program in the home folder                    |
//! | `keep_running` | reply that it closed, but leave the program running     |
//! | `ignore`       | act as if the terminal option named by `"setting"` were |
//! |                | unknown, and reply as if all went well                  |
//!
//! Real Rex accepts unknown parameters silently (measured), so an older
//! server would ignore a setting it does not know. With `ignore` on
//! `"shell"`, the fake runs the program through `/bin/sh`, as a login shell
//! would, instead of as the terminal's own process. Each ignored setting
//! is recorded in `ignored.jsonl`.
//!
//! It also plays macOS's `open -a <app>`, which `kk switch` runs to open
//! Rex.app. It records each call in `opened.jsonl`. If `open-fails` exists
//! it fails. If `viewer-on-open.json` exists, its list of viewers becomes
//! `viewers.json`, as if the app had started and attached.
//!
//! A terminal whose block id is listed in `shown.json` has an owner in
//! `session.list_blocks`, as a terminal that Rex.app shows does.
//!
//! `client.list` answers with the viewers in `viewers.json`, a list such
//! as `[{"client_id": "client:1", "kind": "app", "name": "Rex"}]`.
//! `client.perform` succeeds for a listed viewer, unless a fault fails it,
//! as a viewer with Remote Control off would.
//!
//! While `$HOME/fakes/rex/reuse-ids` exists, ids restart from 1 on every
//! server start, as if a restarted server reused them. A number in
//! `$HOME/fakes/rex/api-revision` makes the server speak that older API
//! revision.

use std::collections::HashMap;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kiki::outside::clock::utc_text;
use kiki::outside::fake::{Layout, append_line, bump_counter, start_time_of, take_fault};
use serde_json::{Value, json};
use tungstenite::handshake::server::{Request, Response};
use tungstenite::http::HeaderValue;
use tungstenite::{Message, WebSocket};

const API_REVISION: i64 = 24;

pub fn main(layout: &Layout) -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let rest = match words.as_slice() {
        ["--autostart=false", "server", "run", rest @ ..] => rest,
        ["-a", app] => return open_app(layout, app),
        _ => {
            eprintln!("fake rex: only `rex --autostart=false server run ...` is played");
            return ExitCode::from(2);
        }
    };
    let Some(socket) = flag(rest, "--listen").and_then(|listen| listen.strip_prefix("unix://"))
    else {
        eprintln!("fake rex: --listen unix://<path> is required");
        return ExitCode::from(2);
    };
    let socket = PathBuf::from(socket);

    let listener = match UnixListener::bind(&socket) {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("listen unix://{}: bind: {error}", socket.display());
            return ExitCode::from(1);
        }
    };

    let dir = layout.rex();
    let start = bump_counter(&dir.join("starts"));
    let server = Arc::new(Server {
        layout: layout.clone(),
        instance_id: format!("fake-instance-{start:04}"),
        id_prefix: if dir.join("reuse-ids").exists() {
            String::new()
        } else {
            format!("{start}-")
        },
        started_at: utc_text(layout.now_ms()),
        socket: socket.clone(),
        state: Mutex::new(State::default()),
        next_connection: AtomicU64::new(0),
    });
    append_line(
        &dir.join("starts.jsonl"),
        &json!({
            "pid": std::process::id(),
            "start_time": start_time_of(std::process::id()),
            "instance_id": server.instance_id,
            "args": std::env::args().collect::<Vec<_>>(),
            "env": std::env::vars().collect::<HashMap<_, _>>(),
            "cwd": std::env::current_dir().unwrap_or_default(),
        }),
    );

    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let server = Arc::clone(&server);
        std::thread::spawn(move || server.serve(stream));
    }
    ExitCode::SUCCESS
}

fn flag<'a>(args: &[&'a str], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|arg| *arg == name)
        .and_then(|at| args.get(at + 1).copied())
}

struct Server {
    layout: Layout,
    instance_id: String,
    id_prefix: String,
    started_at: String,
    socket: PathBuf,
    state: Mutex<State>,
    next_connection: AtomicU64,
}

#[derive(Default)]
struct State {
    counter: u64,
    sessions: Vec<Session>,
    /// Connections that asked for events.
    listeners: Vec<Sender<Value>>,
}

struct Session {
    id: String,
    label: String,
    windows: Vec<Window>,
}

struct Window {
    id: String,
    label: String,
    blocks: Vec<Block>,
}

struct Block {
    id: String,
    label: String,
    pid: i32,
}

/// An error reply: `(code, message)`.
type Refusal = (&'static str, String);

impl Server {
    fn serve(self: Arc<Self>, stream: UnixStream) {
        let connection = self.next_connection.fetch_add(1, Ordering::SeqCst) + 1;
        let Ok(mut socket) = accept(stream) else {
            return;
        };
        // Wait for the client's hello, then welcome it.
        let hello = match read_text(&mut socket) {
            Some(Ok(hello)) => hello,
            _ => return,
        };
        if hello["type"] != "hello" {
            return;
        }
        let spoken = std::fs::read_to_string(self.layout.rex().join("api-revision"))
            .ok()
            .and_then(|text| text.trim().parse().ok())
            .unwrap_or(API_REVISION);
        let revision = hello["api_revision"].as_i64().unwrap_or(spoken).min(spoken);
        let welcome = json!({
            "type": "welcome",
            "protocol": "rex.control.v1",
            "api_revision": revision,
            "client": {
                "id": format!("client:{}{connection}", self.id_prefix),
                "reconnect_token": format!("token-{connection}"),
                "resumed": false,
            },
            "limits": {"max_message_bytes": 1_048_576},
        });
        if socket.send(Message::text(welcome.to_string())).is_err() {
            return;
        }

        // Short read timeouts let one thread both answer requests and pass
        // on events.
        let _ = socket
            .get_ref()
            .set_read_timeout(Some(Duration::from_millis(10)));
        let (events_in, events_out) = channel::<Value>();
        let mut events_out = Some(events_out);
        let mut events: Option<Receiver<Value>> = None;
        let mut seq = 0u64;
        loop {
            if let Some(receiver) = &events {
                while let Ok(event) = receiver.try_recv() {
                    seq += 1;
                    let mut message = event;
                    message["seq"] = seq.into();
                    if socket.send(Message::text(message.to_string())).is_err() {
                        return;
                    }
                }
            }
            let request = match read_text(&mut socket) {
                None => continue,
                Some(Ok(request)) => request,
                Some(Err(())) => return,
            };
            if request["type"] != "request" {
                continue;
            }
            let method = request["method"].as_str().unwrap_or_default().to_string();
            let payload = request.get("payload").cloned().unwrap_or(Value::Null);
            append_line(
                &self.layout.rex().join("requests.jsonl"),
                &json!({
                    "connection": connection,
                    "instance_id": self.instance_id,
                    "method": method,
                    "payload": payload,
                }),
            );
            if matches!(method.as_str(), "session.bootstrap" | "session.attach_all")
                && events.is_none()
            {
                self.state.lock().unwrap().listeners.push(events_in.clone());
                events = events_out.take();
            }
            let fault = take_fault(&self.layout.rex().join("faults"), |fault| {
                fault["method"] == method.as_str()
            });
            let mut action = fault
                .as_ref()
                .and_then(|fault| fault["action"].as_str())
                .unwrap_or("")
                .to_string();
            if action == "ignore" {
                let setting = fault
                    .as_ref()
                    .and_then(|fault| fault["setting"].as_str())
                    .unwrap_or_default();
                append_line(
                    &self.layout.rex().join("ignored.jsonl"),
                    &json!({"method": method, "setting": setting}),
                );
                action = format!("ignore:{setting}");
            }
            let result = if action == "fail" {
                Err((
                    "internal",
                    fault
                        .as_ref()
                        .and_then(|fault| fault["message"].as_str())
                        .unwrap_or("failed on purpose")
                        .to_string(),
                ))
            } else {
                let first = self.handle(&method, &payload, &action);
                if action == "twice" {
                    let _ = self.handle(&method, &payload, &action);
                }
                first
            };
            if action == "drop_reply" {
                continue;
            }
            let mut reply = json!({"type": "response", "id": request["id"]});
            match result {
                Ok(payload) => reply["payload"] = payload,
                Err((code, message)) => {
                    reply["error"] = json!({"code": code, "message": message, "status": 500});
                }
            }
            if socket.send(Message::text(reply.to_string())).is_err() {
                return;
            }
            if method == "server.stop" {
                self.stop();
            }
        }
    }

    fn handle(
        self: &Arc<Self>,
        method: &str,
        payload: &Value,
        action: &str,
    ) -> Result<Value, Refusal> {
        let text = |key: &str| payload[key].as_str().unwrap_or_default().to_string();
        match method {
            "server.status" => Ok(json!({
                "instance_id": self.instance_id,
                "pid": std::process::id(),
                "started_at": self.started_at,
                "session_count": self.state.lock().unwrap().sessions.len(),
                "exit_empty": false,
            })),
            "server.version" => Ok(json!({
                "api_revision": API_REVISION,
                "rex_version": "0.1.0-fake",
                "commit": "fake",
                "built_at": "2026-11-25T21:59:11Z",
                "platform": std::env::consts::OS,
                "dirty": false,
            })),
            "server.stop" | "session.bootstrap" | "session.attach_all" | "session.attach" => {
                Ok(json!({}))
            }
            "session.create" => self.create_session(payload, action),
            "session.new_window" => self.new_window(&text("session_id"), payload, action),
            "session.list" => {
                let state = self.state.lock().unwrap();
                Ok(
                    json!({"sessions": state.sessions.iter().map(|session| json!({
                    "session_id": session.id,
                    "label": session.label,
                    "window_count": session.windows.len(),
                })).collect::<Vec<_>>()}),
                )
            }
            "session.list_blocks" | "session.view" => {
                let shown = shown(&self.layout);
                let state = self.state.lock().unwrap();
                let session = find_session(&state, &text("session_id"))?;
                Ok(json!({"blocks": session.windows.iter().flat_map(|window| {
                    let shown = &shown;
                    window.blocks.iter().map(move |block| json!({
                        "block_id": block.id,
                        "window_id": window.id,
                        "window_label": window.label,
                        "label": block.label,
                        "flavor": "com.superlogical.terminal.shell",
                        "owner": if shown.contains(&block.id) {
                            json!("client:1")
                        } else {
                            Value::Null
                        },
                    }))
                }).collect::<Vec<_>>()}))
            }
            "session.set_label" => {
                let mut state = self.state.lock().unwrap();
                let id = text("session_id");
                let session = state
                    .sessions
                    .iter_mut()
                    .find(|session| session.id == id)
                    .ok_or(("not_found", format!("no session {id}")))?;
                session.label = text("label");
                Ok(json!({}))
            }
            "session.list_clients" | "client.list" => Ok(json!({"clients": viewers(&self.layout)})),
            "client.perform" => {
                let client = text("client_id");
                let listed = viewers(&self.layout).as_array().is_some_and(|list| {
                    list.iter()
                        .any(|viewer| viewer["client_id"] == client.as_str())
                });
                if !listed {
                    return Err(("not_found", format!("no client {client}")));
                }
                Ok(json!({}))
            }
            "session.destroy" => {
                let id = text("session_id");
                let removed = {
                    let mut state = self.state.lock().unwrap();
                    let at = state.sessions.iter().position(|session| session.id == id);
                    at.map(|at| state.sessions.remove(at))
                };
                let session = removed.ok_or(("not_found", format!("no session {id}")))?;
                if action != "keep_running" {
                    for window in &session.windows {
                        for block in &window.blocks {
                            hang_up(block.pid);
                        }
                    }
                }
                self.emit("session_destroyed", json!({"session_id": id}));
                Ok(json!({}))
            }
            "block.close" => {
                let (session_id, block_id) = (text("session_id"), text("block_id"));
                let block = self
                    .remove_block(&session_id, &block_id)
                    .ok_or(("not_found", format!("no block {block_id}")))?;
                if action != "keep_running" {
                    hang_up(block.pid);
                }
                Ok(json!({"block_id": block_id, "revision": 2}))
            }
            "com.superlogical.terminal.process" => {
                let state = self.state.lock().unwrap();
                let block_id = text("block_id");
                let pid = state
                    .sessions
                    .iter()
                    .flat_map(|session| &session.windows)
                    .flat_map(|window| &window.blocks)
                    .find(|block| block.id == block_id)
                    .map(|block| block.pid)
                    .ok_or(("not_found", format!("no block {block_id}")))?;
                Ok(json!({"child": {"pid": pid}}))
            }
            _ => Err(("not_found", format!("unknown method {method}"))),
        }
    }

    fn next_id(&self, state: &mut State, kind: &str) -> String {
        state.counter += 1;
        format!("{kind}:{}{}", self.id_prefix, state.counter)
    }

    fn create_session(self: &Arc<Self>, payload: &Value, action: &str) -> Result<Value, Refusal> {
        let mut state = self.state.lock().unwrap();
        let session_id = self.next_id(&mut state, "session");
        let mut windows = Vec::new();
        let mut replies = Vec::new();
        for spec in payload["initial_windows"].as_array().into_iter().flatten() {
            match self.start_window(&mut state, &session_id, spec, action) {
                Ok(window) => {
                    replies.push(json!({"window_id": window.id, "block_ids": window.blocks.iter().map(|b| &b.id).collect::<Vec<_>>()}));
                    windows.push(window);
                }
                Err(refusal) => {
                    // The whole call fails and leaves no session.
                    for window in &windows {
                        for block in &window.blocks {
                            hang_up(block.pid);
                        }
                    }
                    return Err(refusal);
                }
            }
        }
        state.sessions.push(Session {
            id: session_id.clone(),
            label: payload["label"].as_str().unwrap_or_default().to_string(),
            windows,
        });
        drop(state);
        self.emit("session_created", json!({"session_id": session_id}));
        Ok(json!({"session_id": session_id, "initial_windows": replies}))
    }

    fn new_window(
        self: &Arc<Self>,
        session_id: &str,
        payload: &Value,
        action: &str,
    ) -> Result<Value, Refusal> {
        let mut state = self.state.lock().unwrap();
        find_session(&state, session_id)?;
        let window = self.start_window(&mut state, session_id, payload, action)?;
        let reply = json!({"window_id": window.id, "block_ids": window.blocks.iter().map(|b| &b.id).collect::<Vec<_>>()});
        if let Some(session) = state
            .sessions
            .iter_mut()
            .find(|session| session.id == session_id)
        {
            session.windows.push(window);
        }
        Ok(reply)
    }

    /// Starts one window with one terminal. The caller holds the state lock.
    fn start_window(
        self: &Arc<Self>,
        state: &mut State,
        session_id: &str,
        spec: &Value,
        action: &str,
    ) -> Result<Window, Refusal> {
        let window_id = self.next_id(state, "window");
        let block_id = self.next_id(state, "block");
        let block = &spec["layout"]["block"];
        let mut options = block["options"].clone();
        let ignored = action.strip_prefix("ignore:");
        if let (Some(setting), Some(map)) = (ignored, options.as_object_mut()) {
            map.remove(setting);
        }
        let mut command: Vec<String> = options["command"]
            .as_array()
            .map(|args| {
                args.iter()
                    .filter_map(|arg| arg.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_else(|| vec!["/bin/sh".to_string()]);
        // With `shell` ignored, a shell starts the program as its child.
        if ignored == Some("shell") {
            let mut wrapped = vec![
                "/bin/sh".to_string(),
                "-c".to_string(),
                "\"$@\"".to_string(),
                "sh".to_string(),
            ];
            wrapped.append(&mut command);
            command = wrapped;
        }
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| "/".into());
        // Rex accepts a folder that does not exist and starts in the home
        // folder instead (measured).
        let cwd = options["cwd"]
            .as_str()
            .map(PathBuf::from)
            .filter(|dir| dir.is_dir() && action != "wrong_cwd")
            .unwrap_or(home);
        let log_dir = self.layout.rex().join("blocks");
        let _ = std::fs::create_dir_all(&log_dir);
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_dir.join(format!("{}.log", block_id.replace(':', "-"))))
            .map_err(|error| ("internal", error.to_string()))?;
        let mut program = Command::new(&command[0]);
        program
            .args(&command[1..])
            .current_dir(&cwd)
            .env("REX_BLOCK", &block_id)
            .env(
                "REX_BIN_DIR",
                std::env::current_exe()
                    .ok()
                    .and_then(|exe| Some(exe.parent()?.to_path_buf()))
                    .unwrap_or_default(),
            )
            .stdin(Stdio::null())
            .envs(
                std::fs::read_to_string(self.layout.no_flush())
                    .ok()
                    .map(|library| ("DYLD_INSERT_LIBRARIES", library)),
            )
            .stdout(
                log.try_clone()
                    .map_err(|error| ("internal", error.to_string()))?,
            )
            .stderr(log);
        // A terminal's program leads its own session and process group, so
        // hang-up reaches the group, as when a real terminal closes.
        // SAFETY: `setsid` is safe between fork and exec.
        unsafe {
            program.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        let mut child = program.spawn().map_err(|error| {
            (
                "internal",
                format!(
                    "terminal: posix_spawn {}: {error} (status=500 code=internal)",
                    command[0]
                ),
            )
        })?;
        let pid = child.id() as i32;
        // The test kit ends leftover terminals from this list.
        append_line(
            &self.layout.rex().join("blocks.jsonl"),
            &json!({"block_id": block_id, "pid": pid, "start_time": start_time_of(pid as u32)}),
        );
        let server = Arc::clone(self);
        let (watched_session, watched_block) = (session_id.to_string(), block_id.clone());
        std::thread::spawn(move || {
            let status = child.wait().ok();
            server.remove_block(&watched_session, &watched_block);
            server.emit(
                "block_closed",
                json!({
                    "session_id": watched_session,
                    "block_id": watched_block,
                    "exit_code": status.and_then(|status| status.code()),
                }),
            );
        });
        Ok(Window {
            id: window_id,
            label: spec["window_label"]
                .as_str()
                .unwrap_or_default()
                .to_string(),
            blocks: vec![Block {
                id: block_id,
                label: block["label"].as_str().unwrap_or_default().to_string(),
                pid,
            }],
        })
    }

    /// Takes a block out of its session. A window with no block left
    /// closes; the session stays, as in the real server.
    fn remove_block(&self, session_id: &str, block_id: &str) -> Option<Block> {
        let mut state = self.state.lock().unwrap();
        let session = state
            .sessions
            .iter_mut()
            .find(|session| session.id == session_id)?;
        let window = session
            .windows
            .iter_mut()
            .find(|window| window.blocks.iter().any(|block| block.id == block_id))?;
        let at = window
            .blocks
            .iter()
            .position(|block| block.id == block_id)?;
        let block = window.blocks.remove(at);
        session.windows.retain(|window| !window.blocks.is_empty());
        Some(block)
    }

    fn emit(&self, name: &str, payload: Value) {
        let mut state = self.state.lock().unwrap();
        state.listeners.retain(|listener| {
            listener
                .send(json!({"type": "event", "event": name, "payload": payload}))
                .is_ok()
        });
    }

    fn stop(&self) -> ! {
        let state = self.state.lock().unwrap();
        for session in &state.sessions {
            for window in &session.windows {
                for block in &window.blocks {
                    hang_up(block.pid);
                }
            }
        }
        let _ = std::fs::remove_file(&self.socket);
        std::process::exit(0);
    }
}

fn find_session<'a>(state: &'a State, id: &str) -> Result<&'a Session, Refusal> {
    state
        .sessions
        .iter()
        .find(|session| session.id == id)
        .ok_or(("not_found", format!("no session {id}")))
}

/// Plays `open -a <app>`. See the module's comment.
fn open_app(layout: &Layout, app: &str) -> ExitCode {
    let dir = layout.rex();
    let _ = std::fs::create_dir_all(&dir);
    append_line(&dir.join("opened.jsonl"), &json!({"app": app}));
    if dir.join("open-fails").exists() {
        eprintln!("fake open: Unable to find application named '{app}'");
        return ExitCode::from(1);
    }
    if let Ok(bytes) = std::fs::read(dir.join("viewer-on-open.json")) {
        let partial = dir.join(".viewers.partial");
        let _ = std::fs::write(&partial, bytes);
        let _ = std::fs::rename(&partial, dir.join("viewers.json"));
    }
    ExitCode::SUCCESS
}

/// Terminals that a test says Rex.app shows, from
/// `$HOME/fakes/rex/shown.json`: a list of block ids. A shown terminal has
/// an owner, as a viewed one does in the real server (measured with a test
/// client; `docs/reference/book/13-architecture/terminal-runtime.md#showing-a-thread`).
fn shown(layout: &Layout) -> Vec<String> {
    std::fs::read(layout.rex().join("shown.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Vec<String>>(&bytes).ok())
        .unwrap_or_default()
}

/// Viewers that a test says are attached, from `$HOME/fakes/rex/viewers.json`.
fn viewers(layout: &Layout) -> Value {
    std::fs::read(layout.rex().join("viewers.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_else(|| json!([]))
}

/// Sends hang-up to a terminal's whole process group.
fn hang_up(pid: i32) {
    // SAFETY: this only sends a signal.
    unsafe {
        libc::kill(-pid, libc::SIGHUP);
    }
}

/// Accepts a WebSocket on `/api/control` and agrees on its protocol.
fn accept(stream: UnixStream) -> Result<WebSocket<UnixStream>, ()> {
    let callback = |request: &Request, mut response: Response| {
        if request.uri().path() != "/api/control" {
            let mut refused = tungstenite::handshake::server::ErrorResponse::new(Some(
                "only /api/control is played".to_string(),
            ));
            *refused.status_mut() = tungstenite::http::StatusCode::NOT_FOUND;
            return Err(refused);
        }
        response.headers_mut().insert(
            "Sec-WebSocket-Protocol",
            HeaderValue::from_static("rex.control.v1"),
        );
        Ok(response)
    };
    tungstenite::accept_hdr(stream, callback).map_err(|_| ())
}

/// Reads the next text message. `None` means nothing arrived before the
/// read timeout; `Some(Err)` means the connection is over.
fn read_text(socket: &mut WebSocket<UnixStream>) -> Option<Result<Value, ()>> {
    match socket.read() {
        Ok(Message::Text(text)) => Some(serde_json::from_str(text.as_str()).map_err(|_| ())),
        Ok(Message::Close(_)) => Some(Err(())),
        Ok(_) => None,
        Err(tungstenite::Error::Io(error))
            if matches!(
                error.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ) =>
        {
            None
        }
        Err(_) => Some(Err(())),
    }
}
