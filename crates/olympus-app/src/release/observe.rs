//! Ports of the observation that follows a confirmed rollout.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_domain::ids::{ProjectId, RunId};
pub use olympus_domain::release::observe::{ObservationStatus, SampleKind};
use serde::Serialize;
use serde_json::Value;
use uuid::Uuid;

use crate::reads::ReadError;

/// The target and time range a source reads.
#[derive(Debug, Clone)]
pub struct SourceQuery {
    pub namespace: String,
    pub deployment: String,
    pub since: DateTime<Utc>,
    pub until: DateTime<Utc>,
}

/// One signal value as the source reports it, before correlation.
#[derive(Debug, Clone)]
pub struct RawSample {
    pub kind: SampleKind,
    pub observed_at: DateTime<Utc>,
    pub value: f64,
    pub namespace: String,
    pub deployment: String,
    /// `<pod>/<container>` for restarts, else empty.
    pub series: String,
    /// Restarts only.
    pub image_digest: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum SourceError {
    #[error("the signal source is unavailable: {0}")]
    Unavailable(String),
    #[error("the signal source answered badly: {0}")]
    BadResponse(String),
}

#[async_trait]
pub trait ObservationSource: Send + Sync {
    async fn fetch(&self, query: &SourceQuery) -> Result<Vec<RawSample>, SourceError>;
}

#[derive(Debug, Clone)]
pub struct OpenObservation {
    pub id: Uuid,
    pub namespace: String,
    pub deployment: String,
    pub window_start: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct IngestReport {
    pub stored: u32,
    pub duplicates: u32,
    pub uncorrelated: u32,
}

/// Distinct observation times per kind.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct SampleCounts {
    pub generation: i64,
    pub restarts: i64,
    pub error_ratio: i64,
}

#[derive(Debug, Serialize)]
pub struct ObservationView {
    pub id: Uuid,
    pub status: String,
    pub status_reason: Option<String>,
    pub generation: i64,
    pub image_digest: String,
    pub rollout_completed_at: DateTime<Utc>,
    pub window_start: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub started_at: DateTime<Utc>,
    pub closed_at: Option<DateTime<Utc>>,
    pub samples: SampleCounts,
    pub newest_sample_at: Option<DateTime<Utc>>,
    pub finding_id: Option<Uuid>,
    pub incident_task_id: Option<Uuid>,
}

#[async_trait]
pub trait ReleaseObservations: Send + Sync {
    /// The observations still observing, oldest first.
    async fn open(&self) -> Result<Vec<OpenObservation>, ReadError>;
    /// Stores the samples that belong to the observation. A closed or unknown id stores nothing.
    async fn ingest(&self, id: Uuid, samples: Vec<RawSample>) -> Result<IngestReport, ReadError>;
    /// Classifies the window and closes it when it is decided.
    async fn evaluate(&self, id: Uuid, source_failed: bool)
    -> Result<ObservationStatus, ReadError>;
    /// The newest observation of a run. The outer `None` means the project has no such run.
    async fn run_observation(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Option<Option<ObservationView>>, ReadError>;
    /// The incidents of the project with their target, run and incident task, newest first, at
    /// most 200. Holds no sample and no finding detail besides the signal names.
    async fn incidents(&self, project: ProjectId) -> Result<Vec<Value>, ReadError>;
    /// Creates the rollback runs that are due and returns their number. Deploys nothing.
    async fn prepare_rollbacks(&self) -> Result<u32, ReadError>;
}
