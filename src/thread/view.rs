//! How a thread stands, worked out from its rows and its chain in jj, and
//! the one JSON shape every command prints for a thread.
//!
//! The words come from `docs/reference/book/03-threads.md#states`: a
//! lifecycle state, any number of conditions, and an agent display state.
//! The shape is in `docs/reference/book/09-commands.md#output-for-scripts`.
//!
//! Most conditions are worked out each time from other rows, so they can
//! never disagree with them (`docs/reference/book/13-architecture/schema.md#threads`).
//! Reading changes nothing: jj is read at one exact operation, and no
//! folder is saved.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, Row as SqlRow};
use serde_json::{Value, json};

use crate::chain::{self, Chain};
use crate::config::Settings;
use crate::failure::Failure;
use crate::operations::Context;
use crate::outside::clock::utc_text;

/// One `threads` row, with the columns the commands show.
#[derive(Debug, Clone)]
pub struct Row {
    pub thread_id: String,
    pub repo_id: String,
    pub slug: String,
    pub lifecycle: String,
    pub arrived_how: Option<String>,
    pub parent_id: Option<String>,
    pub created_by: Option<String>,
    pub mode: String,
    pub permissions: String,
    pub harness: String,
    pub account: String,
    pub pinned: bool,
    pub workspace_name: String,
    pub workspace: PathBuf,
    pub bookmark: Option<String>,
    pub synced_base: String,
    pub tip_commit: Option<String>,
    pub unfinished: i64,
    pub unsaved: Vec<String>,
    pub conflicted: bool,
    pub diverged: Option<String>,
    pub rex_session: Option<String>,
    pub result: Value,
    pub touched_at: i64,
    pub created_at: i64,
}

const COLUMNS: &str = "thread_id, repo_id, slug, lifecycle, arrived_how, parent_id, created_by,
    mode, permissions, harness, account, pinned, workspace_name, workspace_path, bookmark,
    synced_base, tip_commit, unfinished, unsaved, conflicted, diverged, rex_session, result,
    touched_at, created_at";

fn from_sql(row: &SqlRow<'_>) -> rusqlite::Result<Row> {
    Ok(Row {
        thread_id: row.get(0)?,
        repo_id: row.get(1)?,
        slug: row.get(2)?,
        lifecycle: row.get(3)?,
        arrived_how: row.get(4)?,
        parent_id: row.get(5)?,
        created_by: row.get(6)?,
        mode: row.get(7)?,
        permissions: row.get(8)?,
        harness: row.get(9)?,
        account: row.get(10)?,
        pinned: row.get::<_, i64>(11)? == 1,
        workspace_name: row.get(12)?,
        workspace: PathBuf::from(row.get::<_, String>(13)?),
        bookmark: row.get(14)?,
        synced_base: row.get(15)?,
        tip_commit: row.get(16)?,
        unfinished: row.get(17)?,
        unsaved: serde_json::from_str(&row.get::<_, String>(18)?).unwrap_or_default(),
        conflicted: row.get::<_, i64>(19)? == 1,
        diverged: row.get(20)?,
        rex_session: row.get(21)?,
        result: row
            .get::<_, Option<String>>(22)?
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or(Value::Null),
        touched_at: row.get(23)?,
        created_at: row.get(24)?,
    })
}

/// One thread's row, by id.
pub fn row(conn: &Connection, thread_id: &str) -> Result<Option<Row>, Failure> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM threads WHERE thread_id = ?1"),
        [thread_id],
        from_sql,
    )
    .optional()
    .map_err(db("read a thread"))
}

/// The threads of one repo, oldest first. Closed threads only if
/// `with_closed`.
pub fn rows(conn: &Connection, repo_id: &str, with_closed: bool) -> Result<Vec<Row>, Failure> {
    let mut statement = conn
        .prepare(&format!(
            "SELECT {COLUMNS} FROM threads
             WHERE repo_id = ?1 AND (?2 OR lifecycle <> 'closed')
             ORDER BY created_at, thread_id"
        ))
        .map_err(db("list threads"))?;
    statement
        .query_map(rusqlite::params![repo_id, with_closed], from_sql)
        .map_err(db("list threads"))?
        .collect::<Result<_, _>>()
        .map_err(db("list threads"))
}

