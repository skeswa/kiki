//! Kiki's settings, read from one [TOML](https://toml.io/) file:
//! `~/.config/kiki/config.toml`.
//!
//! Every key has a default, so kiki works with no file at all. A value comes
//! from the first of these that has one: a flag on the command, the repo's
//! table in the file, the rest of the file, then the default. The command
//! applies its own flags; this module does the rest. The keys, their
//! defaults, and these rules are in `docs/reference/book/11-configuration.md`.
//!
//! The file is read again by each command and hook, so a change applies to
//! the next one. Only the user's file counts. A settings file inside a repo
//! is never read, because an agent could edit it, and some settings are
//! commands that run outside the agent's sandbox
//! (`11-configuration.md#why-there-is-no-repo-file`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::json;
use toml::de::{DeTable, DeValue};

use crate::failure::Failure;
use crate::outside::HarnessKind;
use crate::outside::harness::Permissions;

/// Where the file lives, below the home folder. No environment variable
/// moves it (`11-configuration.md#where-settings-live`).
const FILE: &str = ".config/kiki/config.toml";

/// The home folder, from the `HOME` environment variable. Each test gives
/// `kk` its own.
pub fn home() -> Result<PathBuf, Failure> {
    std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| {
            Failure::failed(
                "no_home",
                "HOME is not set, so kiki cannot find its settings or its state folder",
            )
        })
}

/// The folder for kiki's database, locks, and generated files: the
/// `[paths] state_dir` setting, `~/.local/share/kiki` by default.
///
/// It reads the settings file, so it fails with exit code 2 while the file
/// has a mistake. A hook ignores that failure and does nothing, as the
/// configuration chapter asks.
pub fn state_dir() -> Result<PathBuf, Failure> {
    Ok(Config::load()?.settings(None).paths.state_dir)
}

/// The settings file as it was read, with every mistake found in it.
pub struct Config {
    path: PathBuf,
    home: PathBuf,
    /// Values from the file outside any repo table.
    user: Layer,
    /// Each repo table: the repo's main folder and its values.
    repos: Vec<(PathBuf, Layer)>,
    mistakes: Vec<Mistake>,
}

/// Values found in one part of the file, by key name.
type Layer = BTreeMap<&'static str, Value>;

/// Something wrong in the settings file.
#[derive(Debug, Clone)]
pub struct Mistake {
    /// The line in the file, counted from 1, when kiki knows it.
    pub line: Option<usize>,
    /// The key as written, such as `limits.live_agents`.
    pub key: String,
    /// One plain sentence.
    pub message: String,
    /// True for a value that stops every command (exit code 2). False for a
    /// warning, such as an unknown key.
    pub stops: bool,
}

impl Mistake {
    /// `line 3: limits.live_agents must be ...`.
    pub fn describe(&self) -> String {
        match self.line {
            Some(line) => format!("line {line}: {}", self.message),
            None => self.message.clone(),
        }
    }
}

/// Where a value came from, as `kk config show` prints it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Default,
    User,
    Repo,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Default => "default",
            Source::User => "user",
            Source::Repo => "repo",
        }
    }
}

/// One setting's value, already checked against its key's kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Text(String),
    Number(i64),
    Bool(bool),
    List(Vec<String>),
}

impl Value {
    /// The value as JSON, for `--json`.
    pub fn to_json(&self) -> serde_json::Value {
        match self {
            Value::Text(text) => json!(text),
            Value::Number(number) => json!(number),
            Value::Bool(flag) => json!(flag),
            Value::List(items) => json!(items),
        }
    }

    /// The value as it would be written in the file, such as `"5m"` or
    /// `["cargo test"]`.
    pub fn to_toml(&self) -> String {
        match self {
            Value::Text(text) => quote(text),
            Value::Number(number) => number.to_string(),
            Value::Bool(flag) => flag.to_string(),
            Value::List(items) => {
                let items: Vec<String> = items.iter().map(|item| quote(item)).collect();
                format!("[{}]", items.join(", "))
            }
        }
    }

    /// The value for `kk config get`: text without quotes, so a script can
    /// use it as it is.
    pub fn to_plain(&self) -> String {
        match self {
            Value::Text(text) => text.clone(),
            other => other.to_toml(),
        }
    }

    fn text(&self) -> &str {
        match self {
            Value::Text(text) => text,
            _ => "",
        }
    }

    fn number(&self) -> i64 {
        match self {
            Value::Number(number) => *number,
            _ => 0,
        }
    }

    fn flag(&self) -> bool {
        matches!(self, Value::Bool(true))
    }

    fn list(&self) -> Vec<String> {
        match self {
            Value::List(items) => items.clone(),
            _ => Vec::new(),
        }
    }
}

/// A TOML basic string. JSON's escapes are valid TOML ones.
fn quote(text: &str) -> String {
    serde_json::Value::String(text.to_string()).to_string()
}

/// One line of `kk config show`.
#[derive(Debug, Clone)]
pub struct Entry {
    pub key: &'static str,
    pub value: Value,
    pub source: Source,
}

impl Config {
    /// Reads the file, and fails with exit code 2 if it has a mistake that
    /// stops commands. Warnings, such as unknown keys, are kept in
    /// [`Config::warnings`] for the command to print.
    pub fn load() -> Result<Config, Failure> {
        let config = Config::read()?;
        match config.failure() {
            Some(failure) => Err(failure),
            None => Ok(config),
        }
    }

