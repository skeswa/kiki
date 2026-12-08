//! The dedicated Rex server: kiki's own Rex server, one per user, separate
//! from any server you run yourself. See
//! `docs/reference/book/13-architecture/terminal-runtime.md#the-dedicated-server`.
//!
//! [`ensure`] finds the server or starts it, checks that it is really
//! kiki's, and records it in the `rex_server` table. [`look`] is catch-up's
//! part: it notices a server whose process has ended.
//!
//! A Rex id or reply never proves which process runs or which thread a
//! terminal belongs to. So kiki checks the server through the operating
//! system: the process at the other end of the socket, and the exact
//! arguments it was started with. A server started by hand, for example
//! one that restores old terminals, fails that check, and kiki leaves it
//! alone.

use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};

use crate::catchup::agents::{self, Ended};
use crate::failure::Failure;
use crate::operations::locks::{COMMAND_WAIT, Taken};
use crate::operations::{Context, Within};
use crate::outside::processes::Lookup;
use crate::outside::rex::{API_REVISION, ServerSpec};
use crate::outside::{Liveness, ProcessId, RexConnection, RexError};
use crate::store::{Event, Store, new_id, record_event};

/// macOS keeps a Unix socket's path in 104 bytes, the last of them a zero
/// that ends the text. Rex exited with an error for a longer path
/// (measured), so kiki checks first.
pub const SOCKET_PATH_LIMIT: usize = 104;

/// Rex versions that kiki's measurements were made against. Another
/// version only gets a warning, because Rex says newer servers translate
/// for older clients.
const KNOWN_VERSIONS: &[&str] = &["0.1.0-preview.25"];

/// The variables the server gets from your shell, and nothing else. Every
/// terminal inherits the server's environment (measured), so this list
/// keeps out `KIKI_*`, `REX_*`, and harness variables, such as an API key
/// that would override an account's login. `LC_*` variables are added too.
const SERVER_VARIABLES: &[&str] = &[
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "PATH",
    "LANG",
    "TMPDIR",
    "SSH_AUTH_SOCK",
];

/// How long one control call may take before kiki gives up on its reply.
const CALL_WAIT: Duration = Duration::from_secs(5);

/// How long a new server may take to open its socket.
const START_WAIT: Duration = Duration::from_secs(10);

/// A checked, recorded server and an open control connection to it.
pub struct Server {
    pub instance_id: String,
    pub pid: i32,
    pub socket: PathBuf,
    pub connection: Box<dyn RexConnection>,
    /// Problems that do not stop the command, such as an unknown Rex
    /// version. The caller prints them.
    pub warnings: Vec<String>,
}

/// Where the server's files live, all under `<state_dir>/rex/`.
pub fn spec(state_dir: &Path) -> ServerSpec {
    let dir = state_dir.join("rex");
    ServerSpec {
        socket: dir.join("server.sock"),
        state_dir: dir.join("state"),
        config: dir.join("init.lua"),
        env: server_environment(),
        log: Some(dir.join("server.log")),
    }
}

/// The fixed list of variables, copied from this program's environment.
fn server_environment() -> Vec<(String, String)> {
    std::env::vars()
        .filter(|(key, _)| SERVER_VARIABLES.contains(&key.as_str()) || key.starts_with("LC_"))
        .collect()
}