/// What the agent is doing, from the thread's newest run.
#[derive(Debug, Clone)]
pub struct Agent {
    /// `idle`, `working`, `finished`, `blocked`, or `stopped`.
    pub display: &'static str,
    /// When its newest run last ran a hook.
    pub last_hook_at: Option<i64>,
    /// Whether a run is planned or live.
    pub live: bool,
    /// Whether a usage limit ended its newest turn.
    pub limited: bool,
    /// Whether its newest turn ended with some other error, so the agent
    /// gave up and waits for a person. A live `blocked` agent with neither
    /// waits on a permission prompt.
    pub gave_up: bool,
    /// For a Codex run that never reported in within
    /// [`crate::thread::trust::REPORT_LIMIT_MS`]: the command that trusts
    /// its hooks again. Such an agent shows `blocked`.
    pub hooks_silent: Option<String>,
}

/// Reads the agent display state (`03-threads.md#agent-display`).
///
/// With a live run, its turn decides. A run with no turn reported yet is
/// `working`, because kiki cannot tell. With no live run, the thread is
/// `blocked` if its last run crashed, and otherwise `stopped`
/// (`docs/reference/book/13-architecture/schema.md#sessions`).
/// An SQL test, on a `sessions` row named `s`, for a run whose agent is in
/// a turn: a harness is being started, or the live agent has not ended its
/// turn. An agent that is idle, finished, or ended its turn `blocked` (it
/// gave up, or an error ended the turn) is not. One that waits on a
/// permission prompt still is.
pub const IN_A_TURN: &str = "(s.state IN ('planned','claimed')
    OR (s.state = 'running'
        AND NOT (COALESCE(s.turn, 'idle') IN ('idle','finished')
             OR (s.turn = 'blocked' AND s.last_hook IN ('Stop','StopFailure')))))";

/// Whether the thread's agent is in a turn, by [`IN_A_TURN`]. Work that
/// ends terminals, such as a cleanup, waits until it is not, so kiki never
/// cuts off a turn (`docs/reference/book/03-threads.md#closing-a-thread`).
pub fn in_a_turn(conn: &Connection, thread_id: &str) -> Result<bool, Failure> {
    conn.query_row(
        &format!("SELECT EXISTS (SELECT 1 FROM sessions s WHERE s.thread_id = ?1 AND {IN_A_TURN})"),
        [thread_id],
        |row| row.get(0),
    )
    .map_err(db("look for a turn"))
}

pub fn agent(conn: &Connection, thread_id: &str) -> Result<Agent, Failure> {
    agent_at(conn, thread_id, None)
}

/// [`agent`], and at time `now`, if given, also a Codex run that never
/// reported in (D-0035): a run still `claimed` [`REPORT_LIMIT_MS`] after
/// its claim shows `blocked`, because its hooks most likely lost their
/// trust. Its first hook clears it.
///
/// [`REPORT_LIMIT_MS`]: crate::thread::trust::REPORT_LIMIT_MS
pub fn agent_at(conn: &Connection, thread_id: &str, now: Option<i64>) -> Result<Agent, Failure> {
    /// A run's state, turn, end reason, last hook time, stop error, claim
    /// time, account, and the thread's harness.
    type Run = (
        String,
        Option<String>,
        Option<String>,
        Option<i64>,
        Option<String>,
        Option<i64>,
        String,
        String,
    );
    let newest: Option<Run> = conn
        .query_row(
            "SELECT s.state, s.turn, s.end_reason, s.last_hook_at, s.stop_error, s.claimed_at,
                    s.account, t.harness
             FROM sessions s JOIN threads t ON t.thread_id = s.thread_id
             WHERE s.thread_id = ?1 ORDER BY s.attempt DESC LIMIT 1",
            [thread_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                ))
            },
        )
        .optional()
        .map_err(db("read a thread's agent"))?;
    let Some((state, turn, end_reason, last_hook_at, stop_error, claimed_at, account, harness)) =
        newest
    else {
        return Ok(Agent {
            display: "stopped",
            last_hook_at: None,
            live: false,
            limited: false,
            gave_up: false,
            hooks_silent: None,
        });
    };
    let live = matches!(state.as_str(), "planned" | "claimed" | "running");
    let codex = crate::outside::harness::HarnessKind::parse(&harness)
        .filter(|kind| *kind == crate::outside::harness::HarnessKind::Codex);
    let hooks_silent = match (codex, now, claimed_at) {
        (Some(kind), Some(now), Some(claimed_at))
            if state == "claimed" && now - claimed_at >= crate::thread::trust::REPORT_LIMIT_MS =>
        {
            Some(crate::thread::trust::advice(kind, &account))
        }
        _ => None,
    };
    let display = if hooks_silent.is_some() {
        "blocked"
    } else if live {
        match turn.as_deref() {
            Some("idle") => "idle",
            Some("finished") => "finished",
            Some("blocked") => "blocked",
            _ => "working",
        }
    } else if end_reason.as_deref() == Some("crashed") {
        "blocked"
    } else {
        "stopped"
    };
    Ok(Agent {
        display,
        last_hook_at,
        live,
        limited: display == "blocked" && stop_error.as_deref() == Some("rate_limit"),
        gave_up: live
            && hooks_silent.is_none()
            && display == "blocked"
            && stop_error.is_some()
            && stop_error.as_deref() != Some("rate_limit"),
        hooks_silent,
    })
}

