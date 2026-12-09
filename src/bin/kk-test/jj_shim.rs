//! The `jj` link in `$HOME/fakes/bin`: runs the real jj through the shim in
//! `kiki::outside::fake::jj`, which says what the shim does and why.

use std::process::{Command, ExitCode};

use kiki::outside::fake::Layout;
use kiki::outside::fake::jj::{Plan, begin, end};

pub fn main(layout: &Layout) -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cwd = std::env::current_dir().unwrap_or_default();
    match begin(layout, &args, &cwd) {
        Plan::Answer { code, stderr } => {
            eprint!("{stderr}");
            ExitCode::from(code.clamp(0, 255) as u8)
        }
        Plan::Run {
            program,
            set,
            remove,
            fault,
        } => {
            let mut command = Command::new(&program);
            command.args(&args);
            for key in &remove {
                command.env_remove(key);
            }
            command.envs(set);
            let code = match command.status() {
                Ok(status) => status.code().unwrap_or(1),
                Err(error) => {
                    eprintln!("jj shim: could not run {}: {error}", program.display());
                    127
                }
            };
            end(layout, &args, &cwd, code, fault.as_ref());
            ExitCode::from(code.clamp(0, 255) as u8)
        }
    }
}
