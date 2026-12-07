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
//! The test kit links those names to this program in `$HOME/fakes/bin`.
//! Each part keeps its state in files there; `kiki::outside::fake::Layout`
//! lists them.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use kiki::outside::fake::{self, Layout};

mod fake_gh;
mod fake_notify;
mod fake_rex;
mod jj_shim;
mod scripted_harness;

fn main() -> ExitCode {
    let name = std::env::args_os()
        .next()
        .and_then(|arg| Some(Path::new(&arg).file_name()?.to_string_lossy().into_owned()))
        .unwrap_or_default();
    // Without a home folder there is no test folder. `kk` then fails with
    // its own message about `HOME`.
    let layout = Layout::from_env().unwrap_or(Layout {
        root: PathBuf::from("/nonexistent/fakes"),
    });
    match name.as_str() {
        "jj" => jj_shim::main(&layout),
        "rex" => fake_rex::main(&layout),
        "claude" => scripted_harness::main(&layout, scripted_harness::Plays::ClaudeCode),
        "codex" => scripted_harness::main(&layout, scripted_harness::Plays::Codex),
        "gh" => fake_gh::main(&layout),
        "kiki-notify" => fake_notify::main(&layout),
        _ => kiki::cli::run(fake::outside(&layout)),
    }
}