    /// Reads the file and keeps every mistake, without failing because of
    /// them. `kk config show` uses it to list them. A value with a mistake
    /// is left out, so the default or the outer value is used in its place.
    pub fn read() -> Result<Config, Failure> {
        let home = home()?;
        let path = home.join(FILE);
        let mut config = Config {
            path,
            home,
            user: Layer::new(),
            repos: Vec::new(),
            mistakes: Vec::new(),
        };
        let text = match std::fs::read(&config.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(config),
            Err(error) => {
                config.stop(None, "", format!("the file could not be read: {error}"));
                return Ok(config);
            }
        };
        let Ok(text) = String::from_utf8(text) else {
            config.stop(None, "", "the file is not UTF-8 text".to_string());
            return Ok(config);
        };
        match DeTable::parse(&text) {
            Ok(table) => {
                let mut reader = Reader {
                    source: &text,
                    home: &config.home,
                    mistakes: Vec::new(),
                    repos: Vec::new(),
                };
                let mut user = Layer::new();
                reader.table(table.get_ref(), "", "", &mut user, false);
                config.user = user;
                config.repos = reader.repos;
                config.mistakes = reader.mistakes;
                config.check_together();
            }
            Err(error) => {
                let line = error.span().map(|span| line_of(&text, span.start));
                let message = error.message().trim().to_string();
                config.mistakes.push(Mistake {
                    line,
                    key: String::new(),
                    message: format!("the file is not valid TOML: {message}"),
                    stops: true,
                });
            }
        }
        Ok(config)
    }

    /// The file's full path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Every mistake, in the order found.
    pub fn mistakes(&self) -> &[Mistake] {
        &self.mistakes
    }

    /// Warnings to print on standard error, each naming the file.
    pub fn warnings(&self) -> Vec<String> {
        self.mistakes
            .iter()
            .filter(|mistake| !mistake.stops)
            .map(|mistake| self.located(mistake))
            .collect()
    }

    /// A mistake with the file's path in front: `<file> line 3: ...`.
    pub fn located(&self, mistake: &Mistake) -> String {
        match mistake.line {
            Some(line) => format!("{} line {line}: {}", self.path.display(), mistake.message),
            None => format!("{}: {}", self.path.display(), mistake.message),
        }
    }

    /// The failure that a command reports for a broken file: exit code 2,
    /// naming the file, the line, and the key.
    pub fn failure(&self) -> Option<Failure> {
        let stopping: Vec<&Mistake> = self.mistakes.iter().filter(|m| m.stops).collect();
        let first = stopping.first()?;
        let more = match stopping.len() - 1 {
            0 => String::new(),
            1 => " (and 1 more mistake)".to_string(),
            n => format!(" (and {n} more mistakes)"),
        };
        let message = format!("{}{more}", self.located(first));
        Some(Failure::new(2, "config_invalid", message).with_next("kk config show"))
    }

    /// Every key with the value used for the repo whose main folder is
    /// `repo`, or outside any repo when it is `None`.
    pub fn entries(&self, repo: Option<&Path>) -> Vec<Entry> {
        let table = self.repo_layer(repo);
        KEYS.iter()
            .map(|key| {
                let (value, source) = if let Some(value) = table.and_then(|t| t.get(key.name)) {
                    (value.clone(), Source::Repo)
                } else if let Some(value) = self.user.get(key.name) {
                    (value.clone(), Source::User)
                } else {
                    (key.default.value(), Source::Default)
                };
                Entry {
                    key: key.name,
                    value,
                    source,
                }
            })
            .collect()
    }

    /// The value of one key, by its dotted name, such as
    /// `limits.live_agents`. `None` if there is no such key.
    pub fn entry(&self, repo: Option<&Path>, name: &str) -> Option<Entry> {
        self.entries(repo)
            .into_iter()
            .find(|entry| entry.key == name)
    }

    /// The settings for the repo whose main folder is `repo`, or outside
    /// any repo when it is `None`.
    pub fn settings(&self, repo: Option<&Path>) -> Settings {
        let entries = self.entries(repo);
        let values: BTreeMap<&str, &Value> = entries.iter().map(|e| (e.key, &e.value)).collect();
        Settings::build(&|name| values[name], &self.home)
    }

    /// Facts about the values that are not mistakes, but that change what
    /// a setting does. `kk config show` prints them.
    pub fn notes(&self, repo: Option<&Path>) -> Vec<String> {
        let settings = self.settings(repo);
        let mut notes = Vec::new();
        if settings.arrive_trunk.approval == Approval::Pr && !settings.github.prs {
            notes.push(
                "arrive.trunk.approval = \"pr\" has no effect while github.prs is false"
                    .to_string(),
            );
        }
        notes
    }

    fn repo_layer(&self, repo: Option<&Path>) -> Option<&Layer> {
        let repo = repo?;
        let repo = std::fs::canonicalize(repo).unwrap_or_else(|_| repo.to_path_buf());
        // Two tables may name one folder, such as `~/code/shop` and its full
        // path. The TOML reader keeps tables in name order, so the one whose
        // name sorts last wins.
        self.repos
            .iter()
            .rev()
            .find(|(path, _)| *path == repo)
            .map(|(_, layer)| layer)
    }

