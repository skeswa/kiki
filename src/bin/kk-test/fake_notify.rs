//! The fake notification command. Kiki runs it as `[notifications] command`
//! and writes one event as JSON to its standard input.
//!
//! It records each call in `$HOME/fakes/notify/sent.jsonl`. While the file
//! `$HOME/fakes/notify/fail` exists, it records the call and fails, so a
//! test can check that a failed notification loses only itself.

use std::io::Read;
use std::process::ExitCode;

use kiki::outside::fake::{Layout, append_line};
use serde_json::{Value, json};

pub fn main(layout: &Layout) -> ExitCode {
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    let event: Value = serde_json::from_str(&input).unwrap_or(Value::String(input));
    let failing = layout.notify().join("fail").exists();
    append_line(
        &layout.notify().join("sent.jsonl"),
        &json!({
            "args": std::env::args().skip(1).collect::<Vec<_>>(),
            "event": event,
            "failed": failing,
        }),
    );
    if failing {
        eprintln!("kiki-notify: failing on purpose");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