/// A thread with everything worked out.
#[derive(Debug, Clone)]
pub struct View {
    pub row: Row,
    pub agent: Agent,
    /// The parent thread's name, if it has one.
    pub parent_name: Option<String>,
    pub chain: Option<Chain>,
    pub conditions: Vec<&'static str>,
    pub outcome: Option<&'static str>,
    /// Kiki asked the agent to finish its work, and the agent may be doing
    /// so now. The thread does not show `unfinished` until the ask ends or
    /// `[done] ask_timeout` passes (`03-threads.md#finishing-work`).
    pub asking: bool,
    pub finished_tip: String,
    pub finished_revisions: usize,
    pub unfinished_files: usize,
    /// The update waiting or running, if any: `(state, to_commit)`.
    pub update: Option<(String, String)>,
}

impl View {
    pub fn name(&self) -> &str {
        &self.row.slug
    }

    /// The thread shape that every command prints.
    pub fn shape(&self) -> Value {
        let row = &self.row;
        json!({
            "thread_id": row.thread_id,
            "name": row.slug,
            "parent": row.parent_id,
            "created_by": row.created_by.clone().unwrap_or_else(|| "owner".to_string()),
            "lifecycle": row.lifecycle,
            "arrived_how": row.arrived_how,
            "conditions": self.conditions,
            "agent": self.agent.display,
            // Set when a Codex run never reported in: the command to run.
            "agent_try": self.agent.hooks_silent,
            "last_hook": self.agent.last_hook_at.map(utc_text),
            "outcome": self.outcome,
            "harness": row.harness,
            "account": row.account,
            "mode": row.mode,
            "permissions": row.permissions,
            "pinned": row.pinned,
            "workspace": row.workspace,
            "bookmark": row.bookmark,
            "finished_tip": self.finished_tip,
            "synced_base": row.synced_base,
            "finished_revisions": self.finished_revisions,
            "unfinished_files": self.unfinished_files,
            "unsaved_files": row.unsaved,
        })
    }

    pub fn has(&self, condition: &str) -> bool {
        self.conditions.contains(&condition)
    }
}

/// Reads the chains of a repo's threads at the jj operation that catch-up
/// last saw. With none seen yet, or if jj cannot be read, there are none,
/// and views fall back to the saved rows.
pub fn chains(cx: &Context<'_>, conn: &Connection, root: &Path, repo_id: &str) -> chain::Chains {
    let op = crate::catchup::seen_with(conn, repo_id)
        .ok()
        .and_then(|seen| seen.op_heads.first().cloned());
    op.and_then(|op| chain::read_repo(cx, conn, root, &op, repo_id).ok())
        .unwrap_or_default()
}

