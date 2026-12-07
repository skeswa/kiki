//! Rex, which keeps kiki's terminals alive in the background.
//!
//! Kiki starts its own Rex server and talks to it over the control API:
//! [JSON] messages over a [WebSocket] on a [Unix socket]. The shapes below
//! come from the probe of Rex 0.1.0-preview.25, control API revision 24
//! (`journal/tools/rex-runtime/` and
//! `journal/evidence/rex-terminal-runtime/2026-11-27/`).
//!
//! A Rex id, label, or reply never proves that a process ended or that an
//! agent is idle. See `docs/reference/book/13-architecture/terminal-runtime.md#who-owns-what`.
//!
//! [JSON]: https://www.json.org/
//! [WebSocket]: https://developer.mozilla.org/en-US/docs/Web/API/WebSockets_API
//! [Unix socket]: https://en.wikipedia.org/wiki/Unix_domain_socket

use std::collections::VecDeque;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};
use tungstenite::client::IntoClientRequest;
use tungstenite::http::HeaderValue;
use tungstenite::{Message, WebSocket};

use super::{OutsideError, ProgramCall};

/// The control API revision kiki asks for.
pub const API_REVISION: i64 = 24;

/// The block type of a terminal that runs one program.
pub const SHELL_FLAVOR: &str = "com.superlogical.terminal.shell";

/// What kiki needs to start its dedicated server. See
/// `docs/reference/book/13-architecture/terminal-runtime.md#the-dedicated-server`.
#[derive(Debug, Clone)]
pub struct ServerSpec {
    /// The socket, `<state_dir>/rex/server.sock`.
    pub socket: PathBuf,
    /// Rex's own state folder, `<state_dir>/rex/state`.
    pub state_dir: PathBuf,
    /// The configuration file, `<state_dir>/rex/init.lua`.
    pub config: PathBuf,
    /// The server's whole environment. Every terminal inherits it.
    pub env: Vec<(String, String)>,
    /// Where the server's own output goes.
    pub log: Option<PathBuf>,
}

/// A way to start and reach a Rex server.
pub trait Rex: Send + Sync {
    /// The exact command line of the dedicated server, program first.
    /// Kiki also compares a running server's arguments with this list.
    fn server_command(&self, spec: &ServerSpec) -> Vec<String>;

    /// Starts the server, detached, with exactly the environment in
    /// `spec`, and returns its process number. It does not wait for the
    /// socket.
    fn start_server(&self, spec: &ServerSpec) -> Result<i32, OutsideError>;

    /// Opens a control connection. Each call waits at most `timeout` for
    /// its reply.
    fn connect(&self, socket: &Path, timeout: Duration)
    -> Result<Box<dyn RexConnection>, RexError>;

    /// Opens Rex.app, the viewer, if it is closed: `open -a <app>`. It
    /// returns once macOS has started the app, which may not have
    /// attached to the server yet.
    fn open_app(&self, app: &Path) -> Result<(), OutsideError>;
}

/// One open control connection.
pub trait RexConnection: Send {
    /// The server's `welcome` message.
    fn welcome(&self) -> &Value;

    /// The process at the other end of the socket, as the operating system
    /// reports it.
    fn peer_pid(&self) -> Option<i32>;

    /// Sends one request and waits for its reply.
    fn call(&mut self, method: &str, payload: Value) -> Result<Value, RexError>;

    /// Waits up to `timeout` for the next event. Events are only hints:
    /// those sent while disconnected are lost.
    fn next_event(&mut self, timeout: Duration) -> Result<Option<Value>, RexError>;
}

/// Why a Rex call gave no answer.
#[derive(Debug)]
pub enum RexError {
    /// Nothing listens on the socket.
    NoServer(std::io::Error),
    /// The reply did not come in time. The request may still have run.
    TimedOut { method: String },
    /// The server answered with an error.
    Refused {
        method: String,
        code: String,
        message: String,
    },
    /// The connection closed.
    Closed,
    /// A message kiki could not read, or another failure.
    Protocol(String),
}

