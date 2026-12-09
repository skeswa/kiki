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
//! the middle of the first, so a race happens the same way every time.
//! `wait` writes `<until>.waiting`, then holds jj back until the file
//! `until` exists, so a test can act while jj is still running. Every call
//! is logged to `$HOME/fakes/jj/calls.jsonl`.
//!
//! The shim can work inside whichever program calls jj. `kk-test` and the
//! test kit use [`runner`] and [`begin`] directly, so most of their jj
//! calls start one program, not two. Under load, the extra program cost
//! about 10 ms a call, and the suite makes over 20,000 calls. A call that a
//! waiting fault matches still goes through the `jj` link in
//! `$HOME/fakes/bin`, which runs this code in a `kk-test` of its own. A
//! fault such as `wait` holds jj in that separate program, so a test can
//! kill its caller and see that jj lives on. Any other program, such as a
//! check command, finds that link on its `PATH` too.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use super::{Layout, append_line, bump_counter, faults, take_fault};
use crate::outside::clock::utc_text;
use crate::outside::jj::Runner;
use crate::outside::{ProgramOutput, run_program};

/// What to do for one jj call, from [`begin`].
pub enum Plan {
    /// Run the real jj, at `program`, with these changes to the
    /// environment. Then call [`end`] with `fault`.
    Run {
        program: PathBuf,
        set: Vec<(String, String)>,
        remove: Vec<String>,
        fault: Option<Value>,
    },
    /// Do not run jj. End with this code and error text instead.
    Answer { code: i32, stderr: String },
}

/// Gets one jj call ready: takes the first fault that matches `args`, does
/// what that fault does before jj runs, and picks the next seed.
pub fn begin(layout: &Layout, args: &[String], cwd: &Path) -> Plan {
    let dir = layout.jj();
    let real = std::fs::read_to_string(dir.join("real")).unwrap_or_default();
    let real = real.trim();
    if real.is_empty() {
        return Plan::Answer {
            code: 127,
            stderr: format!("jj shim: {} names no real jj\n", dir.join("real").display()),
        };
    }

    let fault = take_fault(&dir.join("faults"), |fault| matches(fault, args));
    let action = fault
        .as_ref()
        .and_then(|fault| fault["action"].as_str())
        .unwrap_or("");
    let when_before = fault.as_ref().is_some_and(|f| f["when"] != "after");
    match action {
        "fail" => {
            let fault = fault.unwrap_or(Value::Null);
            let code = fault["exit_code"].as_u64().unwrap_or(1) as i32;
            log(layout, args, cwd, code, &fault);
            return Plan::Answer {
                code,
                stderr: format!(
                    "{}\n",
                    fault["stderr"]
                        .as_str()
                        .unwrap_or("jj shim: failed on purpose")
                ),
            };
        }
        "write" if when_before => write(fault.as_ref().unwrap_or(&Value::Null)),
        "run" if when_before => run(fault.as_ref().unwrap_or(&Value::Null)),
        "wait" => wait(fault.as_ref().unwrap_or(&Value::Null)),
        _ => {}
    }

    let seed = bump_counter(&dir.join("seed"));
    let stamp = utc_text(layout.now_ms());
    let mut set = Vec::new();
    // jj also reads Git's settings from the home folder, such as a global
    // ignore file (`core.excludesFile`). So jj gets the test's home folder
    // even when the caller is a test itself, whose `HOME` is the
    // developer's, and a developer's settings cannot change what jj saves.
    if let Some(home) = layout.root.parent() {
        set.push(("HOME".to_string(), home.display().to_string()));
    }
    for (key, value) in [
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("JJ_USER", "Kiki Test"),
        ("JJ_EMAIL", "test@kiki.invalid"),
        ("JJ_OP_HOSTNAME", "kiki-test"),
        ("JJ_OP_USERNAME", "kiki-test"),
    ] {
        set.push((key.to_string(), value.to_string()));
    }
    set.push(("JJ_TIMESTAMP".to_string(), stamp.clone()));
    set.push(("JJ_OP_TIMESTAMP".to_string(), stamp));
    set.push(("JJ_RANDOMNESS_SEED".to_string(), seed.to_string()));
    let config = dir.join("config.toml");
    if config.is_file() {
        set.push(("JJ_CONFIG".to_string(), config.display().to_string()));
    }
    Plan::Run {
        program: PathBuf::from(real),
        set,
        remove: vec!["XDG_CONFIG_HOME".to_string()],
        fault,
    }
}

/// Finishes one jj call that [`begin`] let run: does what its fault does
/// after jj, and logs the call.
pub fn end(layout: &Layout, args: &[String], cwd: &Path, code: i32, fault: Option<&Value>) {
    if let Some(fault) = fault {
        match fault["action"].as_str().unwrap_or("") {
            "write" if fault["when"] == "after" => write(fault),
            "run" if fault["when"] == "after" => run(fault),
            "flip_byte" => flip_byte(fault),
            _ => {}
        }
    }
    log(layout, args, cwd, code, fault.unwrap_or(&Value::Null));
}

/// How `kk-test` starts jj: the real jj, through [`begin`] and [`end`].
///
/// With no `jj` link in `$HOME/fakes/bin`, it acts as if jj were not
/// installed, so a test can remove the link to show that case. A call that
/// a waiting fault matches goes through the link (see the module notes).
pub fn runner(layout: Layout) -> Runner {
    Box::new(move |call| {
        let link = layout.program("jj");
        if !link.exists() || has_fault(&layout, &call.args) {
            let mut linked = call.clone();
            linked.program = link;
            return run_program(&linked, None, None);
        }
        // jj sees its folder with links resolved, as the shim program
        // once logged it.
        let cwd = match &call.cwd {
            Some(dir) => std::fs::canonicalize(dir).unwrap_or_else(|_| dir.clone()),
            None => std::env::current_dir().unwrap_or_default(),
        };
        match begin(&layout, &call.args, &cwd) {
            Plan::Answer { code, stderr } => Ok(ProgramOutput {
                code: Some(code),
                stdout: Vec::new(),
                stderr: stderr.into_bytes(),
            }),
            Plan::Run {
                program,
                set,
                remove,
                fault,
            } => {
                let mut real = call.clone();
                real.program = program;
                real.set_env.extend(set);
                real.remove_env.extend(remove);
                let output = run_program(&real, None, None);
                let code = match &output {
                    Ok(output) => output.code.unwrap_or(1),
                    Err(_) => 127,
                };
                end(&layout, &call.args, &cwd, code, fault.as_ref());
                output
            }
        }
    })
}

/// Whether a waiting fault matches `args`. Such a call should go through
/// the `jj` link, so the fault acts in a program of its own.
pub fn has_fault(layout: &Layout, args: &[String]) -> bool {
    faults(&layout.jj().join("faults"))
        .iter()
        .any(|(_, fault)| matches(fault, args))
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

fn log(layout: &Layout, args: &[String], cwd: &Path, code: i32, fault: &Value) {
    append_line(
        &layout.jj().join("calls.jsonl"),
        &json!({"args": args, "cwd": cwd, "code": code, "fault": fault}),
    );
}