    fn stop(&mut self, line: Option<usize>, key: &str, message: String) {
        self.mistakes.push(Mistake {
            line,
            key: key.to_string(),
            message,
            stops: true,
        });
    }

    /// Checks that need two keys at once. Each value alone was fine.
    fn check_together(&mut self) {
        let mut found = Vec::new();
        let mut places: Vec<Option<&Path>> = vec![None];
        places.extend(self.repos.iter().map(|(path, _)| Some(path.as_path())));
        for place in places {
            let settings = self.settings(place);
            if settings.notifications.provider == Provider::Command
                && settings.notifications.command.is_empty()
            {
                found.push(
                    "notifications.command must name a program when notifications.provider is \"command\""
                        .to_string(),
                );
            }
        }
        found.dedup();
        for message in found {
            self.stop(None, "notifications.command", message);
        }
    }
}

/// Turns the parsed file into layers, collecting mistakes.
struct Reader<'a> {
    source: &'a str,
    home: &'a Path,
    mistakes: Vec<Mistake>,
    repos: Vec<(PathBuf, Layer)>,
}

impl Reader<'_> {
    /// Reads one table. `prefix` is the dotted key name so far, such as
    /// `arrive.parent`. `shown` is how the table is named in messages,
    /// which differs inside a repo table.
    fn table(
        &mut self,
        table: &DeTable<'_>,
        prefix: &str,
        shown: &str,
        layer: &mut Layer,
        in_repo: bool,
    ) {
        for (key, value) in table.iter() {
            let part = key.get_ref().as_ref();
            let name = join(prefix, part);
            let shown_name = join(shown, &shown_part(part));
            let key_line = line_of(self.source, key.span().start);
            let value_line = line_of(self.source, value.span().start);

            if prefix.is_empty() && part == "repo" && !in_repo {
                self.repo_tables(value.get_ref(), value_line);
                continue;
            }
            if let Some(known) = KEYS.iter().find(|known| known.name == name) {
                if in_repo && !known.per_repo {
                    self.warn(
                        key_line,
                        &shown_name,
                        format!("{shown_name} cannot be set for one repo, so it is ignored here"),
                    );
                    continue;
                }
                match known.check(value.get_ref(), self.home) {
                    Ok(checked) => {
                        layer.insert(known.name, checked);
                    }
                    Err(problem) => self.mistakes.push(Mistake {
                        line: Some(value_line),
                        key: shown_name.clone(),
                        message: format!("{shown_name} {problem}"),
                        stops: true,
                    }),
                }
            } else if is_table_name(&name) {
                match value.get_ref().as_table() {
                    Some(inner) => self.table(inner, &name, &shown_name, layer, in_repo),
                    None => self.mistakes.push(Mistake {
                        line: Some(value_line),
                        key: shown_name.clone(),
                        message: format!("{shown_name} must be a table, such as [{name}]"),
                        stops: true,
                    }),
                }
            } else {
                self.warn(
                    key_line,
                    &shown_name,
                    format!("{shown_name} is not a setting kiki knows"),
                );
            }
        }
    }

    /// Reads `[repo."<path>"]` tables.
    fn repo_tables(&mut self, value: &DeValue<'_>, line: usize) {
        let Some(tables) = value.as_table() else {
            self.mistakes.push(Mistake {
                line: Some(line),
                key: "repo".to_string(),
                message: "repo must hold tables named by a repo's full path, such as [repo.\"/Users/ana/code/shop\"]".to_string(),
                stops: true,
            });
            return;
        };
        for (key, value) in tables.iter() {
            let raw = key.get_ref().as_ref();
            let shown = format!("repo.{}", quote(raw));
            let value_line = line_of(self.source, value.span().start);
            let Some(path) = expand(raw, self.home) else {
                self.mistakes.push(Mistake {
                    line: Some(line_of(self.source, key.span().start)),
                    key: shown.clone(),
                    message: format!("{shown} must name a full path, or one that starts with ~"),
                    stops: true,
                });
                continue;
            };
            let Some(inner) = value.get_ref().as_table() else {
                self.mistakes.push(Mistake {
                    line: Some(value_line),
                    key: shown.clone(),
                    message: format!("{shown} must be a table"),
                    stops: true,
                });
                continue;
            };
            let path = std::fs::canonicalize(&path).unwrap_or(path);
            let mut layer = Layer::new();
            self.table(inner, "", &shown, &mut layer, true);
            self.repos.push((path, layer));
        }
    }

    fn warn(&mut self, line: usize, key: &str, message: String) {
        self.mistakes.push(Mistake {
            line: Some(line),
            key: key.to_string(),
            message,
            stops: false,
        });
    }
}

fn join(prefix: &str, part: &str) -> String {
    if prefix.is_empty() {
        part.to_string()
    } else {
        format!("{prefix}.{part}")
    }
}

/// A key part as it would be written, quoted if it needs quotes.
fn shown_part(part: &str) -> String {
    let bare = !part.is_empty()
        && part
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-');
    if bare { part.to_string() } else { quote(part) }
}

/// Whether some key lives inside the table `name`, such as `arrive` or
/// `harness.codex`.
fn is_table_name(name: &str) -> bool {
    KEYS.iter().any(|key| {
        key.name
            .strip_prefix(name)
            .is_some_and(|rest| rest.starts_with('.'))
    })
}

