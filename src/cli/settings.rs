//! `kk config`: reads the settings file. Change it with an editor.
//!
//! The rules are in `docs/reference/book/09-commands.md#kk-config`, and the
//! keys in `docs/reference/book/11-configuration.md`.
//!
//! `kk config show` and `kk config path` still work while the file has a
//! mistake, because they are how you find it. `kk config get` stops with
//! exit code 2 then, like every other command.

use std::path::{Path, PathBuf};

use serde_json::json;

use super::{Output, begin, tilde};
use crate::caller;
use crate::config::Config;
use crate::failure::Failure;
use crate::outside::Outside;
use crate::outside::jj;

/// `kk config path`: the file's full path, whether or not it exists.
pub(super) fn path(outside: &Outside) -> Result<Output, Failure> {
    caller::require_owner("kk config path")?;
    let config = Config::read()?;
    catch_up_if_readable(outside, &config)?;
    Ok(Output {
        json: json!({ "path": config.path(), "exists": config.path().is_file() }),
        text: config.path().display().to_string(),
    })
}

/// `kk config get <key>`: the value used here.
pub(super) fn get(outside: &Outside, key: &str) -> Result<Output, Failure> {
    caller::require_owner("kk config get")?;
    let config = Config::load()?;
    super::warn(&config.warnings());
    let started = begin(outside)?;
    let repo = repo_here(&started.cwd);
    let entry = config.entry(repo.as_deref(), key).ok_or_else(|| {
        Failure::new(
            2,
            "unknown_key",
            format!("{key} is not a setting kiki knows. Keys look like limits.live_agents"),
        )
        .with_next("kk config show")
    })?;
    Ok(Output {
        json: json!({
            "key": entry.key,
            "value": entry.value.to_json(),
            "source": entry.source.as_str(),
        }),
        text: entry.value.to_plain(),
    })
}

/// `kk config show`: every key, its value, and where it came from, then
/// the file's mistakes.
pub(super) fn show(outside: &Outside) -> Result<Output, Failure> {
    caller::require_owner("kk config show")?;
    let config = Config::read()?;
    let cwd = catch_up_if_readable(outside, &config)?;
    let repo = repo_here(&cwd);
    let entries = config.entries(repo.as_deref());
    let notes = config.notes(repo.as_deref());

    let width = entries.iter().map(|e| e.key.len()).max().unwrap_or(0);
    let values: Vec<String> = entries.iter().map(|e| e.value.to_toml()).collect();
    let value_width = values.iter().map(String::len).max().unwrap_or(0).min(40);
    let mut text = vec![format!(
        "file  {}{}",
        tilde(config.path()),
        if config.path().is_file() {
            ""
        } else {
            " (missing, so every value is the default)"
        }
    )];
    if let Some(repo) = &repo {
        text.push(format!("repo  {}", tilde(repo)));
    }
    text.push(String::new());
    for (entry, value) in entries.iter().zip(&values) {
        text.push(format!(
            "{:width$}  {:value_width$}  {}",
            entry.key,
            value,
            entry.source.as_str()
        ));
    }
    if !config.mistakes().is_empty() {
        text.push(String::new());
        text.push("Mistakes in the file:".to_string());
        for mistake in config.mistakes() {
            let kind = if mistake.stops { "error" } else { "warning" };
            text.push(format!("  {kind}  {}", mistake.describe()));
        }
    }
    if !notes.is_empty() {
        text.push(String::new());
        text.push("Notes:".to_string());
        for note in &notes {
            text.push(format!("  {note}"));
        }
    }

    let settings: Vec<_> = entries
        .iter()
        .map(|entry| {
            json!({
                "key": entry.key,
                "value": entry.value.to_json(),
                "source": entry.source.as_str(),
            })
        })
        .collect();
    let mistakes: Vec<_> = config
        .mistakes()
        .iter()
        .map(|mistake| {
            json!({
                "line": mistake.line,
                "key": mistake.key,
                "message": mistake.message,
                "severity": if mistake.stops { "error" } else { "warning" },
            })
        })
        .collect();
    Ok(Output {
        json: json!({
            "file": config.path(),
            "exists": config.path().is_file(),
            "repo": repo,
            "settings": settings,
            "mistakes": mistakes,
            "notes": notes,
        }),
        text: text.join("\n"),
    })
}

/// Catches up, as every command does first, but only while the file has
/// no mistake that stops commands: a broken file may name a state folder
/// that kiki cannot use. Returns the current folder.
fn catch_up_if_readable(outside: &Outside, config: &Config) -> Result<PathBuf, Failure> {
    if config.failure().is_none() {
        Ok(begin(outside)?.cwd)
    } else {
        Ok(std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/")))
    }
}

/// The main folder of the jj repo that holds `cwd`, whose repo table
/// applies here. A repo table applies by its path, whether or not kiki
/// manages that repo yet.
pub(super) fn repo_here(cwd: &Path) -> Option<PathBuf> {
    jj::place(cwd).map(|place| place.main)
}
