//! `kk-test`: the test program. It is `kk` with fakes passed in, and it
//! also plays the fake outside programs.
//!
//! The testing chapter asks for this: "A test that needs a fake runs a
//! small test program in place of `kk`. That program calls the same startup
//! code as `kk`, with the fakes passed in"
//! (`docs/reference/book/14-testing.md#what-a-fast-end-to-end-test-runs`).
//! It is built only with the `fakes` feature, which `mise run test` turns
//! on, so the shipped `kk` has no switch to use fakes.
//!
//! It decides what to be from the name it was started under, like a
//! costume that changes with the door you walk through:
//!
//! | Name          | Part                                                   |
//! | ------------- | ------------------------------------------------------ |
//! | `jj`          | a shim that runs the real jj deterministically         |
//! | `rex`         | the fake Rex server                                    |
//! | `claude`      | the scripted harness, playing Claude Code              |
//! | `codex`       | the scripted harness, playing Codex                    |
//! | `gh`          | the fake `gh`                                          |
//! | `kiki-notify` | the fake notification command                          |
//! | anything else | `kk`, with the fakes in `kiki::outside::fake`          |
//!
//! As `kk`, its first word may also be `drive`, which runs library steps
//! that no command reaches yet (see `drive.rs`).
//!
//! The test kit links those names to this program in `$HOME/fakes/bin`.
//! Each part keeps its state in files there; `kiki::outside::fake::Layout`
//! lists them.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use kiki::outside::fake::{self, Layout};

mod drive;
mod fake_gh;
mod fake_notify;
mod fake_rex;
mod jj_shim;
mod scripted_harness;

fn main() -> ExitCode {
    let argv0 = std::env::args().next().unwrap_or_default();
    let name = Path::new(&argv0)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    if FAKES.contains(&name.as_str()) {
        // A fake finds its test folder from the link it was started by.
        // Outside a marked test home it does nothing at all.
        let Some(layout) = Layout::for_program(&argv0) else {
            eprintln!("kk-test: {argv0} is not in a test home's fakes/bin; refusing to run");
            return ExitCode::from(127);
        };
        return match name.as_str() {
            "jj" => jj_shim::main(&layout),
            "rex" => fake_rex::main(&layout),
            "claude" => scripted_harness::main(&layout, scripted_harness::Plays::ClaudeCode),
            "codex" => scripted_harness::main(&layout, scripted_harness::Plays::Codex),
            "gh" => fake_gh::main(&layout),
            _ => fake_notify::main(&layout),
        };
    }
    // As `kk`, the test folder is the home folder's. Without a home folder
    // `kk` fails with its own message about `HOME`.
    let layout = Layout::from_env().unwrap_or(Layout {
        root: PathBuf::from("/nonexistent/fakes"),
    });
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|word| word == "drive") {
        return drive::main(fake::outside(&layout), &args[1..]);
    }
    kiki::cli::run(fake::outside(&layout))
}

/// The names under which `kk-test` plays a fake program.
const FAKES: &[&str] = &["jj", "rex", "claude", "codex", "gh", "kiki-notify"];
