//! Reads `kk`'s arguments, runs the command, and prints the result.
//!
//! The rules for output and exit codes are in
//! `docs/reference/book/09-commands.md#output-for-scripts`.

use std::io::Write;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use serde_json::json;

use crate::config;
use crate::failure::Failure;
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

/// Runs `kk` with the arguments it was started with.
pub fn main() -> ExitCode {
    // Clap prints its own message and ends with code 2 when the command is
    // typed wrong, which matches kiki's exit codes.
    let cli = Cli::parse();
    let result = match cli.command {
        // With no command, `kk` will open the TUI (issue #35). Until then it
        // does what it does with no terminal: it prints `kk ls`.
        None | Some(Command::Ls) => ls(),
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

fn ls() -> Result<Output, Failure> {
    let _store = Store::open(&config::state_dir()?)?;
    // No repo can be registered yet, because `kk init` does not exist.
    Ok(Output {
        json: json!({ "repos": [] }),
        text: "No repos yet. Run `kk init` in a jj repository.".to_string(),
    })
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