/// The line, counted from 1, that holds byte `offset` of `source`.
fn line_of(source: &str, offset: usize) -> usize {
    let end = offset.min(source.len());
    source.as_bytes()[..end]
        .iter()
        .filter(|byte| **byte == b'\n')
        .count()
        + 1
}

/// A path from the file: `~` means the home folder, and anything else must
/// be a full path. `None` for a relative path.
fn expand(raw: &str, home: &Path) -> Option<PathBuf> {
    if raw == "~" {
        return Some(home.to_path_buf());
    }
    if let Some(rest) = raw.strip_prefix("~/") {
        return Some(home.join(rest));
    }
    let path = PathBuf::from(raw);
    path.is_absolute().then_some(path)
}

/// Reads a time such as `"2s"`, `"10m"`, `"1h"`, or `"21d"`.
pub fn parse_time(text: &str) -> Option<Duration> {
    let unit_at = text.find(|c: char| !c.is_ascii_digit())?;
    let (number, unit) = text.split_at(unit_at);
    if number.is_empty() {
        return None;
    }
    let number: u64 = number.parse().ok()?;
    let seconds = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 60 * 60,
        "d" => 24 * 60 * 60,
        _ => return None,
    };
    number.checked_mul(seconds).map(Duration::from_secs)
}

/// What kind of value a key holds, and the rules it must follow.
enum Kind {
    /// Any text, such as a command. Empty is allowed.
    Text,
    /// Text naming a program. It may not be empty.
    Program,
    /// One of a few words.
    Choice(&'static [&'static str]),
    /// A whole number in a range, both ends included.
    Number {
        min: i64,
        max: i64,
    },
    /// A time with a unit, such as `"10m"`.
    Time,
    Bool,
    /// `true` or `false`, where `true` asks for something not built yet,
    /// so only `false` is allowed. The text says what is missing.
    FalseUntilBuilt(&'static str),
    /// A list of text.
    TextList,
    /// A path. `~` means the home folder. Empty is allowed when the key's
    /// default is empty.
    Path {
        empty: bool,
    },
    /// How strongly to notify: `loud`, `soft`, or `silent`.
    Level,
    /// A harness's account names.
    Accounts,
    /// Extra arguments for a harness. Ones that set a permission mode are
    /// refused.
    HarnessArgs(HarnessKind),
}

enum Default {
    Text(&'static str),
    Number(i64),
    Bool(bool),
    List(&'static [&'static str]),
}

impl Default {
    fn value(&self) -> Value {
        match self {
            Default::Text(text) => Value::Text(text.to_string()),
            Default::Number(number) => Value::Number(*number),
            Default::Bool(flag) => Value::Bool(*flag),
            Default::List(items) => Value::List(items.iter().map(|s| s.to_string()).collect()),
        }
    }
}

/// One key of the settings file.
struct Key {
    /// The dotted name, such as `limits.live_agents`.
    name: &'static str,
    kind: Kind,
    default: Default,
    /// Whether a repo table may set it. `[rex]`, `[notifications]`,
    /// `[ui]`, and `[paths] state_dir` may not.
    per_repo: bool,
}

const fn key(name: &'static str, kind: Kind, default: Default) -> Key {
    Key {
        name,
        kind,
        default,
        per_repo: true,
    }
}

const fn global(name: &'static str, kind: Kind, default: Default) -> Key {
    Key {
        name,
        kind,
        default,
        per_repo: false,
    }
}

const LEVELS: &[&str] = &["loud", "soft", "silent"];

/// Arguments that set a harness's permission mode. Kiki always sets the
/// mode itself, so `unchecked` cannot become a default through `args`
/// (`11-configuration.md#harnesses`). The flags come from
/// `docs/reference/book/13-architecture/harness-adapter.md#permission-settings`
/// and each harness's documentation.
const CLAUDE_CODE_MODE_ARGS: &[&str] = &[
    "--permission-mode",
    "--dangerously-skip-permissions",
    "--allow-dangerously-skip-permissions",
];
const CODEX_MODE_ARGS: &[&str] = &[
    "--approve-for-me",
    "--sandbox",
    "-s",
    "--ask-for-approval",
    "-a",
    "--full-auto",
    "--dangerously-bypass-approvals-and-sandbox",
    "--yolo",
];

/// In-place checks run in the thread's own workspace, only while its agent
/// is idle, and hold base updates back (`07-publishing.md#checks`). They
/// are not built yet, so `in_place = true` is refused rather than silently
/// run in a separate workspace (part of issue #48).
const IN_PLACE_NOT_BUILT: &str =
    "in-place checks are not built yet, so only false is allowed; checks run in their own workspace";

