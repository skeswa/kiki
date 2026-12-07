//! Reads `kk`'s arguments, runs the command, and prints the result.
//!
//! The rules for output and exit codes are in
//! `docs/reference/book/09-commands.md#output-for-scripts`.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use serde_json::json;

use crate::catchup::{self, Scope, catch_up};
use crate::config;
use crate::failure::Failure;
use crate::operations::Context;
use crate::outside::Outside;
use crate::store::Store;

mod confirm;
mod repo;
mod settings;

#[derive(Parser)]
#[command(
    name = "kk",
    version,
    about = "Coordinate jj workspaces, Rex terminals, and coding agents"
)]
struct Cli {
    /// Print one JSON object on standard output, for scripts.
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// List threads as a tree, each child under its parent.
    Ls,

    /// Tell kiki to manage the jj repo in the current folder.
    Init,

    /// List the repos kiki manages, or make it forget one.
    Repo {
        #[command(subcommand)]
        command: RepoCommand,
    },

    /// Read the settings file, ~/.config/kiki/config.toml.
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },

    /// What a harness runs at its hooks. Hidden, because only programs run
    /// it; see `docs/reference/book/09-commands.md#hidden-commands`.
    #[command(hide = true)]
    Hook {
        /// The harness's event, such as `Stop`. Missing or unknown names
        /// are allowed, because a hook must not fail on its arguments.
        event: Option<String>,

        /// Anything after the event. Ignored for the same reason.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, hide = true)]
        rest: Vec<String>,
    },

    /// What Rex runs in a new agent terminal: claims one launch attempt
    /// and becomes the harness. Hidden, because only kiki asks for it; see
    /// `docs/reference/book/13-architecture/terminal-runtime.md#launching-an-agent-once`.
    #[command(hide = true)]
    Launch {
        /// The thread's id.
        thread: String,
        /// The attempt number from the session row.
        attempt: i64,
    },
}

#[derive(Subcommand)]
enum RepoCommand {
    /// List the repos kiki manages.
    Ls,
    /// Make kiki forget the repo in the current folder. Its revisions and
    /// bookmarks stay in jj.
    Unregister,
}

#[derive(Subcommand)]
enum ConfigCommand {
    /// Print the value used here, such as `kk config get limits.live_agents`.
    Get {
        /// A key's dotted name.
        key: String,
    },
    /// Print every key, its value, and where it came from, then any
    /// mistakes in the file.
    Show,
    /// Print the settings file's path.
    Path,
}

/// Runs the shipped `kk`, with the real programs outside kiki.
pub fn main() -> ExitCode {
    run(Outside::real())
}

/// Runs `kk` with the arguments it was started with, reaching everything
/// outside kiki through `outside`.
///
/// The shipped `kk` and the test program `kk-test` both start here. They
/// differ only in the `outside` they pass, so the tests run the same code
/// that ships (`docs/reference/book/14-testing.md#what-a-fast-end-to-end-test-runs`).
pub fn run(outside: Outside) -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        // A hook must never end with code 2: at some events that stops
        // the agent or drops its prompt. So a hook with arguments that clap
        // refuses ends quietly with 0 instead.
        Err(_) if is_hook_call() => return ExitCode::SUCCESS,
        // Clap prints its own message and ends with code 2 when the command
        // is typed wrong, which matches kiki's exit codes.
        Err(error) => error.exit(),
    };
    if let Some(Command::Hook { event, .. }) = &cli.command {
        return hook(&outside, event.as_deref());
    }
    // A mistake in the settings file stops every command with code 2,
    // except `kk config`, which shows the mistake
    // (`docs/reference/book/11-configuration.md#where-settings-live`).
    if !matches!(cli.command, Some(Command::Config { .. })) {
        match config::Config::load() {
            Ok(config) => warn(&config.warnings()),
            Err(failure) => {
                report(cli.json, &failure);
                return ExitCode::from(failure.code);
            }
        }
    }
    let result = match cli.command {
        // With no command, `kk` will open the TUI (issue #35). Until then it
        // does what it does with no terminal: it prints `kk ls`.
        None | Some(Command::Ls) => ls(&outside),
        Some(Command::Init) => repo::init(&outside),
        Some(Command::Repo { command }) => match command {
            RepoCommand::Ls => repo::ls(&outside),
            RepoCommand::Unregister => repo::unregister(&outside),
        },
        Some(Command::Config { command }) => match command {
            ConfigCommand::Get { key } => settings::get(&outside, &key),
            ConfigCommand::Show => settings::show(&outside),
            ConfigCommand::Path => settings::path(&outside),
        },
        // On success it has become the harness and never returns here.
        Some(Command::Launch { thread, attempt }) => {
            Err(crate::thread::launch::launcher(&outside, &thread, attempt))
        }
        Some(Command::Hook { .. }) => unreachable!("hooks return above"),
    };
    match result {
        Ok(output) => {
            print(cli.json, &output);
            ExitCode::SUCCESS
        }
        Err(failure) => {
            report(cli.json, &failure);
            ExitCode::from(failure.code)
        }
    }
}

/// Whether the first word that is not a flag is `hook`, as in
/// `kk --json hook Stop`.
fn is_hook_call() -> bool {
    std::env::args_os()
        .skip(1)
        .find(|word| !word.to_string_lossy().starts_with('-'))
        .is_some_and(|word| word == "hook")
}

