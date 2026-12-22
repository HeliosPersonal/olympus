//! Read-only access to the repository of a run.

use async_trait::async_trait;
use olympus_domain::workflow::context_pack::PathFact;

#[derive(Debug, thiserror::Error)]
pub enum RepoError {
    #[error("repository i/o: {0}")]
    Io(#[from] std::io::Error),
    #[error("git: {0}")]
    Git(String),
}

/// Facts about a pinned revision. The port has no way to write.
#[async_trait]
pub trait RepoReader: Send + Sync {
    async fn has_commit(&self, rev: &str) -> Result<bool, RepoError>;
    async fn path_fact(&self, rev: &str, path: &str) -> Result<PathFact, RepoError>;
}