/// Every key, in the order of the configuration chapter.
const KEYS: &[Key] = &[
    key(
        "defaults.mode",
        Kind::Choice(&["autonomous", "guarded"]),
        Default::Text("autonomous"),
    ),
    key(
        "defaults.permissions",
        // `unchecked` is refused with its own message in `Key::check`.
        Kind::Choice(&["", "ask", "reviewed"]),
        Default::Text(""),
    ),
    key(
        "defaults.harness",
        Kind::Choice(&["claude-code", "codex"]),
        Default::Text("claude-code"),
    ),
    key(
        "limits.live_agents",
        Kind::Number { min: 0, max: 1000 },
        Default::Number(5),
    ),
    key("done.check", Kind::Text, Default::Text("")),
    key("done.check_timeout", Kind::Time, Default::Text("5m")),
    key(
        "done.ask_attempts",
        // Claude Code stops continuing a turn after 8 times (documented,
        // not yet tested).
        Kind::Number { min: 0, max: 7 },
        Default::Number(1),
    ),
    key("done.ask_timeout", Kind::Time, Default::Text("10m")),
    key("update.quiet_period", Kind::Time, Default::Text("2s")),
    key(
        "update.trunk",
        Kind::Choice(&["idle", "boundary"]),
        Default::Text("idle"),
    ),
    key(
        "deliver.attempts",
        Kind::Number { min: 1, max: 100 },
        Default::Number(3),
    ),
    key(
        "wake.attempts",
        Kind::Number { min: 1, max: 100 },
        Default::Number(3),
    ),
    key("wake.timeout", Kind::Time, Default::Text("60s")),
    key("wake.restart_after", Kind::Time, Default::Text("10m")),
    key("arrive.parent.checks", Kind::TextList, Default::List(&[])),
    key(
        "arrive.parent.approval",
        // In v1, `pr` works only for trunk (`11-configuration.md#gates`).
        Kind::Choice(&["none", "human"]),
        Default::Text("none"),
    ),
    key(
        "arrive.parent.check_attempts",
        Kind::Number { min: 1, max: 100 },
        Default::Number(2),
    ),
    key(
        "arrive.parent.check_timeout",
        Kind::Time,
        Default::Text("10m"),
    ),
    key("arrive.parent.setup", Kind::Text, Default::Text("")),
    key(
        "arrive.parent.in_place",
        Kind::FalseUntilBuilt(IN_PLACE_NOT_BUILT),
        Default::Bool(false),
    ),
    key("arrive.trunk.checks", Kind::TextList, Default::List(&[])),
    key(
        "arrive.trunk.approval",
        Kind::Choice(&["none", "human", "pr"]),
        Default::Text("none"),
    ),
    key(
        "arrive.trunk.check_attempts",
        Kind::Number { min: 1, max: 100 },
        Default::Number(2),
    ),
    key(
        "arrive.trunk.check_timeout",
        Kind::Time,
        Default::Text("10m"),
    ),
    key("arrive.trunk.setup", Kind::Text, Default::Text("")),
    key(
        "arrive.trunk.in_place",
        Kind::FalseUntilBuilt(IN_PLACE_NOT_BUILT),
        Default::Bool(false),
    ),
    key("cleanup.after_landing", Kind::Time, Default::Text("1h")),
    key("cleanup.stale_after", Kind::Time, Default::Text("21d")),
    key(
        "cleanup.trash_days",
        Kind::Number { min: 1, max: 3650 },
        Default::Number(7),
    ),
    key("github.prs", Kind::Bool, Default::Bool(false)),
    key("github.lookup", Kind::Bool, Default::Bool(true)),
    key(
        "harness.claude-code.bin",
        Kind::Program,
        Default::Text("claude"),
    ),
    key(
        "harness.claude-code.args",
        Kind::HarnessArgs(HarnessKind::ClaudeCode),
        Default::List(&[]),
    ),
    key(
        "harness.claude-code.accounts",
        Kind::Accounts,
        Default::List(&["default"]),
    ),
    key("harness.codex.bin", Kind::Program, Default::Text("codex")),
    key(
        "harness.codex.args",
        Kind::HarnessArgs(HarnessKind::Codex),
        Default::List(&[]),
    ),
    key(
        "harness.codex.accounts",
        Kind::Accounts,
        Default::List(&["default"]),
    ),
    key(
        "accounts.handoff",
        Kind::Choice(&["auto", "offer"]),
        Default::Text("auto"),
    ),
    key("accounts.limited_for", Kind::Time, Default::Text("5h")),
    global("rex.bin", Kind::Program, Default::Text("rex")),
    global(
        "rex.app",
        Kind::Path { empty: false },
        Default::Text("/Applications/Rex.app"),
    ),
    global(
        "notifications.provider",
        Kind::Choice(&["macos", "command", "off"]),
        Default::Text("macos"),
    ),
    global("notifications.command", Kind::TextList, Default::List(&[])),
    global(
        "notifications.agent_blocked",
        Kind::Level,
        Default::Text("loud"),
    ),
    global(
        "notifications.agent_crashed",
        Kind::Level,
        Default::Text("loud"),
    ),
    global(
        "notifications.conflicted",
        Kind::Level,
        Default::Text("loud"),
    ),
    global("notifications.recovery", Kind::Level, Default::Text("loud")),
    global("notifications.diverged", Kind::Level, Default::Text("loud")),
    global(
        "notifications.gate_failed",
        Kind::Level,
        Default::Text("loud"),
    ),
    global(
        "notifications.approval_wanted",
        Kind::Level,
        Default::Text("loud"),
    ),
    global(
        "notifications.delivery_failed",
        Kind::Level,
        Default::Text("loud"),
    ),
    global(
        "notifications.trash_disk_low",
        Kind::Level,
        Default::Text("loud"),
    ),
    global(
        "notifications.trash_late_edit",
        Kind::Level,
        Default::Text("loud"),
    ),
    global(
        "notifications.operation_stuck",
        Kind::Level,
        Default::Text("loud"),
    ),
    global(
        "notifications.rex_server_bad",
        Kind::Level,
        Default::Text("loud"),
    ),
    global(
        "notifications.rex_restarted",
        Kind::Level,
        Default::Text("loud"),
    ),
    global(
        "notifications.usage_limit",
        Kind::Level,
        Default::Text("loud"),
    ),
    global("notifications.landed", Kind::Level, Default::Text("soft")),
    global(
        "notifications.children_stopped",
        Kind::Level,
        Default::Text("soft"),
    ),
    global(
        "notifications.handed_off",
        Kind::Level,
        Default::Text("soft"),
    ),
    global(
        "paths.state_dir",
        Kind::Path { empty: false },
        Default::Text("~/.local/share/kiki"),
    ),
    key(
        "paths.workspaces_root",
        Kind::Path { empty: true },
        Default::Text(""),
    ),
    key(
        "paths.trash_dir",
        Kind::Path { empty: true },
        Default::Text(""),
    ),
    global(
        "ui.theme",
        Kind::Choice(&["soft-dark", "soft-light", "high-contrast"]),
        Default::Text("soft-dark"),
    ),
];

