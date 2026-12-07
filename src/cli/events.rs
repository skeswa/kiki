//! `kk events`: kiki's event list. See
//! `docs/reference/book/09-commands.md#kk-events` and
//! `docs/reference/book/12-observability.md#events`.
//!
//! The cursor is an event's `seq` number. One `seq` names one event in
//! every repo and every folder, so a script can move between folders and
//! go on from its cursor. SQLite lets one program write at a time, so a
//! lower number never appears after a higher one has been read, and
//! "everything after my cursor" never misses an event.

use std::io::Write;
use std::time::Duration;

use rusqlite::Connection;
use serde_json::{Value, json};

use super::{Output, Started, begin};
use crate::failure::Failure;
use crate::outside::clock::utc_text;
use crate::thread::which;

/// How often `--follow` looks for new events.
const FOLLOW_EVERY: Duration = Duration::from_millis(20);

/// `kk events`. It prints as it goes, one line per event, so it returns
/// an empty [`Output`].
pub(super) fn events(
    outside: &crate::outside::Outside,
    as_json: bool,
    thread: Option<&str>,
    since: Option<i64>,
    follow: bool,
) -> Result<Output, Failure> {
    let Started { store, cwd, .. } = begin(outside)?;
    let thread_id = match thread {
        Some(word) => Some(which::one(&store, Some(word), &cwd, "kk events --thread")?),
        None => None,
    };
    let repo_id = match &thread_id {
        Some(_) => None,
        None => which::current_repo(&store, &cwd)?.map(|repo| repo.repo_id),
    };
    let filter = Filter { repo_id, thread_id };
    let mut after = since.unwrap_or(0);
    loop {
        let found = read(store.reader(), &filter, after)?;
        let mut stdout = std::io::stdout().lock();
        for event in &found {
            after = event.seq;
            let line = if as_json {
                event.json.to_string()
            } else {
                event.text.clone()
            };
            // A closed pipe, as in `kk events --follow | head -3`, ends it.
            if writeln!(stdout, "{line}")
                .and_then(|()| stdout.flush())
                .is_err()
            {
                return Ok(Output::nothing());
            }
        }
        drop(stdout);
        if !follow {
            return Ok(Output::nothing());
        }
        std::thread::sleep(FOLLOW_EVERY);
    }
}

struct Filter {
    repo_id: Option<String>,
    thread_id: Option<String>,
}

struct Shown {
    seq: i64,
    json: Value,
    text: String,
}

/// The events after `after`, oldest first.
fn read(conn: &Connection, filter: &Filter, after: i64) -> Result<Vec<Shown>, Failure> {
    let mut statement = conn
        .prepare(
            "SELECT e.seq, e.at, e.repo_id, e.thread_id, e.actor, e.kind, e.detail,
                    t.slug, a.slug
             FROM events e
             LEFT JOIN threads t ON t.thread_id = e.thread_id
             LEFT JOIN threads a ON a.thread_id = e.actor
             WHERE e.seq > ?1
               AND (?2 IS NULL OR e.repo_id = ?2)
               AND (?3 IS NULL OR e.thread_id = ?3)
             ORDER BY e.seq",
        )
        .map_err(db("read the events"))?;
    statement
        .query_map(
            rusqlite::params![after, filter.repo_id, filter.thread_id],
            |row| {
                let seq: i64 = row.get(0)?;
                let at: i64 = row.get(1)?;
                let actor: String = row.get(4)?;
                let kind: String = row.get(5)?;
                let detail: Value =
                    serde_json::from_str(&row.get::<_, String>(6)?).unwrap_or(Value::Null);
                let thread_name: Option<String> = row.get(7)?;
                let actor_name: Option<String> = row.get(8)?;
                let time = utc_text(at);
                let text = format!(
                    "{seq:<5} {}  {:<12} {:<10} {:<20} {}",
                    &time[11..19],
                    thread_name.as_deref().unwrap_or("-"),
                    actor_name.as_deref().unwrap_or(&actor),
                    kind,
                    summary(&detail)
                )
                .trim_end()
                .to_string();
                let json = json!({
                    "seq": seq,
                    "time": time,
                    "repo_id": row.get::<_, Option<String>>(2)?,
                    "thread_id": row.get::<_, Option<String>>(3)?,
                    "actor": actor,
                    "kind": kind,
                    "detail": detail,
                });
                Ok(Shown { seq, json, text })
            },
        )
        .map_err(db("read the events"))?
        .collect::<Result<_, _>>()
        .map_err(db("read the events"))
}

/// A short line from an event's detail: its plain values, such as paths.
fn summary(detail: &Value) -> String {
    let Some(object) = detail.as_object() else {
        return String::new();
    };
    let mut parts = Vec::new();
    for value in object.values() {
        match value {
            Value::String(text) => parts.push(text.clone()),
            Value::Array(items) => parts.extend(
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string)),
            ),
            Value::Number(number) => parts.push(number.to_string()),
            _ => {}
        }
    }
    let line = parts.join(" ");
    if line.chars().count() > 60 {
        format!("{}…", line.chars().take(59).collect::<String>())
    } else {
        line
    }
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}