/// What a command produced: a JSON value for scripts and text for people.
struct Output {
    json: serde_json::Value,
    text: String,
}

fn ls(outside: &Outside) -> Result<Output, Failure> {
    let Started { store, cwd, .. } = begin(outside)?;
    let repos = catchup::repos_for(&store, &cwd)?;
    if repos.is_empty() {
        return Ok(Output {
            json: json!({ "repos": [] }),
            text: "No repos yet. Run `kk init` in a jj repository.".to_string(),
        });
    }
    // Threads join this list with `kk ls` itself (Stage 1, step 6).
    let mut listed = Vec::new();
    let mut text = Vec::new();
    for repo in &repos {
        let trunk = catchup::seen(&store, &repo.repo_id)?.trunk;
        let name = repo.root_path.file_name().map_or_else(
            || repo.root_path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        let short = trunk
            .as_deref()
            .map_or("unknown", |trunk| &trunk[..trunk.len().min(8)]);
        text.push(format!("{name}  trunk {short}"));
        listed.push(json!({
            "repo_id": repo.repo_id,
            "path": repo.root_path,
            "trunk": trunk,
        }));
    }
    Ok(Output {
        json: json!({ "repos": listed }),
        text: text.join("\n"),
    })
}

/// What every command does first: open the state database and catch up.
struct Started<'a> {
    cx: Context<'a>,
    store: Store,
    /// The folder the command was run in.
    cwd: PathBuf,
}

/// Opens the state database and catches up, as every command does first,
/// even one that only reads
/// (`docs/reference/book/13-architecture/op-log-watcher.md#what-catch-up-does`).
/// Catch-up's warnings go to standard error.
fn begin(outside: &Outside) -> Result<Started<'_>, Failure> {
    let state_dir = config::state_dir()?;
    let mut store = Store::open(&state_dir, outside.stops.as_ref())?;
    let cx = Context::new(outside, state_dir);
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    let report = catch_up(&cx, &mut store, &Scope::Command { cwd: cwd.clone() })?;
    warn(&report.warnings);
    Ok(Started { cx, store, cwd })
}

/// A path for people to read, with the home folder written as `~`.
///
/// Paths kiki saves have their links resolved, so the home folder is
/// tried both as written and with its links resolved.
fn tilde(path: &Path) -> String {
    let Ok(home) = config::home() else {
        return path.display().to_string();
    };
    let resolved = std::fs::canonicalize(&home).ok();
    for home in std::iter::once(home).chain(resolved) {
        if let Ok(rest) = path.strip_prefix(&home) {
            if rest.as_os_str().is_empty() {
                return "~".to_string();
            }
            return format!("~/{}", rest.display());
        }
    }
    path.display().to_string()
}

/// Prints catch-up's warnings on standard error, which `--json` leaves
/// free, so a script still gets one JSON object.
fn warn(warnings: &[String]) {
    let mut stderr = std::io::stderr().lock();
    for warning in warnings {
        let _ = writeln!(stderr, "kk: {warning}");
    }
}

/// `kk hook <event>`: what a harness runs at its hooks.
///
/// It always ends with code 0 and prints nothing, even when something
/// fails, so the agent's tool call goes on. The next hook or command
/// catches up. See
/// `docs/reference/book/13-architecture/harness-adapter.md#hooks-never-block`.
///
/// For now a hook has nothing to do. It opens the database and reads jj's
/// newest operation, which is the work every later hook starts with. Its
/// speed is measured with `mise run bench:hook` against the budget in
/// `docs/reference/book/13-architecture/crates.md#time-budgets`.
fn hook(outside: &Outside, event: Option<&str>) -> ExitCode {
    // A bug that panics must not print to the agent either. Rust would
    // print the panic message and end with code 101.
    std::panic::set_hook(Box::new(|_| {}));
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = hook_steps(outside, event);
    }));
    ExitCode::SUCCESS
}

fn hook_steps(_outside: &Outside, _event: Option<&str>) -> Result<(), Failure> {
    // No file, an older file, or a newer one: the hook does not migrate.
    // The next command does that, as the schema chapter says.
    let Some(_store) = Store::open_for_hook(&config::state_dir()?)? else {
        return Ok(());
    };
    // A harness runs its hooks in the agent's folder, so the repo is the
    // one around the current folder.
    let here = std::env::current_dir()
        .map_err(|error| Failure::failed("no_cwd", format!("no current folder: {error}")))?;
    let _newest = catchup::newest_operation(&here);
    Ok(())
}

fn print(as_json: bool, output: &Output) {
    let mut stdout = std::io::stdout().lock();
    // A closed pipe, as in `kk ls | head -0`, is not worth a second error.
    let _ = if as_json {
        writeln!(stdout, "{}", output.json)
    } else {
        writeln!(stdout, "{}", output.text)
    };
}

fn report(as_json: bool, failure: &Failure) {
    if as_json {
        let error = json!({
            "error": {
                "code": failure.code,
                "reason": failure.reason,
                "message": failure.message,
                "next": failure.next,
            }
        });
        let _ = writeln!(std::io::stdout().lock(), "{error}");
    } else {
        let mut stderr = std::io::stderr().lock();
        let _ = writeln!(stderr, "kk: {}", failure.message);
        for command in &failure.next {
            let _ = writeln!(stderr, "  try: {command}");
        }
    }
}