/// The dotted name of every key, in the chapter's order.
pub fn key_names() -> impl Iterator<Item = &'static str> {
    KEYS.iter().map(|key| key.name)
}

impl Key {
    /// Checks a value from the file. The error finishes a sentence that
    /// starts with the key's name.
    fn check(&self, value: &DeValue<'_>, home: &Path) -> Result<Value, String> {
        let found = kind_name(value);
        let text = || {
            value
                .as_str()
                .map(str::to_string)
                .ok_or_else(|| format!("must be text in quotes, not {found}"))
        };
        match &self.kind {
            Kind::Text => text().map(Value::Text),
            Kind::Program => {
                let text = text()?;
                if text.trim().is_empty() {
                    return Err("must name a program, not be empty".to_string());
                }
                Ok(Value::Text(text))
            }
            Kind::Choice(choices) => {
                let text = text()?;
                if self.name == "defaults.permissions" && text == "unchecked" {
                    return Err("cannot be \"unchecked\". Name it for one thread instead, with kk new --permissions unchecked".to_string());
                }
                if choices.contains(&text.as_str()) {
                    Ok(Value::Text(text))
                } else {
                    Err(format!("must be {}, not {}", one_of(choices), quote(&text)))
                }
            }
            Kind::Level => {
                let text = text()?;
                if LEVELS.contains(&text.as_str()) {
                    Ok(Value::Text(text))
                } else {
                    Err(format!("must be {}, not {}", one_of(LEVELS), quote(&text)))
                }
            }
            Kind::Number { min, max } => {
                let number = value
                    .as_integer()
                    .ok_or_else(|| format!("must be a whole number, not {found}"))?;
                let number = i64::from_str_radix(number.as_str(), number.radix())
                    .map_err(|_| "is too large".to_string())?;
                if number < *min || number > *max {
                    return Err(format!("must be from {min} to {max}, not {number}"));
                }
                Ok(Value::Number(number))
            }
            Kind::Time => {
                let text = text().map_err(|_| {
                    format!("must be a time in quotes with a unit, such as \"10m\", not {found}")
                })?;
                if parse_time(&text).is_none() {
                    return Err(format!(
                        "must be a whole number and a unit (s, m, h, or d), such as \"10m\", not {}",
                        quote(&text)
                    ));
                }
                Ok(Value::Text(text))
            }
            Kind::Bool => value
                .as_bool()
                .map(Value::Bool)
                .ok_or_else(|| format!("must be true or false, not {found}")),
            Kind::FalseUntilBuilt(why) => match value.as_bool() {
                Some(false) => Ok(Value::Bool(false)),
                Some(true) => Err(why.to_string()),
                None => Err(format!("must be true or false, not {found}")),
            },
            Kind::TextList => text_list(value).map(Value::List),
            Kind::Path { empty } => {
                let text = text()?;
                if text.is_empty() && *empty {
                    return Ok(Value::Text(text));
                }
                if expand(&text, home).is_none() {
                    return Err(format!(
                        "must be a full path, or one that starts with ~, not {}",
                        quote(&text)
                    ));
                }
                Ok(Value::Text(text))
            }
            Kind::Accounts => {
                let names = text_list(value)?;
                if names.is_empty() {
                    return Err("must list at least one account, such as [\"default\"]".to_string());
                }
                for name in &names {
                    let fine = !name.is_empty()
                        && name
                            .bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
                    if !fine {
                        return Err(format!(
                            "may hold only lowercase letters, digits, and -, so {} is not a name",
                            quote(name)
                        ));
                    }
                }
                Ok(Value::List(names))
            }
            Kind::HarnessArgs(harness) => {
                let args = text_list(value)?;
                let refused = match harness {
                    HarnessKind::ClaudeCode => CLAUDE_CODE_MODE_ARGS,
                    HarnessKind::Codex => CODEX_MODE_ARGS,
                };
                for arg in &args {
                    let flag = arg.split('=').next().unwrap_or(arg);
                    if refused.contains(&flag) {
                        return Err(format!(
                            "may not set a permission mode, so {} is refused. Kiki sets the mode for each thread",
                            quote(arg)
                        ));
                    }
                }
                Ok(Value::List(args))
            }
        }
    }
}