/// Finds the dedicated server, or starts it, and checks it.
///
/// The steps follow the book: take `locks/rex.lock`, connect, start the
/// server only if nothing answers and the recorded server is gone, then
/// check the process at the socket and record it. Fails with code 5 when
/// the server cannot be used, and with code 6 when another `kk` holds the
/// lock for too long.
///
/// Only commands that need a terminal call this. A command from inside an
/// agent never starts the server: a server started in an agent's
/// [sandbox](https://en.wikipedia.org/wiki/Sandbox_(computer_security))
/// would pass that sandbox on to every terminal.
pub fn ensure(cx: &Context<'_>, store: &mut Store) -> Result<Server, Failure> {
    let spec = spec(&cx.state_dir);
    let length = spec.socket.as_os_str().len();
    if length >= SOCKET_PATH_LIMIT {
        return Err(Failure::outside(
            "rex_socket_too_long",
            format!(
                "the Rex socket path {} is {length} bytes, but macOS allows {} bytes, counting the ending zero; choose a shorter state folder",
                spec.socket.display(),
                SOCKET_PATH_LIMIT
            ),
        ));
    }

    // Kiki takes this lock only while it holds no other.
    let _lock = cx
        .locks
        .take(&cx.locks.rex_path(), COMMAND_WAIT)
        .map_err(|taken| match taken {
            Taken::Busy => Failure::new(
                6,
                "rex_lock_busy",
                "another kk kept the Rex server lock for too long",
            ),
            Taken::Failed(failure) => failure,
        })?;

    match cx.outside.rex.connect(&spec.socket, CALL_WAIT) {
        Ok(connection) => adopt(cx, store, &spec, connection, None),
        Err(error) => {
            let recorded = live_row(store.reader())?;
            if let Some(row) = &recorded
                && let Some(process) = row.process()
                && cx.outside.processes.liveness(process) != Liveness::Gone
            {
                report_bad(
                    cx,
                    store,
                    Some(process.pid),
                    row.instance_id.as_deref().unwrap_or_default(),
                    "it still runs but does not answer",
                )?;
                return Err(Failure::outside(
                    "rex_not_answering",
                    format!(
                        "kiki's Rex server, process {}, still runs but does not answer: {error}",
                        process.pid
                    ),
                )
                .with_next("kk repair"));
            }
            if matches!(error, RexError::TimedOut { .. }) {
                // Something holds the socket open but says nothing. It is
                // not ours to remove.
                report_bad(
                    cx,
                    store,
                    None,
                    "",
                    "a program holds the socket but does not answer",
                )?;
                return Err(Failure::outside(
                    "rex_not_answering",
                    format!(
                        "a program at {} does not answer: {error}",
                        spec.socket.display()
                    ),
                ));
            }
            if crate::caller::is_agent() {
                return Err(Failure::outside(
                    "rex_not_running",
                    "kiki's Rex server is not running, and a command inside an agent does not start it; run this command from your own terminal",
                ));
            }
            start(cx, store, &spec, recorded)
        }
    }
}

