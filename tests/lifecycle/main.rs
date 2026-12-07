//! End-to-end tests of the end and the return of a thread: `kk close`,
//! cleanup and the trash, `kk trash`, `kk reopen`, `kk restart`, and
//! `kk repair`. The rows are in the "Cleanup and reopening" table of
//! `docs/reference/book/14-testing.md`, and the crash tests follow its
//! "Crash tests" section.
//!
//! Each test runs the real `kk` with the fake Rex server, the scripted
//! harness, the fake clock, and real jj in a scratch repo. They are one
//! test program, so that the runner runs all of them in parallel.

#[path = "../support/mod.rs"]
mod support;

mod close;
mod crash;
mod reopen;
mod repair;
mod restart;
mod trash;

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;
use support::{Home, Run};

/// How long a test waits for something that should happen at once.
pub const SOON: Duration = Duration::from_secs(10);

/// A registered repo `app` in a fresh home, where jj ignores `.env` and
/// `target/`, as a real project's `.gitignore` would.
pub struct World {
    pub home: Home,
    pub repo: PathBuf,
    pub repo_id: String,
}

pub fn world() -> World {
    let home = Home::new();
    let repo = home.repo("app");
    let repo_id = home.register(&repo);
    let exclude = repo.join(".git/info/exclude");
    std::fs::create_dir_all(exclude.parent().unwrap()).unwrap();
    std::fs::write(&exclude, ".env\ntarget/\n").unwrap();
    World {
        repo: std::fs::canonicalize(repo).unwrap(),
        home,
        repo_id,
    }
}

impl World {
    /// Runs `kk` in the repo.
    pub fn kk(&self, args: &[&str]) -> Run {
        self.home.kk_in(&self.repo, args)
    }

    /// `kk new <slug>`, with its agent idle once it returns.
    pub fn new_thread(&self, slug: &str) -> Value {
        let run = self.kk(&["new", slug, "--json"]);
        run.expect_ok();
        run.json()
    }

    /// Where `kk new <slug>` puts the workspace: next to the repo.
    pub fn folder(&self, slug: &str) -> PathBuf {
        std::fs::canonicalize(self.home.path())
            .unwrap()
            .join(format!("app-kiki-{slug}"))
    }

    /// The thread's row.
    pub fn thread(&self, slug: &str) -> Value {
        self.home
            .rows(&format!(
                "SELECT * FROM threads WHERE slug = '{slug}' ORDER BY created_at DESC"
            ))
            .into_iter()
            .next()
            .unwrap_or_else(|| panic!("no thread {slug}"))
    }

    pub fn id(&self, slug: &str) -> String {
        self.thread(slug)["thread_id"].as_str().unwrap().to_string()
    }

    /// Writes a file in a thread's folder.
    pub fn write(&self, slug: &str, path: &str, text: &str) {
        let path = self.folder(slug).join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// Writes a file and finishes it as a described revision, as
    /// `kk done` will. Returns the finished commit.
    pub fn finish_revision(&self, slug: &str, path: &str, text: &str) -> String {
        self.write(slug, path, text);
        let folder = self.folder(slug);
        self.home.jj(&folder, &["commit", "-m", "Add a change"]);
        self.home
            .jj(
                &folder,
                &["log", "--no-graph", "-r", "@-", "-T", "commit_id"],
            )
            .trim()
            .to_string()
    }

    /// The names of jj's workspaces.
    pub fn workspaces(&self) -> Vec<String> {
        self.home
            .jj(
                &self.repo,
                &[
                    "--ignore-working-copy",
                    "workspace",
                    "list",
                    "-T",
                    r#"name ++ "\n""#,
                ],
            )
            .lines()
            .map(str::to_string)
            .collect()
    }

    /// Local bookmarks, as `name commit` lines.
    pub fn bookmarks(&self) -> String {
        self.home.jj(
            &self.repo,
            &[
                "--ignore-working-copy",
                "bookmark",
                "list",
                "-T",
                r#"if(!remote, name ++ " " ++ if(normal_target, normal_target.commit_id(), "") ++ "\n")"#,
            ],
        )
    }

    /// Whether jj still has a commit.
    pub fn commit_exists(&self, commit: &str) -> bool {
        !self
            .home
            .jj(
                &self.repo,
                &[
                    "--ignore-working-copy",
                    "log",
                    "--no-graph",
                    "-r",
                    &format!("present({commit})"),
                    "-T",
                    "commit_id",
                ],
            )
            .is_empty()
    }

    /// The `trash` rows, oldest first.
    pub fn trash(&self) -> Vec<Value> {
        self.home.rows("SELECT * FROM trash ORDER BY created_at")
    }

    /// Events of one kind, oldest first.
    pub fn events_of(&self, kind: &str) -> Vec<Value> {
        self.home
            .events()
            .into_iter()
            .filter(|event| event["kind"] == kind)
            .collect()
    }

    /// The live harness runs of a thread.
    pub fn live_sessions(&self, slug: &str) -> Vec<Value> {
        self.home.rows(&format!(
            "SELECT * FROM sessions WHERE thread_id = '{}'
             AND state IN ('planned','claimed','running') ORDER BY attempt",
            self.id(slug)
        ))
    }

    /// Requests to the fake Rex server with this method.
    pub fn rex_calls(&self, method: &str) -> usize {
        self.home
            .rex_requests()
            .iter()
            .filter(|request| request["method"] == method)
            .count()
    }
}

/// An event's `detail`, which the database keeps as JSON text.
pub fn detail(event: &Value) -> Value {
    serde_json::from_str(event["detail"].as_str().unwrap()).unwrap()
}

/// The file's bytes, or panics.
pub fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}
