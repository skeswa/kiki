//! Waiting until threads reach a state: `kk wait`. See
//! `docs/reference/book/09-commands.md#kk-wait`.
//!
//! A script could ask `kk status` again and again. `kk wait` does that
//! asking for it, and ends with one answer: every thread got there (exit
//! 0), one never can (exit 1), or time ran out (exit 6).
//!
//! It looks at the database often, because hooks and other commands write
//! there the moment something changes, such as a turn that ends. Now and
//! then it also catches up, for what only catch-up notices, such as an
//! agent whose process died. Time limits use kiki's clock, so a test moves
//! a fake clock instead of sleeping
//! (`docs/reference/book/14-testing.md#speed-rules`).

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension};

use super::view::{self, View};
use super::which;
use crate::caller::{self, Caller};
use crate::catchup::{self, Repo, Scope};
use crate::config::{self, Settings};
use crate::failure::Failure;
use crate::operations::Context;
use crate::store::Store;

/// One word that `--for` accepts (`docs/reference/book/03-threads.md#states`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Word {
    /// An agent display state: `idle`, `working`, `finished`, `blocked`,
    /// or `stopped`.
    Agent(&'static str),
    /// A lifecycle state other than `arrived`, such as `proposed`.
    Lifecycle(&'static str),
    /// A condition other than `blocked`, such as `conflicted`.
    Condition(&'static str),
    /// `arrived`: folded or landed, even if closed since.
    Arrived,
    /// `folded` or `landed`: arrived in that way.
    ArrivedHow(&'static str),
    /// `ready`: `proposed`, and every gate passed. It only waits to arrive.
    Ready,
}

const AGENT_WORDS: &[&str] = &["idle", "working", "finished", "blocked", "stopped"];
const LIFECYCLE_WORDS: &[&str] = &[
    "creating", "active", "proposed", "closing", "closed", "failed",
];
const CONDITION_WORDS: &[&str] = &[
    "unfinished",
    "behind",
    "updating",
    "conflicted",
    "diverged",
    "recovery",
    "stale",
];

impl Word {
    /// Reads a `--for` word. Anything else is a typing mistake, code 2.
    pub fn parse(text: &str) -> Result<Word, Failure> {
        let find = |list: &[&'static str]| list.iter().copied().find(|word| *word == text);
        if let Some(word) = find(AGENT_WORDS) {
            return Ok(Word::Agent(word));
        }
        if let Some(word) = find(LIFECYCLE_WORDS) {
            return Ok(Word::Lifecycle(word));
        }
        if let Some(word) = find(CONDITION_WORDS) {
            return Ok(Word::Condition(word));
        }
        match text {
            "arrived" => Ok(Word::Arrived),
            "folded" => Ok(Word::ArrivedHow("folded")),
            "landed" => Ok(Word::ArrivedHow("landed")),
            "ready" => Ok(Word::Ready),
            _ => Err(Failure::new(
                2,
                "bad_state",
                format!(
                    "kk wait cannot wait for {text:?}; use a word from kk status, such as finished, blocked, conflicted, proposed, ready, or arrived"
                ),
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Word::Agent(word)
            | Word::Lifecycle(word)
            | Word::Condition(word)
            | Word::ArrivedHow(word) => word,
            Word::Arrived => "arrived",
            Word::Ready => "ready",
        }
    }

    /// Whether this word needs the thread to fold, or to be closed, which
    /// may fold it first.
    fn needs_a_fold(self) -> bool {
        matches!(
            self,
            Word::Arrived | Word::ArrivedHow("folded") | Word::Lifecycle("closed")
        )
    }
}

/// What `kk wait` was asked for.
#[derive(Debug, Clone, Default)]
pub struct Request {
    /// Names or ids. Empty means the current thread, unless `children`.
    pub threads: Vec<String>,
    /// Wait for the current thread's children instead.
    pub children: bool,
    /// The `--for` word.
    pub state: Option<String>,
    /// The `--timeout` text, such as `90s`.
    pub timeout: Option<String>,
}

/// How a wait ended, short of an error.
#[derive(Debug)]
pub struct Waited {
    /// Every thread got there. `false` means time ran out.
    pub reached: bool,
    /// The words waited for. A thread needs any one of them.
    pub waited_for: Vec<Word>,
    /// The threads, as they stood at the end.
    pub views: Vec<View>,
}

/// Where one thread stands against the words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reach {
    Yes,
    NotYet,
    /// It can no longer get there, as when its creation failed.
    Never,
}

/// The words `--children` waits for when no `--for` is given: the
/// agent's turn has ended one way or another.
const CHILDREN_DEFAULT: [Word; 3] = [
    Word::Agent("finished"),
    Word::Agent("blocked"),
    Word::Agent("stopped"),
];

/// How often `kk wait` reads the database again with the system clock.
/// With a test clock it reads as often as the clock asks.
const POLL: Duration = Duration::from_millis(100);

/// How often, by the real clock, `kk wait` also catches up. Hooks and
/// commands write their news to the database at once, so this covers only
/// what catch-up alone notices, such as a crashed agent.
const CATCH_UP_EVERY: Duration = Duration::from_millis(500);

/// Waits as `kk wait` does.
pub fn wait(
    cx: &Context<'_>,
    store: &mut Store,
    cwd: &Path,
    request: &Request,
) -> Result<Waited, Failure> {
    let waited_for = match (&request.state, request.children) {
        (Some(word), _) => vec![Word::parse(word)?],
        (None, true) => CHILDREN_DEFAULT.to_vec(),
        (None, false) => {
            return Err(Failure::new(
                2,
                "no_state",
                "kk wait needs --for <state>, such as --for finished",
            ));
        }
    };
    let limit = match &request.timeout {
        Some(text) => Some(config::parse_time(text).ok_or_else(|| {
            Failure::new(
                2,
                "bad_timeout",
                format!("--timeout must be a whole number and a unit (s, m, or h), such as 10m, not {text:?}"),
            )
        })?),
        None => None,
    };
    let ids = targets(store, cwd, request)?;
    let mut look = Look::default();
    let views = look.views(cx, store.reader(), &ids)?;
    refuse_own_moment(store.reader(), &views, &waited_for)?;

    let deadline = limit.map(|limit| cx.now().saturating_add(limit.as_millis() as i64));
    let clock = &cx.outside.clock;
    let pause = clock.recheck_every().unwrap_or(POLL).min(POLL);
    let mut caught_up = Instant::now();
    let mut told = false;
    let mut views = views;
    let ended = loop {
        match judge(store.reader(), &views, &waited_for)? {
            Reach::Yes => break true,
            Reach::Never => {
                if told {
                    clock.waiting("kk_wait", None);
                }
                return Err(never(store.reader(), &views, &waited_for)?);
            }
            Reach::NotYet => {}
        }
        if deadline.is_some_and(|deadline| cx.now() >= deadline) {
            break false;
        }
        // Tell a test clock what this waits for, so the test moves time
        // only once the wait has begun. With no limit it waits for ever.
        if !told {
            clock.waiting("kk_wait", Some(deadline.unwrap_or(i64::MAX)));
            told = true;
        }
        std::thread::sleep(pause);
        if caught_up.elapsed() >= CATCH_UP_EVERY {
            catchup::catch_up_only(
                cx,
                store,
                &Scope::Command {
                    cwd: cwd.to_path_buf(),
                },
            )?;
            // The threads waited for move toward arriving: their checks
            // start, and for the owner a ready one folds when its parent is
            // idle (`docs/reference/book/07-publishing.md#proposed-work`).
            // An agent may wait for any thread, but only the owner or the
            // parent's agent may fold one, so an agent's wait only starts
            // the checks of threads in its reach. Folds and cleanups are
            // left to the watcher and the parent's hooks.
            match crate::caller::current().agent_thread().map(str::to_string) {
                None => {
                    let _ = crate::arrive::drive_threads(cx, store, &ids);
                }
                Some(agent) => {
                    for id in &ids {
                        if crate::caller::in_reach(store.reader(), &agent, id).unwrap_or(false) {
                            let _ = crate::arrive::start_checks(cx, store, id);
                        }
                    }
                }
            }
            caught_up = Instant::now();
        }
        views = look.views(cx, store.reader(), &ids)?;
    };
    if told {
        clock.waiting("kk_wait", None);
    }
    Ok(Waited {
        reached: ended,
        waited_for,
        views,
    })
}

/// The threads to wait for, by id, in the order given.
fn targets(store: &Store, cwd: &Path, request: &Request) -> Result<Vec<String>, Failure> {
    if request.children {
        if !request.threads.is_empty() {
            return Err(Failure::new(
                2,
                "usage",
                "kk wait takes either threads or --children, not both",
            ));
        }
        let parent = which::one(store, None, cwd, "kk wait --children")?;
        // Children made later are not waited for: the answer is about the
        // children there were when the wait began.
        let mut statement = store
            .reader()
            .prepare(
                "SELECT thread_id FROM threads WHERE parent_id = ?1 AND lifecycle <> 'closed'
                 ORDER BY created_at, thread_id",
            )
            .map_err(db("list a thread's children"))?;
        return statement
            .query_map([&parent], |row| row.get(0))
            .map_err(db("list a thread's children"))?
            .collect::<Result<_, _>>()
            .map_err(db("list a thread's children"));
    }
    if request.threads.is_empty() {
        return Ok(vec![which::one(store, None, cwd, "kk wait")?]);
    }
    let mut ids = Vec::new();
    for word in &request.threads {
        let id = which::one(store, Some(word), cwd, "kk wait")?;
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    Ok(ids)
}

/// An agent may not wait for a fold into its own thread. The fold happens
/// at that agent's safe moment, and a tool call that waits holds that
/// moment off, so it would wait for itself
/// (`docs/reference/book/04-authority.md#what-an-agent-may-do`).
fn refuse_own_moment(conn: &Connection, views: &[View], words: &[Word]) -> Result<(), Failure> {
    let Caller::Agent { thread_id: own } = caller::current() else {
        return Ok(());
    };
    if !words.iter().any(|word| word.needs_a_fold()) {
        return Ok(());
    }
    for view in views {
        if reach(conn, view, words)? == Reach::Yes {
            continue;
        }
        let target = fold_target(conn, view)?;
        if target.as_deref() == Some(own.as_str()) {
            let name = view.name();
            return Err(Failure::new(
                4,
                "own_safe_moment",
                format!(
                    "{name} folds into this agent's own thread at its next safe moment, which this wait would hold off; wait for ready, then run kk sync"
                ),
            )
            .with_next(format!("kk wait {name} --for ready"))
            .with_next("kk sync"));
        }
    }
    Ok(())
}

/// The thread that `view` would fold into: its open arrival's target, or
/// else its parent.
fn fold_target(conn: &Connection, view: &View) -> Result<Option<String>, Failure> {
    let open: Option<Option<String>> = conn
        .query_row(
            "SELECT target_id FROM arrivals WHERE thread_id = ?1
               AND state IN ('wanted','checking','waiting_approval','ready','moving')",
            [&view.row.thread_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(db("read a thread's arrival"))?;
    Ok(match open {
        Some(target) => target,
        None => view.row.parent_id.clone(),
    })
}

/// Where all the threads stand together: `Yes` only if each is there,
/// and `Never` if any one can no longer get there.
fn judge(conn: &Connection, views: &[View], words: &[Word]) -> Result<Reach, Failure> {
    let mut all = Reach::Yes;
    for view in views {
        match reach(conn, view, words)? {
            Reach::Never => return Ok(Reach::Never),
            Reach::NotYet => all = Reach::NotYet,
            Reach::Yes => {}
        }
    }
    Ok(all)
}

/// Where one thread stands: there if any word holds, and never if none
/// can.
fn reach(conn: &Connection, view: &View, words: &[Word]) -> Result<Reach, Failure> {
    let mut best = Reach::Never;
    for word in words {
        match reach_one(conn, view, *word)? {
            Reach::Yes => return Ok(Reach::Yes),
            Reach::NotYet => best = Reach::NotYet,
            Reach::Never => {}
        }
    }
    Ok(best)
}

fn reach_one(conn: &Connection, view: &View, word: Word) -> Result<Reach, Failure> {
    let row = &view.row;
    let arrived = row.lifecycle == "arrived"
        || (row.arrived_how.is_some() && matches!(row.lifecycle.as_str(), "closing" | "closed"));
    let there = match word {
        // A message from `kk prompt` that waits means a new turn is on its
        // way, so the agent is not done yet.
        Word::Agent("finished") => {
            view.agent.display == "finished" && !crate::note::message_waiting(conn, &row.thread_id)?
        }
        // A thread whose checks failed `check_attempts` times is blocked
        // too, while its agent may show `finished` (`07-publishing.md#checks`).
        Word::Agent("blocked") => view.agent.display == "blocked" || view.has("blocked"),
        Word::Agent(word) => view.agent.display == word,
        Word::Lifecycle(word) => row.lifecycle == word,
        Word::Condition(word) => view.has(word),
        Word::Arrived => arrived,
        Word::ArrivedHow(how) => arrived && row.arrived_how.as_deref() == Some(how),
        // A thread that arrived has passed `ready` already.
        Word::Ready => arrived || (row.lifecycle == "proposed" && arrival_ready(conn, view)?),
    };
    if there {
        return Ok(Reach::Yes);
    }
    // A failed or closed thread stays so, unless someone repairs or
    // reopens it on purpose. The wait does not hope for that.
    if matches!(row.lifecycle.as_str(), "failed" | "closed") {
        return Ok(Reach::Never);
    }
    if word == Word::Ready && gates_gave_up(conn, view)? {
        return Ok(Reach::Never);
    }
    Ok(Reach::NotYet)
}

/// Whether the thread's open arrival has passed every gate.
fn arrival_ready(conn: &Connection, view: &View) -> Result<bool, Failure> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM arrivals WHERE thread_id = ?1 AND state = 'ready')",
        [&view.row.thread_id],
        |row| row.get(0),
    )
    .map_err(db("read a thread's arrival"))
}

/// Whether the gates failed for the last time. Either the newest try to
/// arrive was given back, or it waits after `check_attempts` failures,
/// when kiki stops proposing (`docs/reference/book/07-publishing.md#checks`).
fn gates_gave_up(conn: &Connection, view: &View) -> Result<bool, Failure> {
    let newest: Option<(String, Option<String>, i64)> = conn
        .query_row(
            "SELECT state, target_id, check_tries FROM arrivals WHERE thread_id = ?1
             ORDER BY created_at DESC, rowid DESC LIMIT 1",
            [&view.row.thread_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(db("read a thread's arrival"))?;
    let Some((state, target, tries)) = newest else {
        return Ok(false);
    };
    Ok(match state.as_str() {
        "returned" => true,
        "wanted" => tries >= i64::from(check_attempts(conn, &view.row.repo_id, target.is_some())),
        _ => false,
    })
}

/// `check_attempts` of the gate in the way: `[arrive.parent]` for a fold,
/// `[arrive.trunk]` for a landing. A file that cannot be read gives the
/// documented default of 2.
fn check_attempts(conn: &Connection, repo_id: &str, into_parent: bool) -> u32 {
    let root = catchup::repos_with(conn)
        .ok()
        .and_then(|repos| repos.into_iter().find(|repo| repo.repo_id == repo_id))
        .map(|repo| repo.root_path);
    config::Config::read()
        .map(|config| {
            let settings = config.settings(root.as_deref());
            if into_parent {
                settings.arrive_parent.check_attempts
            } else {
                settings.arrive_trunk.check_attempts
            }
        })
        .unwrap_or(2)
}

/// The error for a thread that can no longer get there: code 1, naming
/// it and where it stands.
fn never(conn: &Connection, views: &[View], words: &[Word]) -> Result<Failure, Failure> {
    for view in views {
        if reach(conn, view, words)? == Reach::Never {
            let (_, state) = view::state_glyph(view);
            let wanted: Vec<&str> = words.iter().map(|word| word.as_str()).collect();
            return Ok(Failure::failed(
                "unreachable",
                format!(
                    "{} is {state} and can no longer become {}",
                    view.name(),
                    wanted.join(" or ")
                ),
            )
            .with_next(format!("kk status {}", view.name())));
        }
    }
    Ok(Failure::failed(
        "unreachable",
        "a thread can no longer get there",
    ))
}

/// Works out views again and again without asking jj each time. A thread's
/// chain only changes with a new jj operation, so the chains are read
/// again only when catch-up has seen one.
#[derive(Default)]
struct Look {
    repos: HashMap<String, (Repo, Settings)>,
    /// For each repo, the operation the chains were read at, and them.
    chains: HashMap<String, (Option<String>, crate::chain::Chains)>,
}

impl Look {
    fn views(
        &mut self,
        cx: &Context<'_>,
        conn: &Connection,
        ids: &[String],
    ) -> Result<Vec<View>, Failure> {
        // One read transaction, so every view comes from one moment. A
        // `Stop` hook writes the turn and the last message together; read
        // apart, the turn could be new and the message old.
        let snapshot = conn.unchecked_transaction().map_err(db("begin a read"))?;
        let conn: &Connection = &snapshot;
        let mut views = Vec::new();
        for id in ids {
            let row = view::row(conn, id)?
                .ok_or_else(|| Failure::new(2, "no_thread", format!("there is no thread {id}")))?;
            if !self.repos.contains_key(&row.repo_id) {
                let repo = catchup::repos_with(conn)?
                    .into_iter()
                    .find(|repo| repo.repo_id == row.repo_id)
                    .ok_or_else(|| {
                        Failure::new(2, "no_repo", "the thread's repo is not registered")
                    })?;
                let settings = config::Config::load()?.settings(Some(&repo.root_path));
                self.repos.insert(row.repo_id.clone(), (repo, settings));
            }
            let (repo, settings) = &self.repos[&row.repo_id];
            let op = catchup::seen_with(conn, &repo.repo_id)
                .ok()
                .and_then(|seen| seen.op_heads.first().cloned());
            let fresh = self
                .chains
                .get(&repo.repo_id)
                .is_some_and(|(read_at, _)| *read_at == op);
            if !fresh {
                let chains = view::chains(cx, conn, &repo.root_path, &repo.repo_id);
                self.chains.insert(repo.repo_id.clone(), (op, chains));
            }
            let chain = self.chains[&repo.repo_id].1.get(id).cloned();
            views.push(view::view(cx, conn, settings, chain, row)?);
        }
        Ok(views)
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
