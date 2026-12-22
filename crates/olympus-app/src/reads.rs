//! Port of the portal read models.

use async_trait::async_trait;
use olympus_domain::ids::{ProjectId, RunId, TaskId};
use serde_json::Value;

/// Projects a caller may list.
#[derive(Debug, Clone)]
pub enum ProjectScope {
    All,
    Only(Vec<ProjectId>),
}

/// Failure of a storage read or of a single-statement write. The message is the adapter error's own.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct ReadError(Box<dyn std::error::Error + Send + Sync>);

impl ReadError {
    pub fn new<E: std::error::Error + Send + Sync + 'static>(source: E) -> Self {
        Self(Box::new(source))
    }
}

/// Read models of the portal. The values are the JSON objects the queries build.
#[async_trait]
pub trait PortalReads: Send + Sync {
    async fn projects(&self, visible: ProjectScope) -> Result<Vec<Value>, ReadError>;
    async fn project_exists(&self, project: ProjectId) -> Result<bool, ReadError>;
    async fn tasks(&self, project: ProjectId) -> Result<Vec<Value>, ReadError>;
    async fn task(&self, project: ProjectId, task: TaskId) -> Result<Option<Value>, ReadError>;
    async fn run(&self, project: ProjectId, run: RunId) -> Result<Option<Value>, ReadError>;
    async fn steps(&self, project: ProjectId, run: RunId) -> Result<Vec<Value>, ReadError>;
    async fn attempts(&self, project: ProjectId, run: RunId) -> Result<Vec<Value>, ReadError>;
}
