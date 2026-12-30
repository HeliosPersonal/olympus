//! Port of the portal read models.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_domain::ids::{ProjectId, RunId};
use serde::Serialize;
use serde_json::Value;
use uuid::Uuid;

use crate::run_graph::RunSnapshot;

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

/// The role branches of a run and the commit pairs verified for it. Holds no path, finding,
/// check output or manifest.
#[derive(Debug, Serialize)]
pub struct DeliveryEvidence {
    pub run_id: RunId,
    /// Developer first, then QA.
    pub branches: Vec<BranchEvidence>,
    /// Newest first.
    pub verdicts: Vec<VerdictEvidence>,
}

#[derive(Debug, Serialize)]
pub struct BranchEvidence {
    pub role: String,
    pub branch: String,
    pub base_sha: String,
    /// `None` when the branch has no recorded head.
    pub head_sha: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct VerdictEvidence {
    pub id: Uuid,
    pub outcome: &'static str,
    pub brief_revision: i32,
    pub developer_sha: String,
    pub qa_sha: String,
    pub composed_tree_sha: String,
    /// `current` or `invalidated`, from the database alone.
    pub status: &'static str,
    /// Why it is invalidated. Empty when it is current.
    pub reasons: Vec<&'static str>,
    pub evidence_artifact_id: Uuid,
}

/// One page of a project's events, newest first. No event carries its payload.
#[derive(Debug)]
pub struct EventPage {
    pub events: Vec<Value>,
    /// The time of the oldest event of the page, when older ones remain.
    pub next_before: Option<DateTime<Utc>>,
}

/// Read models of the portal. The values are the JSON objects the queries build.
#[async_trait]
pub trait PortalReads: Send + Sync {
    async fn projects(&self, visible: ProjectScope) -> Result<Vec<Value>, ReadError>;
    async fn project_exists(&self, project: ProjectId) -> Result<bool, ReadError>;
    async fn run(&self, project: ProjectId, run: RunId) -> Result<Option<Value>, ReadError>;
    async fn steps(&self, project: ProjectId, run: RunId) -> Result<Vec<Value>, ReadError>;
    async fn attempts(&self, project: ProjectId, run: RunId) -> Result<Vec<Value>, ReadError>;
    /// `None` when the project has no such run.
    async fn delivery_evidence(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Option<DeliveryEvidence>, ReadError>;
    async fn run_snapshot(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Option<RunSnapshot>, ReadError>;
    /// The finished agent attempts of the project with their recorded usage, newest first, at
    /// most `limit`. A value nobody recorded is null.
    async fn usage(
        &self,
        project: ProjectId,
        since: Option<DateTime<Utc>>,
        limit: u32,
    ) -> Result<Vec<Value>, ReadError>;
    /// The execution history and the audit events of the project older than `before`: `limit`
    /// of them, and any others that share the time of the last one.
    async fn events(
        &self,
        project: ProjectId,
        before: Option<DateTime<Utc>>,
        limit: u32,
    ) -> Result<EventPage, ReadError>;
}
