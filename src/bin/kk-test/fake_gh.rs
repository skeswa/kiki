//! The fake `gh`. It records every call in `$HOME/fakes/gh/calls.jsonl` and
//! keeps the pull requests it opened in `$HOME/fakes/gh/prs.json`, in the
//! field names `gh --json` uses. A test changes a pull request's state by
//! editing that file.
//!
//! Cases the testing chapter asks for (`docs/reference/book/14-testing.md#fakes`):
//!
//! - no network: the file `offline` exists, and every call fails;
//! - no sign-in: the file `signed-out` exists, and every call fails with
//!   exit code 4, as `gh` does;
//! - any other answer: `answers.json` holds a list of
//!   `{"args": [...], "stdout": "...", "stderr": "...", "exit_code": 0}`.
//!   The first whose `args` begin the call wins, before anything else.

use std::path::Path;
use std::process::ExitCode;

use kiki::outside::fake::{Layout, append_line, locked};
use serde_json::{Value, json};

pub fn main(layout: &Layout) -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = layout.gh();
    append_line(
        &dir.join("calls.jsonl"),
        &json!({"args": args, "cwd": std::env::current_dir().unwrap_or_default()}),
    );

    if dir.join("offline").exists() {
        eprintln!("error connecting to api.github.com");
        return ExitCode::from(1);
    }
    if dir.join("signed-out").exists() {
        eprintln!("To get started with GitHub CLI, please run:  gh auth login");
        return ExitCode::from(4);
    }
    if let Some(answer) = canned(&dir.join("answers.json"), &args) {
        print!("{}", answer["stdout"].as_str().unwrap_or_default());
        eprint!("{}", answer["stderr"].as_str().unwrap_or_default());
        return ExitCode::from(answer["exit_code"].as_u64().unwrap_or(0) as u8);
    }

    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["auth", "status", ..] => {
            println!("Logged in to github.com as kiki-test");
            ExitCode::SUCCESS
        }
        ["pr", "create", rest @ ..] => create(&dir, rest),
        ["pr", "list", rest @ ..] => list(&dir, rest),
        _ => {
            eprintln!("fake gh: no answer for {args:?}");
            ExitCode::from(1)
        }
    }
}

fn canned(path: &Path, args: &[String]) -> Option<Value> {
    let answers: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    answers.as_array()?.iter().find_map(|answer| {
        let want = answer["args"].as_array()?;
        let starts = want.len() <= args.len()
            && want
                .iter()
                .zip(args)
                .all(|(want, arg)| want.as_str() == Some(arg.as_str()));
        starts.then(|| answer.clone())
    })
}

/// The value after `--name`, as in `--head login`.
fn flag<'a>(args: &'a [&str], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|arg| *arg == name)
        .and_then(|at| args.get(at + 1).copied())
}

fn create(dir: &Path, args: &[&str]) -> ExitCode {
    let (Some(head), Some(base)) = (flag(args, "--head"), flag(args, "--base")) else {
        eprintln!("fake gh: pr create needs --head and --base");
        return ExitCode::from(1);
    };
    let prs = dir.join("prs.json");
    let url = locked(&prs, || {
        let mut all = read_prs(&prs);
        let number = all.len() as u64 + 1;
        let url = format!("https://github.com/kiki-test/app/pull/{number}");
        all.push(json!({
            "number": number,
            "url": url,
            "state": "OPEN",
            "headRefName": head,
            "baseRefName": base,
            "headRefOid": null,
            "mergeCommit": null,
            "title": flag(args, "--title").unwrap_or_default(),
            "body": flag(args, "--body").unwrap_or_default(),
        }));
        let _ = std::fs::write(&prs, serde_json::to_vec_pretty(&all).unwrap_or_default());
        url
    });
    println!("{url}");
    ExitCode::SUCCESS
}

fn list(dir: &Path, args: &[&str]) -> ExitCode {
    let state = flag(args, "--state").unwrap_or("open").to_ascii_uppercase();
    let head = flag(args, "--head");
    let fields: Option<Vec<&str>> = flag(args, "--json").map(|list| list.split(',').collect());
    let found: Vec<Value> = read_prs(&dir.join("prs.json"))
        .into_iter()
        .filter(|pr| head.is_none_or(|head| pr["headRefName"] == head))
        .filter(|pr| state == "ALL" || pr["state"] == state.as_str())
        .map(|pr| match &fields {
            None => pr,
            Some(fields) => fields
                .iter()
                .map(|field| (field.to_string(), pr[field].clone()))
                .collect(),
        })
        .collect();
    println!("{}", Value::Array(found));
    ExitCode::SUCCESS
}

fn read_prs(path: &Path) -> Vec<Value> {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}