impl std::fmt::Display for RexError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RexError::NoServer(error) => write!(f, "no Rex server answers: {error}"),
            RexError::TimedOut { method } => write!(f, "Rex did not answer {method} in time"),
            RexError::Refused {
                method,
                code,
                message,
            } => write!(f, "Rex refused {method} ({code}): {message}"),
            RexError::Closed => write!(f, "the Rex connection closed"),
            RexError::Protocol(detail) => write!(f, "Rex sent something unexpected: {detail}"),
        }
    }
}

/// The `rex` program and its control API.
pub struct RexCli {
    program: PathBuf,
    /// The program that opens an app, macOS's `open`.
    opener: PathBuf,
}

impl RexCli {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        RexCli {
            program: program.into(),
            opener: PathBuf::from("/usr/bin/open"),
        }
    }

    /// Uses another program in place of `open`, as the test program does,
    /// so no test opens a real app.
    pub fn with_opener(mut self, opener: impl Into<PathBuf>) -> Self {
        self.opener = opener.into();
        self
    }
}

impl Rex for RexCli {
    fn server_command(&self, spec: &ServerSpec) -> Vec<String> {
        vec![
            self.program.to_string_lossy().into_owned(),
            "--autostart=false".to_string(),
            "server".to_string(),
            "run".to_string(),
            "--listen".to_string(),
            format!("unix://{}", spec.socket.display()),
            "--state-dir".to_string(),
            spec.state_dir.display().to_string(),
            "--config".to_string(),
            spec.config.display().to_string(),
            "--restore=false".to_string(),
            "--max-sessions".to_string(),
            "0".to_string(),
            "--max-blocks".to_string(),
            "0".to_string(),
        ]
    }

    fn start_server(&self, spec: &ServerSpec) -> Result<i32, OutsideError> {
        let command = self.server_command(spec);
        let mut call = ProgramCall::new(&command[0]).args(command[1..].iter().cloned());
        call.clear_env = true;
        call.set_env = spec.env.clone();
        call.cwd = Some(PathBuf::from("/"));
        let child = super::spawn_detached(&call, spec.log.as_deref())?;
        let pid = child.id() as i32;
        super::reap_later(child);
        Ok(pid)
    }

    fn connect(
        &self,
        socket: &Path,
        timeout: Duration,
    ) -> Result<Box<dyn RexConnection>, RexError> {
        Ok(Box::new(Control::open(socket, timeout)?))
    }

    fn open_app(&self, app: &Path) -> Result<(), OutsideError> {
        let call = ProgramCall::new(&self.opener)
            .arg("-a")
            .arg(app.display().to_string());
        super::run_program(&call, None, Some(Duration::from_secs(30)))?.check("open")?;
        Ok(())
    }
}

/// A control connection over the WebSocket protocol `rex.control.v1`.
struct Control {
    socket: WebSocket<UnixStream>,
    welcome: Value,
    peer_pid: Option<i32>,
    next_id: u64,
    events: VecDeque<Value>,
    timeout: Duration,
}

impl Control {
    fn open(path: &Path, timeout: Duration) -> Result<Control, RexError> {
        let stream = UnixStream::connect(path).map_err(RexError::NoServer)?;
        let peer_pid = peer_pid(&stream);
        stream
            .set_read_timeout(Some(timeout))
            .and_then(|()| stream.set_write_timeout(Some(timeout)))
            .map_err(|error| RexError::Protocol(error.to_string()))?;
        let mut request = "ws://localhost/api/control"
            .into_client_request()
            .map_err(|error| RexError::Protocol(error.to_string()))?;
        request.headers_mut().insert(
            "Sec-WebSocket-Protocol",
            HeaderValue::from_static("rex.control.v1"),
        );
        let (socket, _) = tungstenite::client(request, stream).map_err(|error| match error {
            tungstenite::HandshakeError::Failure(error) => RexError::Protocol(error.to_string()),
            tungstenite::HandshakeError::Interrupted(_) => RexError::TimedOut {
                method: "the handshake".to_string(),
            },
        })?;
        let mut control = Control {
            socket,
            welcome: Value::Null,
            peer_pid,
            next_id: 0,
            events: VecDeque::new(),
            timeout,
        };
        control.send(&json!({
            "type": "hello",
            "api_revision": API_REVISION,
            "client": {"kind": "cli", "name": "kiki", "version": env!("CARGO_PKG_VERSION")},
        }))?;
        let welcome = control.read("hello")?;
        if welcome["type"] != "welcome" {
            return Err(RexError::Protocol(format!(
                "expected a welcome, got {welcome}"
            )));
        }
        control.welcome = welcome;
        Ok(control)
    }