/// Starts a new server and adopts it once its socket answers.
fn start(
    cx: &Context<'_>,
    store: &mut Store,
    spec: &ServerSpec,
    recorded: Option<ServerRow>,
) -> Result<Server, Failure> {
    let dir = spec.socket.parent().unwrap_or(Path::new("/"));
    let io = |what: &str, error: std::io::Error| {
        Failure::failed("rex_files", format!("could not {what}: {error}"))
    };
    std::fs::create_dir_all(&spec.state_dir)
        .map_err(|error| io("create the Rex folders", error))?;
    // A killed server leaves its socket file behind (measured), and a new
    // server cannot listen where one exists.
    match std::fs::remove_file(&spec.socket) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(io("remove the old Rex socket", error)),
    }
    // Kiki rewrites the configuration before each start, so nobody's edit
    // to it lasts.
    let partial = dir.join("init.lua.partial");
    std::fs::write(
        &partial,
        "-- Written by kiki before each start of its dedicated Rex server.\n\
         -- Kiki needs no settings here. Changes are overwritten.\n",
    )
    .and_then(|()| std::fs::rename(&partial, &spec.config))
    .map_err(|error| io("write the Rex configuration", error))?;

    let now = cx.now();
    let start_id = new_id();
    let gone = match &recorded {
        Some(row) if row.state == "running" => {
            agents::ended(cx, store.reader(), &Within::Everywhere)?
        }
        _ => Vec::new(),
    };
    store.write(|tx| {
        if let Some(row) = &recorded {
            server_gone(tx, row, None, &gone, now)?;
        }
        tx.execute(
            "INSERT INTO rex_server (start_id, state, created_at) VALUES (?1, 'starting', ?2)",
            params![start_id, now],
        )
        .map_err(db("record a starting Rex server"))?;
        Ok(())
    })?;

    let pid = match cx.outside.rex.start_server(spec) {
        Ok(pid) => pid,
        Err(error) => {
            store.write(|tx| {
                tx.execute(
                    "UPDATE rex_server SET state = 'ended', ended_at = ?1
                     WHERE start_id = ?2 AND state = 'starting'",
                    params![now, start_id],
                )
                .map_err(db("end a Rex server that did not start"))
            })?;
            return Err(error.into_failure("rex_missing"));
        }
    };
    let start_time = match cx.outside.processes.lookup(pid) {
        Lookup::Found(info) => Some(info.id.start_time),
        _ => None,
    };
    store.write(|tx| {
        tx.execute(
            "UPDATE rex_server SET pid = ?1, start_time = ?2 WHERE start_id = ?3",
            params![pid, start_time, start_id],
        )
        .map_err(db("record the Rex server's process"))
    })?;

    let waited = Instant::now();
    let connection = loop {
        match cx.outside.rex.connect(&spec.socket, CALL_WAIT) {
            Ok(connection) => break connection,
            Err(error) => {
                let alive = start_time.is_none_or(|start_time| {
                    cx.outside.processes.liveness(ProcessId { pid, start_time }) != Liveness::Gone
                });
                if !alive || waited.elapsed() > START_WAIT {
                    return Err(Failure::outside(
                        "rex_did_not_start",
                        format!(
                            "the Rex server did not open {}: {error}{}",
                            spec.socket.display(),
                            log_tail(spec.log.as_deref())
                        ),
                    ));
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    };
    adopt(cx, store, spec, connection, Some(start_id))
}

/// Checks the server that answered, and records it as `running`.
fn adopt(
    cx: &Context<'_>,
    store: &mut Store,
    spec: &ServerSpec,
    mut connection: Box<dyn RexConnection>,
    started: Option<String>,
) -> Result<Server, Failure> {
    let status = connection
        .call("server.status", json!({}))
        .map_err(|error| Failure::outside("rex_not_answering", error.to_string()))?;
    let instance_id = status["instance_id"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let peer = connection.peer_pid();

    // The check: the operating system names the process at the socket,
    // the server names itself, and both must agree. That process must have
    // been started with exactly kiki's arguments.
    let problem = match peer {
        None => Some("kiki cannot tell which process holds the socket".to_string()),
        Some(peer) if status["pid"].as_i64() != Some(i64::from(peer)) => Some(format!(
            "the server says it is process {}, but the socket belongs to process {peer}",
            status["pid"]
        )),
        Some(peer) => match cx.outside.processes.args(peer) {
            None => Some(format!("kiki cannot read the arguments of process {peer}")),
            Some(args) if args != cx.outside.rex.server_command(spec) => Some(format!(
                "process {peer} was not started with kiki's arguments: {}",
                args.join(" ")
            )),
            Some(_) => None,
        },
    };
    let Some(pid) = peer.filter(|_| problem.is_none()) else {
        let problem = problem.unwrap_or_default();
        report_bad(cx, store, peer, &instance_id, &problem)?;
        return Err(Failure::outside(
            "rex_server_bad",
            format!(
                "the program at {} is not a Rex server that kiki started, so kiki neither uses nor stops it: {problem}",
                spec.socket.display()
            ),
        )
        .with_next("kk repair"));
    };

    let api = connection.welcome()["api_revision"].as_i64();
    if api != Some(API_REVISION) {
        return Err(Failure::outside(
            "rex_api",
            format!(
                "kiki needs Rex control API revision {API_REVISION}, but the server speaks {}",
                api.map_or("an unknown one".to_string(), |api| api.to_string())
            ),
        ));
    }
    let version = connection
        .call("server.version", json!({}))
        .ok()
        .and_then(|reply| reply["rex_version"].as_str().map(str::to_string));
    let start_time = match cx.outside.processes.lookup(pid) {
        Lookup::Found(info) => Some(info.id.start_time),
        _ => None,
    };

    let now = cx.now();
    let recorded = live_row(store.reader())?;
    let gone = match &recorded {
        Some(row) if row.state == "running" && row.instance_id.as_deref() != Some(&instance_id) => {
            agents::ended(cx, store.reader(), &Within::Everywhere)?
        }
        _ => Vec::new(),
    };
    let new = store.write(|tx| {
        let new = record_running(
            tx,
            &Running {
                instance_id: &instance_id,
                pid,
                start_time,
                version: version.as_deref(),
                api: API_REVISION,
                started: started.as_deref(),
            },
            &gone,
            now,
        )?;
        // A server that passes the check clears an earlier problem, so
        // kk repair and the attention list stop showing it.
        if bad_now(tx)?.is_some() {
            record_event(
                tx,
                &Event {
                    at: now,
                    repo_id: None,
                    thread_id: None,
                    actor: "kiki",
                    kind: "rex_server_good",
                    level: "silent",
                    detail: json!({"instance_id": instance_id, "pid": pid}),
                },
            )?;
        }
        Ok(new)
    })?;

    let mut warnings = Vec::new();
    if new
        && !version
            .as_deref()
            .is_some_and(|v| KNOWN_VERSIONS.contains(&v))
    {
        warnings.push(format!(
            "Rex {} has not been measured with kiki; it was built against {}",
            version.as_deref().unwrap_or("of an unknown version"),
            KNOWN_VERSIONS.join(", ")
        ));
    }
    Ok(Server {
        instance_id,
        pid,
        socket: spec.socket.clone(),
        connection,
        warnings,
    })
}

/// A server that passed the check.
struct Running<'a> {
    instance_id: &'a str,
    pid: i32,
    start_time: Option<i64>,
    version: Option<&'a str>,
    api: i64,
    /// The `starting` row this `kk` wrote, if it started the server.
    started: Option<&'a str>,
}

/// Records a checked server as `running`. Returns true if this is a new
/// row, so the caller warns about its version only once per server.
fn record_running(
    tx: &Transaction<'_>,
    server: &Running<'_>,
    gone: &[Ended],
    now: i64,
) -> Result<bool, Failure> {
    let recorded = live_row(tx)?;
    if let Some(row) = &recorded {
        if row.instance_id.as_deref() == Some(server.instance_id) {
            return Ok(false);
        }
        let ours = row.state == "starting"
            && (server.started == Some(row.start_id.as_str())
                || row.pid.is_none_or(|pid| pid == server.pid));
        if ours {
            tx.execute(
                "UPDATE rex_server SET state = 'running', instance_id = ?1, pid = ?2,
                   start_time = ?3, version = ?4, api = ?5
                 WHERE start_id = ?6",
                params![
                    server.instance_id,
                    server.pid,
                    server.start_time,
                    server.version,
                    server.api,
                    row.start_id
                ],
            )
            .map_err(db("record the Rex server as running"))?;
            started_event(tx, server, now)?;
            return Ok(true);
        }
        // A changed instance id means a new server: it changed on every
        // restart (measured).
        server_gone(tx, row, Some(server.instance_id), gone, now)?;
    }
    tx.execute(
        "INSERT INTO rex_server (start_id, state, instance_id, pid, start_time, version, api, created_at)
         VALUES (?1, 'running', ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            new_id(),
            server.instance_id,
            server.pid,
            server.start_time,
            server.version,
            server.api,
            now
        ],
    )
    .map_err(db("record the Rex server"))?;
    started_event(tx, server, now)?;
    Ok(true)
}

fn started_event(tx: &Transaction<'_>, server: &Running<'_>, now: i64) -> Result<(), Failure> {
    record_event(
        tx,
        &Event {
            at: now,
            repo_id: None,
            thread_id: None,
            actor: "kiki",
            kind: "rex_server_started",
            level: "silent",
            detail: json!({
                "instance_id": server.instance_id,
                "pid": server.pid,
                "version": server.version,
            }),
        },
    )?;
    Ok(())
}

/// Saves that the recorded server is gone or was replaced, in one
/// transaction, as the book's "After a server restart" says: end the
/// server row, forget each thread's Rex session, and end each session row
/// whose process is gone. Those agents show `stopped`, not `blocked`.
///
/// Returns false, and changes nothing, if another caller already saved it.
pub(crate) fn server_gone(
    tx: &Transaction<'_>,
    row: &ServerRow,
    new_instance: Option<&str>,
    gone: &[Ended],
    now: i64,
) -> Result<bool, Failure> {
    let changed = tx
        .execute(
            "UPDATE rex_server SET state = 'ended', ended_at = ?1
             WHERE start_id = ?2 AND state IN ('starting','running')",
            params![now, row.start_id],
        )
        .map_err(db("end the old Rex server"))?;
    if changed == 0 || row.state != "running" {
        return Ok(changed > 0);
    }
    tx.execute(
        "UPDATE threads SET rex_session = NULL WHERE rex_session IS NOT NULL",
        [],
    )
    .map_err(db("forget the old Rex sessions"))?;
    let mut stopped = Vec::new();
    for ended in gone {
        let reason = if ended.reboot {
            "reboot"
        } else {
            "server_restart"
        };
        if agents::end_session(tx, ended, reason, now)? {
            stopped.push(ended.thread_id.clone());
        }
    }
    record_event(
        tx,
        &Event {
            at: now,
            repo_id: None,
            thread_id: None,
            actor: "kiki",
            kind: "rex_restarted",
            level: "loud",
            detail: json!({
                "old_instance": row.instance_id,
                "new_instance": new_instance,
                "stopped": stopped,
            }),
        },
    )?;
    Ok(true)
}

/// The newest `rex_server_bad` event, if no server passed the check since.
#[derive(Debug, Clone)]
pub struct Bad {
    pub seq: i64,
    pub problem: String,
}

/// The Rex server problem that still stands, for `kk repair` and the
/// attention list. A later `rex_server_started` or `rex_server_good`
/// event clears it.
pub fn bad_now(conn: &Connection) -> Result<Option<Bad>, Failure> {
    let newest: Option<(i64, String, String)> = conn
        .query_row(
            "SELECT seq, kind, detail FROM events
             WHERE kind IN ('rex_server_bad','rex_server_started','rex_server_good')
             ORDER BY seq DESC LIMIT 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(db("read the Rex server's events"))?;
    Ok(newest
        .filter(|(_, kind, _)| kind == "rex_server_bad")
        .map(|(seq, _, detail)| Bad {
            seq,
            problem: serde_json::from_str::<Value>(&detail)
                .ok()
                .and_then(|detail| detail["problem"].as_str().map(str::to_string))
                .unwrap_or_default(),
        }))
}

/// Records `rex_server_bad`, once for each problem with one process, so
/// every command that finds the same server does not add another event.
fn report_bad(
    cx: &Context<'_>,
    store: &mut Store,
    pid: Option<i32>,
    instance_id: &str,
    problem: &str,
) -> Result<(), Failure> {
    let detail = json!({"pid": pid, "instance_id": instance_id, "problem": problem});
    let now = cx.now();
    store.write(|tx| {
        // Only a problem still standing counts as the same one; after a
        // good check, the same problem is news again.
        let last: Option<(String, String)> = tx
            .query_row(
                "SELECT kind, detail FROM events
                 WHERE kind IN ('rex_server_bad','rex_server_started','rex_server_good')
                 ORDER BY seq DESC LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(db("read the last Rex problem"))?;
        let same = last
            .filter(|(kind, _)| kind == "rex_server_bad")
            .and_then(|(_, text)| serde_json::from_str::<Value>(&text).ok())
            .is_some_and(|last| last == detail);
        if !same {
            record_event(
                tx,
                &Event {
                    at: now,
                    repo_id: None,
                    thread_id: None,
                    actor: "kiki",
                    kind: "rex_server_bad",
                    level: "loud",
                    detail: detail.clone(),
                },
            )?;
        }
        Ok(())
    })
}

/// Catch-up's look at the server: if the recorded server's process has
/// ended, save that, as after a restart. This needs no connection, because
/// a new instance always comes with a new process. A server that only
/// fails to answer changes nothing.
pub(crate) fn look(cx: &Context<'_>, store: &mut Store) -> Result<(), Failure> {
    let Some(row) = live_row(store.reader())? else {
        return Ok(());
    };
    let Some(process) = row.process() else {
        return Ok(());
    };
    if cx.outside.processes.liveness(process) != Liveness::Gone {
        return Ok(());
    }
    let gone = agents::ended(cx, store.reader(), &Within::Everywhere)?;
    let now = cx.now();
    store.write(|tx| server_gone(tx, &row, None, &gone, now))?;
    Ok(())
}

/// The `starting` or `running` row of `rex_server`. There is at most one.
#[derive(Debug, Clone)]
pub(crate) struct ServerRow {
    pub start_id: String,
    pub state: String,
    pub instance_id: Option<String>,
    pub pid: Option<i32>,
    pub start_time: Option<i64>,
}

impl ServerRow {
    fn process(&self) -> Option<ProcessId> {
        Some(ProcessId {
            pid: self.pid?,
            start_time: self.start_time?,
        })
    }
}

pub(crate) fn live_row(conn: &Connection) -> Result<Option<ServerRow>, Failure> {
    conn.query_row(
        "SELECT start_id, state, instance_id, pid, start_time FROM rex_server
         WHERE state IN ('starting','running')",
        [],
        |row| {
            Ok(ServerRow {
                start_id: row.get(0)?,
                state: row.get(1)?,
                instance_id: row.get(2)?,
                pid: row.get(3)?,
                start_time: row.get(4)?,
            })
        },
    )
    .optional()
    .map_err(db("read the Rex server row"))
}

/// The last lines of the server's log, for an error message.
fn log_tail(log: Option<&Path>) -> String {
    let text = log
        .and_then(|log| std::fs::read_to_string(log).ok())
        .unwrap_or_default();
    let lines: Vec<&str> = text.lines().rev().take(5).collect();
    if lines.is_empty() {
        return String::new();
    }
    let mut tail = String::from("; its log ends with:");
    for line in lines.into_iter().rev() {
        let _ = write!(tail, "\n  {line}");
    }
    tail
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