fn text_list(value: &DeValue<'_>) -> Result<Vec<String>, String> {
    let items = value
        .as_array()
        .ok_or_else(|| format!("must be a list of text, not {}", kind_name(value)))?;
    items
        .iter()
        .map(|item| {
            item.get_ref().as_str().map(str::to_string).ok_or_else(|| {
                format!(
                    "must be a list of text, but it holds {}",
                    kind_name(item.get_ref())
                )
            })
        })
        .collect()
}

/// `"a"`, `"a" or "b"`, or `"a", "b", or "c"`.
fn one_of(choices: &[&str]) -> String {
    let quoted: Vec<String> = choices.iter().map(|choice| quote(choice)).collect();
    match quoted.as_slice() {
        [one] => one.clone(),
        [first, second] => format!("{first} or {second}"),
        [rest @ .., last] => format!("{}, or {last}", rest.join(", ")),
        [] => String::new(),
    }
}

fn kind_name(value: &DeValue<'_>) -> &'static str {
    match value {
        DeValue::String(_) => "text",
        DeValue::Integer(_) => "a number",
        DeValue::Float(_) => "a decimal number",
        DeValue::Boolean(_) => "true or false",
        DeValue::Datetime(_) => "a date",
        DeValue::Array(_) => "a list",
        DeValue::Table(_) => "a table",
    }
}

/// Every setting, with its final value for one place.
#[derive(Debug, Clone)]
pub struct Settings {
    pub defaults: Defaults,
    pub limits: Limits,
    pub done: Done,
    pub update: Update,
    pub deliver: Deliver,
    pub wake: Wake,
    /// `[arrive.parent]`: the gate before a fold.
    pub arrive_parent: Gate,
    /// `[arrive.trunk]`: the gate before landing.
    pub arrive_trunk: Gate,
    pub cleanup: Cleanup,
    pub github: GitHubSettings,
    /// `[harness.claude-code]`.
    pub claude_code: HarnessSettings,
    /// `[harness.codex]`.
    pub codex: HarnessSettings,
    pub accounts: AccountSettings,
    pub rex: RexSettings,
    pub notifications: Notifications,
    pub paths: Paths,
    pub ui: Ui,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Autonomous,
    Guarded,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Autonomous => "autonomous",
            Mode::Guarded => "guarded",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Defaults {
    pub mode: Mode,
    /// `None` means "pick by mode": see [`Defaults::permissions_for`].
    pub permissions: Option<Permissions>,
    pub harness: HarnessKind,
}

impl Defaults {
    /// The permission setting of a new root thread in `mode`. With no
    /// default set, an autonomous thread starts `reviewed` and a guarded
    /// one starts `ask`.
    pub fn permissions_for(&self, mode: Mode) -> Permissions {
        self.permissions.unwrap_or(match mode {
            Mode::Autonomous => Permissions::Reviewed,
            Mode::Guarded => Permissions::Ask,
        })
    }
}

#[derive(Debug, Clone)]
pub struct Limits {
    /// The agent cap: how many agents may be live in one repo.
    pub live_agents: u32,
}

#[derive(Debug, Clone)]
pub struct Done {
    /// The command `kk done` runs first. Empty means none.
    pub check: String,
    pub check_timeout: Duration,
    pub ask_attempts: u32,
    pub ask_timeout: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrunkUpdates {
    /// Only while the agent is idle.
    Idle,
    /// Also between tool batches.
    Boundary,
}

#[derive(Debug, Clone)]
pub struct Update {
    pub quiet_period: Duration,
    pub trunk: TrunkUpdates,
}

#[derive(Debug, Clone)]
pub struct Deliver {
    pub attempts: u32,
}

#[derive(Debug, Clone)]
pub struct Wake {
    pub attempts: u32,
    pub timeout: Duration,
    pub restart_after: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Approval {
    None,
    Human,
    Pr,
}

#[derive(Debug, Clone)]
pub struct Gate {
    pub checks: Vec<String>,
    pub approval: Approval,
    pub check_attempts: u32,
    pub check_timeout: Duration,
    /// Run before the checks. Empty means none.
    pub setup: String,
    pub in_place: bool,
}

#[derive(Debug, Clone)]
pub struct Cleanup {
    pub after_landing: Duration,
    pub stale_after: Duration,
    pub trash_days: u32,
}

#[derive(Debug, Clone)]
pub struct GitHubSettings {
    pub prs: bool,
    pub lookup: bool,
}

#[derive(Debug, Clone)]
pub struct HarnessSettings {
    /// A name on `PATH`, or a full path.
    pub bin: String,
    pub args: Vec<String>,
    pub accounts: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handoff {
    Auto,
    Offer,
}

#[derive(Debug, Clone)]
pub struct AccountSettings {
    pub handoff: Handoff,
    pub limited_for: Duration,
}

#[derive(Debug, Clone)]
pub struct RexSettings {
    pub bin: String,
    pub app: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    MacOs,
    Command,
    Off,
}

/// How strongly to notify about one kind of attention event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Loud,
    Soft,
    Silent,
}

impl Level {
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Loud => "loud",
            Level::Soft => "soft",
            Level::Silent => "silent",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Notifications {
    pub provider: Provider,
    /// Program and arguments, used when the provider is `command`.
    pub command: Vec<String>,
    /// The level of each attention event, by its name, such as `landed`.
    pub levels: BTreeMap<String, Level>,
}

impl Notifications {
    /// The level for an attention event. An event with no key is `loud`,
    /// so a new kind is never hidden by mistake.
    pub fn level(&self, kind: &str) -> Level {
        self.levels.get(kind).copied().unwrap_or(Level::Loud)
    }
}

#[derive(Debug, Clone)]
pub struct Paths {
    pub state_dir: PathBuf,
    /// `None` means next to the repo.
    pub workspaces_root: Option<PathBuf>,
    /// Where cleanup puts folders: `trash` inside the state folder unless
    /// the file names one.
    pub trash_dir: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    SoftDark,
    SoftLight,
    HighContrast,
}

#[derive(Debug, Clone)]
pub struct Ui {
    pub theme: Theme,
}

impl Settings {
    /// Builds the settings from checked values. `get` returns the value
    /// for a key name; every value has passed [`Key::check`], so the
    /// fallbacks below are never used.
    fn build<'v>(get: &dyn Fn(&str) -> &'v Value, home: &Path) -> Settings {
        let text = |name: &str| get(name).text().to_string();
        let count = |name: &str| u32::try_from(get(name).number()).unwrap_or(0);
        let time = |name: &str| parse_time(get(name).text()).unwrap_or_default();
        let flag = |name: &str| get(name).flag();
        let list = |name: &str| get(name).list();
        let path = |name: &str| {
            let raw = get(name).text();
            if raw.is_empty() {
                None
            } else {
                expand(raw, home)
            }
        };
        let gate = |table: &str| Gate {
            checks: list(&format!("{table}.checks")),
            approval: match get(&format!("{table}.approval")).text() {
                "human" => Approval::Human,
                "pr" => Approval::Pr,
                _ => Approval::None,
            },
            check_attempts: count(&format!("{table}.check_attempts")),
            check_timeout: time(&format!("{table}.check_timeout")),
            setup: text(&format!("{table}.setup")),
            in_place: flag(&format!("{table}.in_place")),
        };
        let harness = |table: &str| HarnessSettings {
            bin: text(&format!("{table}.bin")),
            args: list(&format!("{table}.args")),
            accounts: list(&format!("{table}.accounts")),
        };
        let state_dir = path("paths.state_dir").unwrap_or_else(|| home.join(".local/share/kiki"));
        let levels = KEYS
            .iter()
            .filter_map(|key| {
                let kind = key.name.strip_prefix("notifications.")?;
                matches!(key.kind, Kind::Level).then_some(kind)
            })
            .map(|kind| {
                let level = match get(&format!("notifications.{kind}")).text() {
                    "soft" => Level::Soft,
                    "silent" => Level::Silent,
                    _ => Level::Loud,
                };
                (kind.to_string(), level)
            })
            .collect();
        Settings {
            defaults: Defaults {
                mode: match get("defaults.mode").text() {
                    "guarded" => Mode::Guarded,
                    _ => Mode::Autonomous,
                },
                permissions: match get("defaults.permissions").text() {
                    "" => None,
                    other => Permissions::parse(other),
                },
                harness: HarnessKind::parse(get("defaults.harness").text())
                    .unwrap_or(HarnessKind::ClaudeCode),
            },
            limits: Limits {
                live_agents: count("limits.live_agents"),
            },
            done: Done {
                check: text("done.check"),
                check_timeout: time("done.check_timeout"),
                ask_attempts: count("done.ask_attempts"),
                ask_timeout: time("done.ask_timeout"),
            },
            update: Update {
                quiet_period: time("update.quiet_period"),
                trunk: match get("update.trunk").text() {
                    "boundary" => TrunkUpdates::Boundary,
                    _ => TrunkUpdates::Idle,
                },
            },
            deliver: Deliver {
                attempts: count("deliver.attempts"),
            },
            wake: Wake {
                attempts: count("wake.attempts"),
                timeout: time("wake.timeout"),
                restart_after: time("wake.restart_after"),
            },
            arrive_parent: gate("arrive.parent"),
            arrive_trunk: gate("arrive.trunk"),
            cleanup: Cleanup {
                after_landing: time("cleanup.after_landing"),
                stale_after: time("cleanup.stale_after"),
                trash_days: count("cleanup.trash_days"),
            },
            github: GitHubSettings {
                prs: flag("github.prs"),
                lookup: flag("github.lookup"),
            },
            claude_code: harness("harness.claude-code"),
            codex: harness("harness.codex"),
            accounts: AccountSettings {
                handoff: match get("accounts.handoff").text() {
                    "offer" => Handoff::Offer,
                    _ => Handoff::Auto,
                },
                limited_for: time("accounts.limited_for"),
            },
            rex: RexSettings {
                bin: text("rex.bin"),
                app: path("rex.app").unwrap_or_else(|| PathBuf::from("/Applications/Rex.app")),
            },
            notifications: Notifications {
                provider: match get("notifications.provider").text() {
                    "command" => Provider::Command,
                    "off" => Provider::Off,
                    _ => Provider::MacOs,
                },
                command: list("notifications.command"),
                levels,
            },
            paths: Paths {
                trash_dir: path("paths.trash_dir").unwrap_or_else(|| state_dir.join("trash")),
                workspaces_root: path("paths.workspaces_root"),
                state_dir,
            },
            ui: Ui {
                theme: match get("ui.theme").text() {
                    "soft-light" => Theme::SoftLight,
                    "high-contrast" => Theme::HighContrast,
                    _ => Theme::SoftDark,
                },
            },
        }
    }
}
