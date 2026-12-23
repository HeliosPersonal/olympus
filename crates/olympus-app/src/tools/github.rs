//! Port of GitHub: its API and the remote branches.

use std::{collections::BTreeMap, fmt, path::Path};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_domain::tools::{CheckRun, Permissions, PrState, Review};

/// Why GitHub did not do something. Holds no text of an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum GithubError {
    #[error("GitHub did not accept the credential")]
    Unauthorized,
    #[error("GitHub forbids the request")]
    Forbidden,
    #[error("GitHub does not have the resource")]
    NotFound,
    #[error("GitHub refused the content of the request")]
    Validation,
    #[error("GitHub rejected the request with status {0}")]
    Rejected(u16),
    #[error("GitHub rate limit")]
    RateLimited,
    #[error("GitHub failed with status {0}")]
    Server(u16),
    #[error("GitHub did not answer in time")]
    Timeout,
    #[error("the connection to GitHub failed")]
    Transport,
    #[error("the answer of GitHub is not readable")]
    Unreadable,
    #[error("the repository is not one of the configured ones")]
    RepositoryNotAllowed,
    #[error("GitHub issued a broader token than asked")]
    TokenTooBroad,
    #[error("the target is not an olympus branch or commit")]
    InvalidTarget,
    #[error("the App token request could not be signed")]
    SigningFailed,
}

impl GithubError {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Unauthorized => "unauthorized",
            Self::Forbidden => "forbidden",
            Self::NotFound => "not_found",
            Self::Validation => "validation",
            Self::Rejected(_) => "rejected",
            Self::RateLimited => "rate_limited",
            Self::Server(_) => "server",
            Self::Timeout => "timeout",
            Self::Transport => "transport",
            Self::Unreadable => "unreadable",
            Self::RepositoryNotAllowed => "repository_not_allowed",
            Self::TokenTooBroad => "token_too_broad",
            Self::InvalidTarget => "invalid_target",
            Self::SigningFailed => "signing_failed",
        }
    }

    /// Whether nothing was applied.
    pub fn is_definite(&self) -> bool {
        !matches!(
            self,
            Self::RateLimited
                | Self::Server(_)
                | Self::Timeout
                | Self::Transport
                | Self::Unreadable
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum WriteError {
    /// The token failed.
    #[error("nothing was sent: {0}")]
    NotSent(GithubError),
    /// A definite answer to the write.
    #[error("the write was refused: {0}")]
    Refused(GithubError),
    #[error("the outcome of the write is unknown: {0}")]
    Unknown(GithubError),
}

/// An installation token of one repository.
pub struct InstallationToken {
    value: String,
    repository: String,
}

impl InstallationToken {
    pub fn new(value: String, repository: String) -> Self {
        Self { value, repository }
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn repository(&self) -> &str {
        &self.repository
    }
}

impl fmt::Debug for InstallationToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("InstallationToken(..)")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewPullRequest<'a> {
    pub head: &'a str,
    pub base: &'a str,
    pub title: &'a str,
    pub body: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequestPatch<'a> {
    pub title: Option<&'a str>,
    pub body: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequestInfo {
    pub number: i32,
    pub url: String,
    pub head_ref: String,
    pub base_ref: String,
    pub head_sha: String,
    pub title: String,
    pub body: String,
    pub state: PrState,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowRunInfo {
    pub run_id: u64,
    pub display_title: String,
    pub head_sha: String,
    pub status: String,
    /// How a completed run ended.
    pub conclusion: Option<String>,
}

/// Every call after the token uses the repository of its token.
#[async_trait]
pub trait GithubApi: Send + Sync {
    async fn installation_token(
        &self,
        repository: &str,
        permissions: &Permissions,
    ) -> Result<InstallationToken, GithubError>;

    async fn branch_head(
        &self,
        token: &InstallationToken,
        branch: &str,
    ) -> Result<Option<String>, GithubError>;

    async fn create_pull_request(
        &self,
        token: &InstallationToken,
        new: &NewPullRequest<'_>,
    ) -> Result<PullRequestInfo, GithubError>;

    async fn update_pull_request(
        &self,
        token: &InstallationToken,
        number: i32,
        patch: &PullRequestPatch<'_>,
    ) -> Result<PullRequestInfo, GithubError>;

    async fn pull_request(
        &self,
        token: &InstallationToken,
        number: i32,
    ) -> Result<PullRequestInfo, GithubError>;

    /// The newest pull request of the branch in any state.
    async fn find_pull_request(
        &self,
        token: &InstallationToken,
        head: &str,
    ) -> Result<Option<PullRequestInfo>, GithubError>;

    async fn check_runs(
        &self,
        token: &InstallationToken,
        head_sha: &str,
    ) -> Result<Vec<CheckRun>, GithubError>;

    async fn reviews(
        &self,
        token: &InstallationToken,
        number: i32,
    ) -> Result<Vec<Review>, GithubError>;

    /// Returns the run id when GitHub gives it.
    async fn dispatch_workflow(
        &self,
        token: &InstallationToken,
        workflow: &str,
        git_ref: &str,
        inputs: &BTreeMap<String, String>,
    ) -> Result<Option<u64>, GithubError>;

    async fn workflow_runs(
        &self,
        token: &InstallationToken,
        head_sha: &str,
    ) -> Result<Vec<WorkflowRunInfo>, GithubError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchPush<'a> {
    pub mirror_dir: &'a Path,
    pub branch: &'a str,
    pub head_sha: &'a str,
}

/// Fast-forward pushes from a mirror. There is no forced push.
#[async_trait]
pub trait RemoteBranches: Send + Sync {
    async fn push(
        &self,
        token: &InstallationToken,
        push: &BranchPush<'_>,
    ) -> Result<(), GithubError>;
}