    fn send(&mut self, message: &Value) -> Result<(), RexError> {
        self.socket
            .send(Message::text(message.to_string()))
            .map_err(|error| io_error("a request", error))
    }

    fn read(&mut self, waiting_for: &str) -> Result<Value, RexError> {
        loop {
            let message = self
                .socket
                .read()
                .map_err(|error| io_error(waiting_for, error))?;
            match message {
                Message::Text(text) => {
                    return serde_json::from_str(text.as_str())
                        .map_err(|error| RexError::Protocol(error.to_string()));
                }
                Message::Close(_) => return Err(RexError::Closed),
                // The library answers pings by itself.
                _ => continue,
            }
        }
    }
}

impl RexConnection for Control {
    fn welcome(&self) -> &Value {
        &self.welcome
    }

    fn peer_pid(&self) -> Option<i32> {
        self.peer_pid
    }

    fn call(&mut self, method: &str, payload: Value) -> Result<Value, RexError> {
        self.next_id += 1;
        let id = self.next_id.to_string();
        self.send(&json!({"type": "request", "id": id, "method": method, "payload": payload}))?;
        loop {
            let message = self.read(method)?;
            match message["type"].as_str() {
                Some("event") => self.events.push_back(message),
                Some("response") if message["id"] == id.as_str() => {
                    if let Some(error) = message.get("error") {
                        return Err(RexError::Refused {
                            method: method.to_string(),
                            code: error["code"].as_str().unwrap_or("unknown").to_string(),
                            message: error["message"].as_str().unwrap_or_default().to_string(),
                        });
                    }
                    return Ok(message.get("payload").cloned().unwrap_or(Value::Null));
                }
                // A reply to an earlier request that timed out.
                _ => continue,
            }
        }
    }

    fn next_event(&mut self, timeout: Duration) -> Result<Option<Value>, RexError> {
        if let Some(event) = self.events.pop_front() {
            return Ok(Some(event));
        }
        let stream = self.socket.get_ref();
        let _ = stream.set_read_timeout(Some(timeout));
        let read = self.read("an event");
        let _ = self.socket.get_ref().set_read_timeout(Some(self.timeout));
        match read {
            Ok(message) if message["type"] == "event" => Ok(Some(message)),
            Ok(_) => Ok(None),
            Err(RexError::TimedOut { .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }
}

fn io_error(waiting_for: &str, error: tungstenite::Error) -> RexError {
    match error {
        tungstenite::Error::Io(io)
            if matches!(
                io.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ) =>
        {
            RexError::TimedOut {
                method: waiting_for.to_string(),
            }
        }
        tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed => {
            RexError::Closed
        }
        other => RexError::Protocol(other.to_string()),
    }
}

/// Asks the operating system which process is at the other end of a Unix
/// socket. Kiki uses this to check that the server it reached is the one it
/// recorded.
fn peer_pid(stream: &UnixStream) -> Option<i32> {
    use std::os::fd::AsRawFd;
    #[cfg(target_os = "macos")]
    {
        let mut pid: libc::pid_t = 0;
        let mut size = std::mem::size_of::<libc::pid_t>() as libc::socklen_t;
        // SAFETY: `getsockopt` writes at most `size` bytes into `pid`.
        let found = unsafe {
            libc::getsockopt(
                stream.as_raw_fd(),
                libc::SOL_LOCAL,
                libc::LOCAL_PEERPID,
                (&raw mut pid).cast(),
                &mut size,
            )
        };
        (found == 0).then_some(pid)
    }
    #[cfg(not(target_os = "macos"))]
    {
        // SAFETY: `ucred` is plain data; `getsockopt` writes at most `size`
        // bytes into it.
        let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
        let mut size = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        let found = unsafe {
            libc::getsockopt(
                stream.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&raw mut cred).cast(),
                &mut size,
            )
        };
        (found == 0).then_some(cred.pid)
    }
}
