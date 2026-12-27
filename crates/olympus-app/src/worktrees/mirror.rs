//! The Olympus-owned mirror of each project repository.

use std::{path::PathBuf, sync::Arc};

use async_trait::async_trait;
use olympus_domain::ids::ProjectId;

use super::ports::RoleBranches;
use crate::{execution::AdapterError, tools::InstallationToken};

/// The head of the default branch of a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirrorHead {
    pub branch: String,
    pub sha: String,
}

#[derive(Debug, thiserror::Error)]
pub enum MirrorError {
    #[error("invalid project slug")]
    InvalidSlug,
    #[error("invalid remote URL")]
    InvalidRemote,
    #[error("{} is not a bare repository", .0.display())]
    NotBareRepository(PathBuf),
    #[error("the remote has no default branch with a commit")]
    NoDefaultBranch,
    #[error("git did not finish in time")]
    Timeout,
    #[error("git failed: {0}")]
    Git(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Ledger(AdapterError),
}

#[async_trait]
pub trait RepositoryMirror: Send + Sync {
    /// Creates or updates the mirror of a project from its remote.
    async fn fetch(&self, slug: &str, remote_url: &str) -> Result<MirrorHead, MirrorError>;

    /// Reads the mirror only. `None` when the mirror does not exist.
    async fn default_head(&self, slug: &str) -> Result<Option<MirrorHead>, MirrorError>;

    /// Reads a head only when a completed fetch bound it to this repository.
    async fn default_head_for_repository(
        &self,
        _slug: &str,
        _repository: &str,
    ) -> Result<Option<MirrorHead>, MirrorError> {
        Ok(None)
    }
}

/// Updates the mirror of a project from its hosted repository with an installation token.
#[async_trait]
pub trait HostedMirror: Send + Sync {
    async fn refresh(&self, slug: &str, token: &InstallationToken) -> Result<(), MirrorError>;
}

/// The projects whose mirror is kept up to date.
#[async_trait]
pub trait MirrorProjects: Send + Sync {
    /// The slugs of the projects that have a repository.
    async fn slugs(&self) -> Result<Vec<String>, AdapterError>;

    /// Locks the mirror of a project against other refreshes. `None` when its repository
    /// cannot be read.
    async fn lock(&self, slug: &str) -> Result<Option<Box<dyn MirrorLock>>, AdapterError>;
}

/// Holds the lock until [`MirrorLock::release`] or drop.
#[async_trait]
pub trait MirrorLock: Send {
    fn repository(&self) -> &str;
    async fn release(self: Box<Self>) -> Result<(), AdapterError>;
}

#[async_trait]
pub trait SourceRevisionResolver: Send + Sync {
    async fn resolve(&self, project: ProjectId) -> Result<Option<String>, MirrorError>;
}

/// Resolves the source revision of a project from its mirror, without a network call.
pub struct MirrorSourceRevision {
    roles: Arc<dyn RoleBranches>,
    mirror: Arc<dyn RepositoryMirror>,
}

impl MirrorSourceRevision {
    pub fn new(roles: Arc<dyn RoleBranches>, mirror: Arc<dyn RepositoryMirror>) -> Self {
        Self { roles, mirror }
    }
}

#[async_trait]
impl SourceRevisionResolver for MirrorSourceRevision {
    async fn resolve(&self, project: ProjectId) -> Result<Option<String>, MirrorError> {
        let slug = self
            .roles
            .project_slug(project)
            .await
            .map_err(|error| MirrorError::Ledger(Box::new(error)))?;
        let Some(slug) = slug else { return Ok(None) };
        let repository = self
            .roles
            .project_repository(project)
            .await
            .map_err(|error| MirrorError::Ledger(Box::new(error)))?;
        let Some(repository) = repository else {
            return Ok(None);
        };
        Ok(self
            .mirror
            .default_head_for_repository(&slug, &repository)
            .await?
            .map(|head| head.sha))
    }
}
