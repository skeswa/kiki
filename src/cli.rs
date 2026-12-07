//! Reads `kk`'s arguments, runs the command, and prints the result.
//!
//! The rules for output and exit codes are in
//! `docs/reference/book/09-commands.md#output-for-scripts`.

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use serde_json::json;

use crate::catchup::{self, Scope, catch_up};
use crate::config;
use crate::failure::Failure;
use crate::operations::Context;
use crate::outside::Outside;
use crate::store::Store;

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
    // Clap prints its own message and ends with code 2 when the command is
    // typed wrong, which matches kiki's exit codes.
    let cli = Cli::parse();
    let result = match cli.command {
        // With no command, `kk` will open the TUI (issue #35). Until then it
        // does what it does with no terminal: it prints `kk ls`.
        None | Some(Command::Ls) => ls(&outside),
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

/// What a command produced: a JSON value for scripts and text for people.
struct Output {
    json: serde_json::Value,
    text: String,
}

fn ls(outside: &Outside) -> Result<Output, Failure> {
    let state_dir = config::state_dir()?;
    let mut store = Store::open(&state_dir, outside.stops.as_ref())?;
    let cx = Context::new(outside, state_dir);
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    // Every command catches up first, even one that only reads
    // (`docs/reference/book/13-architecture/op-log-watcher.md#what-catch-up-does`).
    let report = catch_up(&cx, &mut store, &Scope::Command { cwd: cwd.clone() })?;
    warn(&report.warnings);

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

/// Prints catch-up's warnings on standard error, which `--json` leaves
/// free, so a script still gets one JSON object.
fn warn(warnings: &[String]) {
    let mut stderr = std::io::stderr().lock();
    for warning in warnings {
        let _ = writeln!(stderr, "kk: {warning}");
    }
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
