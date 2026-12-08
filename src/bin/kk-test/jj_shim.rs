//! The jj shim: runs the real jj so that every run gives the same ids.
//!
//! jj makes new change ids from random numbers. `JJ_RANDOMNESS_SEED` fixes
//! them, but two runs with one seed would make the same id twice, so each
//! run gets the next number from a shared counter. Times come from the fake
//! clock. So a test that runs the same jj commands in the same order gets
//! the same ids and the same history every time.
//!
//! The shim is also the `Jj` fake that the testing chapter allows: "Real jj.
//! A wrapper may change one call" (`docs/reference/book/14-testing.md#fakes`).
//! A fault file in `$HOME/fakes/jj/faults/` changes the next call it
//! matches, once:
//!
//! ```json
//! {"match": ["rebase"], "action": "fail", "exit_code": 1, "stderr": "boom"}
//! {"match": ["rebase"], "action": "write", "when": "before", "path": "/abs/b.txt", "text": "hi"}
//! {"match": ["rebase"], "action": "flip_byte", "path": "/abs/f.txt", "offset": 0}
//! {"match": ["log"], "action": "run", "argv": ["/abs/kk-test", "ls"]}
//! {"match": ["forget"], "action": "wait", "until": "/abs/go"}
//! ```
//!
//! `flip_byte` happens after jj ends, as if a byte changed after a move.
//! `run` starts another program and waits for it before jj runs, or after
//! with `"when": "after"`. A test uses it to put a second caller exactly in
//! the middle of the first, so a race happens the same way every time. `wait` writes `<until>.waiting`,
//! then holds jj back until the file `until` exists, so a test can act
//! while jj is still running. Every call is logged to
//! `$HOME/fakes/jj/calls.jsonl`.

use std::path::Path;
use std::process::{Command, ExitCode};

use kiki::outside::clock::utc_text;
use kiki::outside::fake::{Layout, append_line, bump_counter, take_fault};
use serde_json::{Value, json};

pub fn main(layout: &Layout) -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = layout.jj();
    let real = std::fs::read_to_string(dir.join("real")).unwrap_or_default();
    let real = real.trim();
    if real.is_empty() {
        eprintln!("jj shim: {} names no real jj", dir.join("real").display());
        return ExitCode::from(127);
    }

    let fault = take_fault(&dir.join("faults"), |fault| matches(fault, &args));
    let action = fault
        .as_ref()
        .and_then(|fault| fault["action"].as_str())
        .unwrap_or("");
    let cwd = std::env::current_dir().unwrap_or_default();

    if action == "fail" {
        let fault = fault.as_ref().unwrap_or(&Value::Null);
        eprintln!(
            "{}",
            fault["stderr"]
                .as_str()
                .unwrap_or("jj shim: failed on purpose")
        );
        let code = fault["exit_code"].as_u64().unwrap_or(1) as u8;
        log(layout, &args, &cwd, Some(i32::from(code)), fault);
        return ExitCode::from(code);
    }
    if action == "write" && fault.as_ref().is_some_and(|f| f["when"] != "after") {
        write(fault.as_ref().unwrap_or(&Value::Null));
    }
    if action == "run" && fault.as_ref().is_some_and(|f| f["when"] != "after") {
        run(fault.as_ref().unwrap_or(&Value::Null));
    }
    if action == "wait" {
        wait(fault.as_ref().unwrap_or(&Value::Null));
    }

    let seed = bump_counter(&dir.join("seed"));
    let stamp = utc_text(layout.now_ms());
    let mut command = Command::new(real);
    // jj also reads Git's settings from the home folder, such as a global
    // ignore file (`core.excludesFile`). So jj gets the test's home folder
    // even when the caller is a test itself, whose `HOME` is the
    // developer's, and a developer's settings cannot change what jj saves.
    if let Some(home) = layout.root.parent() {
        command.env("HOME", home);
    }
    command
        .env_remove("XDG_CONFIG_HOME")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(&args)
        .env("JJ_USER", "Kiki Test")
        .env("JJ_EMAIL", "test@kiki.invalid")
        .env("JJ_TIMESTAMP", &stamp)
        .env("JJ_OP_TIMESTAMP", &stamp)
        .env("JJ_OP_HOSTNAME", "kiki-test")
        .env("JJ_OP_USERNAME", "kiki-test")
        .env("JJ_RANDOMNESS_SEED", seed.to_string());
    let config = dir.join("config.toml");
    if config.is_file() {
        command.env("JJ_CONFIG", &config);
    }
    let code = match command.status() {
        Ok(status) => status.code().unwrap_or(1),
        Err(error) => {
            eprintln!("jj shim: could not run {real}: {error}");
            127
        }
    };

    if let Some(fault) = &fault {
        match action {
            "write" if fault["when"] == "after" => write(fault),
            "run" if fault["when"] == "after" => run(fault),
            "flip_byte" => flip_byte(fault),
            _ => {}
        }
    }
    log(
        layout,
        &args,
        &cwd,
        Some(code),
        fault.as_ref().unwrap_or(&Value::Null),
    );
    ExitCode::from(code.clamp(0, 255) as u8)
}

/// A fault matches when every word in its `match` list is one of the
/// arguments. An empty list matches any call.
fn matches(fault: &Value, args: &[String]) -> bool {
    fault["match"].as_array().is_none_or(|words| {
        words
            .iter()
            .all(|word| args.iter().any(|arg| Some(arg.as_str()) == word.as_str()))
    })
}

fn write(fault: &Value) {
    if let Some(path) = fault["path"].as_str() {
        let _ = std::fs::write(path, fault["text"].as_str().unwrap_or_default());
    }
}

fn run(fault: &Value) {
    let argv: Vec<&str> = fault["argv"]
        .as_array()
        .map(|argv| argv.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if let Some((program, args)) = argv.split_first() {
        let _ = Command::new(program).args(args).status();
    }
}

/// How long `wait` holds jj back at most, so a broken test cannot leave a
/// shim running for ever.
const WAIT_LIMIT: std::time::Duration = std::time::Duration::from_secs(20);

fn wait(fault: &Value) {
    let Some(until) = fault["until"].as_str() else {
        return;
    };
    let _ = std::fs::write(format!("{until}.waiting"), std::process::id().to_string());
    let deadline = std::time::Instant::now() + WAIT_LIMIT;
    while !Path::new(until).exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

fn flip_byte(fault: &Value) {
    let Some(path) = fault["path"].as_str() else {
        return;
    };
    let Ok(mut bytes) = std::fs::read(path) else {
        return;
    };
    let offset = fault["offset"].as_u64().unwrap_or(0) as usize;
    if let Some(byte) = bytes.get_mut(offset) {
        *byte ^= 0x01;
        let _ = std::fs::write(path, bytes);
    }
}

fn log(layout: &Layout, args: &[String], cwd: &Path, code: Option<i32>, fault: &Value) {
    append_line(
        &layout.jj().join("calls.jsonl"),
        &json!({"args": args, "cwd": cwd, "code": code, "fault": fault}),
    );
}