/// Works out one thread's view. `chain` is its chain, read by
/// [`chain::read_repo`] at the jj operation that catch-up last saw;
/// without one, the saved rows are used instead.
pub fn view(
    cx: &Context<'_>,
    conn: &Connection,
    settings: &Settings,
    chain: Option<Chain>,
    row: Row,
) -> Result<View, Failure> {
    let agent = agent_at(conn, &row.thread_id, Some(cx.now()))?;
    let parent_name = match &row.parent_id {
        Some(parent) => conn
            .query_row(
                "SELECT slug FROM threads WHERE thread_id = ?1",
                [parent],
                |found| found.get(0),
            )
            .optional()
            .map_err(db("read a parent"))?,
        None => None,
    };
    let has_workspace = !matches!(row.lifecycle.as_str(), "closed" | "failed" | "creating");
    let chain = chain.filter(|_| has_workspace);
    let update: Option<(String, String)> = conn
        .query_row(
            "SELECT state, to_commit FROM base_updates
             WHERE thread_id = ?1 AND state IN ('waiting','updating','recovery')
             ORDER BY created_at DESC LIMIT 1",
            [&row.thread_id],
            |found| Ok((found.get(0)?, found.get(1)?)),
        )
        .optional()
        .map_err(db("read a thread's updates"))?;

    // A diverged chain cannot be read safely, so its tip is the last one
    // that catch-up saved.
    let (finished_tip, finished_revisions, saved_unfinished) = match &chain {
        Some(chain) if chain.diverged.is_none() => (
            chain.tip.clone().unwrap_or_else(|| row.synced_base.clone()),
            chain.finished,
            chain.unfinished_files.len(),
        ),
        _ => (
            row.tip_commit
                .clone()
                .unwrap_or_else(|| row.synced_base.clone()),
            0,
            row.unfinished.max(0) as usize,
        ),
    };
    let unfinished_files = saved_unfinished + row.unsaved.len();

    let asking = agent.live
        && super::ask::asking(&row.result, cx.now(), settings.done.ask_timeout)
        && unfinished_files > 0;
    let mut conditions = Vec::new();
    if unfinished_files > 0 && !asking {
        conditions.push("unfinished");
    }
    match update.as_ref().map(|(state, _)| state.as_str()) {
        Some("waiting") => conditions.push("behind"),
        Some("updating") => conditions.push("updating"),
        _ => {}
    }
    let conflicted = row.conflicted || chain.as_ref().is_some_and(|chain| chain.conflicted);
    if conflicted {
        conditions.push("conflicted");
    }
    if row.diverged.is_some() || chain.as_ref().is_some_and(|chain| chain.diverged.is_some()) {
        conditions.push("diverged");
    }
    if update
        .as_ref()
        .is_some_and(|(state, _)| state == "recovery")
    {
        conditions.push("recovery");
    }
    // A thread whose checks failed `check_attempts` times is blocked too:
    // kiki stopped proposing it (`07-publishing.md#checks`).
    let gave_up: bool = conn
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM arrivals WHERE thread_id = ?1 AND state = 'wanted'
               AND check_tries > 0 AND EXISTS (SELECT 1 FROM events e
                 WHERE e.thread_id = ?1 AND e.kind = 'gate_failed'
                   AND json_extract(e.detail, '$.arrival_id') = arrivals.arrival_id
                   AND json_extract(e.detail, '$.attempts') = arrivals.check_tries))",
            [&row.thread_id],
            |found| found.get(0),
        )
        .map_err(db("read a thread's arrival"))?;
    if agent.display == "blocked" || gave_up {
        conditions.push("blocked");
    }
    // Stale: unlanded and untouched for `[cleanup] stale_after`. A hook
    // counts as a touch.
    let touched = row.touched_at.max(agent.last_hook_at.unwrap_or(0));
    let stale_after = settings.cleanup.stale_after.as_millis() as i64;
    if matches!(row.lifecycle.as_str(), "active" | "proposed") && cx.now() - touched > stale_after {
        conditions.push("stale");
    }

    // The `Stop` hook stores the outcome ([`super::ask::ended`]). Rows from
    // before it did fall back to what the thread shows now.
    let turn_ended = row.result.get("last_message").is_some();
    let stored = match row.result.get("outcome").and_then(Value::as_str) {
        Some("done") => Some("done"),
        Some("blocked") => Some("blocked"),
        Some("conflicted") => Some("conflicted"),
        _ => None,
    };
    let outcome = if agent.live && agent.display == "blocked" {
        Some("blocked")
    } else if stored.is_some() {
        stored
    } else if turn_ended && conflicted {
        Some("conflicted")
    } else if turn_ended {
        Some("done")
    } else {
        None
    };

    Ok(View {
        row,
        agent,
        parent_name,
        chain,
        conditions,
        outcome,
        asking,
        finished_tip,
        finished_revisions,
        unfinished_files,
        update,
    })
}

/// How many agents count toward the agent cap in one repo: every planned
/// or live run, except in threads that are `proposed` or `arrived`
/// (`docs/reference/book/04-authority.md#the-agent-cap`).
pub fn live_agents(conn: &Connection, repo_id: &str) -> Result<i64, Failure> {
    conn.query_row(
        "SELECT COUNT(*) FROM sessions s JOIN threads t ON t.thread_id = s.thread_id
         WHERE t.repo_id = ?1 AND s.state IN ('planned','claimed','running')
           AND t.lifecycle NOT IN ('proposed','arrived')",
        [repo_id],
        |row| row.get(0),
    )
    .map_err(db("count live agents"))
}

fn db(step: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |error| {
        Failure::failed(
            "database",
            format!("the state database failed to {step}: {error}"),
        )
    }
}

