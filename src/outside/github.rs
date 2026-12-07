//! GitHub, through the `gh` program and the login it already has.
//!
//! Kiki asks GitHub two things: open a pull request, and find one by its
//! branch. Both are off unless you turn them on. See
//! `docs/reference/book/07-publishing.md#pull-requests`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;

use super::{OutsideError, ProgramCall, run_program};

/// A pull request, as `gh` reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequest {
    pub number: u64,
    pub url: String,
    /// `OPEN`, `CLOSED`, or `MERGED`.
    pub state: String,
    /// The branch it comes from.
    pub head_ref: String,
    /// The exact commit at the head of that branch.
    pub head_oid: Option<String>,
    /// The commit that merged it, once it is merged.
    pub merge_commit: Option<String>,
}

/// A way to reach GitHub.
pub trait GitHub: Send + Sync {
    /// Finds the newest pull request from `head`, in any state.
    fn find_pr(&self, repo_dir: &Path, head: &str) -> Result<Option<PullRequest>, OutsideError>;

    /// Opens a pull request from `head` into `base`.
    fn create_pr(
        &self,
        repo_dir: &Path,
        head: &str,
        base: &str,
        title: &str,
        body: &str,
    ) -> Result<PullRequest, OutsideError>;
}

/// How long one `gh` call may take before kiki gives up on it.
const GH_LIMIT: Duration = Duration::from_secs(30);

/// The fields kiki asks `gh pr list` for.
const PR_FIELDS: &str = "number,url,state,headRefName,headRefOid,mergeCommit";

/// The `gh` program.
pub struct GhCli {
    program: PathBuf,
}

impl GhCli {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        GhCli {
            program: program.into(),
        }
    }

    fn gh(&self, repo_dir: &Path, args: &[&str]) -> Result<String, OutsideError> {
        let call = ProgramCall::new(&self.program)
            .args(args.iter().copied())
            .cwd(repo_dir)
            // `gh` must never stop to ask a question.
            .env("GH_PROMPT_DISABLED", "1")
            .env("NO_COLOR", "1");
        Ok(run_program(&call, None, Some(GH_LIMIT))?
            .check("gh")?
            .stdout_text())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GhPullRequest {
    number: u64,
    url: String,
    state: String,
    head_ref_name: String,
    #[serde(default)]
    head_ref_oid: Option<String>,
    #[serde(default)]
    merge_commit: Option<GhCommit>,
}

#[derive(Deserialize)]
struct GhCommit {
    oid: String,
}

impl GitHub for GhCli {
    fn find_pr(&self, repo_dir: &Path, head: &str) -> Result<Option<PullRequest>, OutsideError> {
        let text = self.gh(
            repo_dir,
            &[
                "pr", "list", "--head", head, "--state", "all", "--json", PR_FIELDS, "--limit",
                "20",
            ],
        )?;
        let found: Vec<GhPullRequest> =
            serde_json::from_str(&text).map_err(|error| OutsideError::Unreadable {
                program: "gh".to_string(),
                detail: error.to_string(),
            })?;
        Ok(found
            .into_iter()
            .max_by_key(|pr| pr.number)
            .map(|pr| PullRequest {
                number: pr.number,
                url: pr.url,
                state: pr.state,
                head_ref: pr.head_ref_name,
                head_oid: pr.head_ref_oid,
                merge_commit: pr.merge_commit.map(|commit| commit.oid),
            }))
    }

    fn create_pr(
        &self,
        repo_dir: &Path,
        head: &str,
        base: &str,
        title: &str,
        body: &str,
    ) -> Result<PullRequest, OutsideError> {
        self.gh(
            repo_dir,
            &[
                "pr", "create", "--head", head, "--base", base, "--title", title, "--body", body,
            ],
        )?;
        // `gh pr create` prints only a link. Ask again for the details.
        self.find_pr(repo_dir, head)?
            .ok_or_else(|| OutsideError::Unreadable {
                program: "gh".to_string(),
                detail: format!("gh opened a pull request from {head}, but cannot find it"),
            })
    }
}