/// One row of the thread tree: a thread and where it sits.
///
/// The tree is shared by `kk ls` and the TUI, so both list threads in the
/// same order (`docs/reference/book/10-interface/spec.md#thread-tree`).
#[derive(Debug, Clone, Copy)]
pub struct TreeRow<'a> {
    pub view: &'a View,
    /// How deep it sits: 0 for a thread on trunk.
    pub depth: usize,
    /// Whether it is the last child of its parent.
    pub last: bool,
}

/// Lists threads as a tree: each child under its parent, and children of
/// one parent in the order they were made, so rows do not jump around.
///
/// `views` must be oldest first, as [`rows`] returns them. A thread whose
/// parent is not in `views`, such as the child of a hidden closed thread,
/// shows as if it were on trunk.
pub fn tree(views: &[View]) -> Vec<TreeRow<'_>> {
    // Each thread's parent, as a place in `views`.
    let parents: Vec<Option<usize>> = views
        .iter()
        .map(|view| {
            let parent = view.row.parent_id.as_deref()?;
            views.iter().position(|other| other.row.thread_id == parent)
        })
        .collect();
    let mut rows = Vec::new();
    fn walk<'a>(
        views: &'a [View],
        parents: &[Option<usize>],
        parent: Option<usize>,
        depth: usize,
        rows: &mut Vec<TreeRow<'a>>,
    ) {
        let children: Vec<usize> = (0..views.len())
            .filter(|&at| parents[at] == parent)
            .collect();
        for (place, &at) in children.iter().enumerate() {
            rows.push(TreeRow {
                view: &views[at],
                depth,
                last: place + 1 == children.len(),
            });
            walk(views, parents, Some(at), depth + 1, rows);
        }
    }
    walk(views, &parents, None, 0, &mut rows);
    rows
}

/// The lines drawn to the left of each row's name, such as `│  ├─ `.
///
/// `branch` goes before a child with a sibling below it and `end` before
/// the last child. `pipe` carries an ancestor's line down past its later
/// children, and `gap` stands where that line has ended. With
/// `under_trunk`, threads on trunk get a line too, as in the TUI, where
/// trunk is the first row. `kk ls` has no trunk row, so it leaves them bare.
pub fn tree_leads(
    rows: &[TreeRow<'_>],
    under_trunk: bool,
    [branch, end, pipe, gap]: [&str; 4],
) -> Vec<String> {
    // For each depth, whether the newest row seen at that depth was last.
    let mut last_at: Vec<bool> = Vec::new();
    let skip = usize::from(!under_trunk);
    rows.iter()
        .map(|row| {
            last_at.truncate(row.depth);
            let mut lead = String::new();
            for &ended in last_at.iter().skip(skip) {
                lead.push_str(if ended { gap } else { pipe });
            }
            if row.depth >= skip {
                lead.push_str(if row.last { end } else { branch });
            }
            last_at.push(row.last);
            lead
        })
        .collect()
}

/// The base column's glyph. `!` wins over `✗`, and `✗` over `↻`
/// (`docs/reference/book/10-interface/spec.md#glyphs`).
pub fn base_glyph(view: &View) -> &'static str {
    if view.has("diverged") || view.has("recovery") {
        "!"
    } else if view.has("conflicted") {
        "✗"
    } else if view.has("behind") || view.has("updating") {
        "↻"
    } else {
        "──"
    }
}

/// The agent column: a glyph and its word. A thread that is not `active`
/// shows its lifecycle instead of its agent.
///
/// No two states share a glyph unless the word tells them apart, so the
/// state can be read without color
/// (`docs/reference/book/02-invariants.md#state-is-readable-without-color`).
pub fn state_glyph(view: &View) -> (&'static str, &'static str) {
    match view.row.lifecycle.as_str() {
        "creating" => ("…", "creating"),
        "closing" => ("…", "closing"),
        "failed" => ("!", "failed"),
        "closed" => ("□", "closed"),
        "proposed" => ("⇡", "proposed"),
        "arrived" => (
            "⤓",
            if view.row.arrived_how.as_deref() == Some("landed") {
                "landed"
            } else {
                "folded"
            },
        ),
        _ => (agent_glyph(view.agent.display), view.agent.display),
    }
}

/// The glyph for an agent display state.
pub fn agent_glyph(display: &str) -> &'static str {
    match display {
        "idle" => "○",
        "working" => "●",
        "finished" => "✓",
        "blocked" => "◐",
        _ => "·",
    }
}
