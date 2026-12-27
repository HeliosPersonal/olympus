//! Ports of the agent runtime: the client, its workspace, its artifacts and its records.

use std::{collections::BTreeMap, path::Path, time::Duration};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_domain::{
    agent_contract::{
        AdapterFailure, AdapterOutcome, AgentsMd, ClientKind, ClientProbe, ProbeSource,
        TaskEnvelope,
    },
    ids::{AttemptId, ProjectId},
    redact::SecretRegistry,
    workflow::step_result::ArtifactRef,
};

use crate::{execution::AdapterError, workflow::repo::RepoError};

#[derive(Debug, thiserror::Error)]
pub enum ArtifactSinkError {
    #[error("invalid artifact: {0}")]
    Invalid(String),
    #[error("artifact transfer: {0}")]
    Adapter(AdapterError),
}

#[derive(Debug, thiserror::Error)]
pub enum WorkspaceError {
    #[error("path leaves the workspace: {0}")]
    Escape(String),
    #[error("no such file in the workspace: {0}")]
    Missing(String),
    #[error("file is over the size limit: {0}")]
    TooLarge(String),
    #[error("head is {actual}, not {expected}")]
    HeadMismatch { expected: String, actual: String },
    #[error("git: {0}")]
    Git(String),
    /// What the agent left behind must not be published.
    #[error("refused: {0}")]
    Rejected(String),
    #[error("workspace i/o: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, thiserror::Error)]
pub enum AttemptRecordError {
    #[error("the attempt is pinned to another envelope")]
    Conflict,
    #[error("unknown role profile revision")]
    UnknownProfile,
    #[error("attempt records: {0}")]
    Adapter(AdapterError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogueEntry {
    pub client: ClientKind,
    pub probe: ClientProbe,
    pub source: ProbeSource,
    pub probed_at: DateTime<Utc>,
}

#[derive(Debug, thiserror::Error)]
#[error("capability catalogue: {0}")]
pub struct CatalogueError(pub AdapterError);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpanValue {
    Str(String),
    Int(i64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnSpan {
    pub name: String,
    pub attributes: BTreeMap<&'static str, SpanValue>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttemptSpan {
    pub name: String,
    pub attributes: BTreeMap<&'static str, SpanValue>,
}

#[async_trait]
pub trait AgentClient: Send + Sync {
    fn kind(&self) -> ClientKind;
    async fn probe(
        &self,
        candidates: &[String],
        workdir: &Path,
    ) -> Result<ClientProbe, AdapterFailure>;
    async fn run(&self, env: &TaskEnvelope, workdir: &Path) -> AdapterOutcome;
}

pub trait SpanSink: Send + Sync {
    fn turn(&self, span: TurnSpan);
    fn attempt(&self, span: AttemptSpan);
}

#[async_trait]
pub trait AttemptArtifacts: Send + Sync {
    async fn put(
        &self,
        name: &str,
        media_type: &str,
        bytes: Vec<u8>,
    ) -> Result<ArtifactRef, ArtifactSinkError>;
}

/// The control plane as an agent Job sees it.
#[async_trait]
pub trait AgentApi: AttemptArtifacts {
    async fn download_input(
        &self,
        artifact: &ArtifactRef,
        dest: &Path,
    ) -> Result<(), ArtifactSinkError>;
}

#[async_trait]
pub trait WorkspaceFiles: Send + Sync {
    async fn read(
        &self,
        workdir: &Path,
        relative: &str,
        max_bytes: u64,
    ) -> Result<Vec<u8>, WorkspaceError>;
}

/// The container that runs what the agent controls.
#[async_trait]
pub trait SandboxControl: Send + Sync {
    /// Waits until it takes requests.
    async fn ready(&self, limit: Duration) -> Result<(), AdapterFailure>;
    /// Stops what it started and refuses all later work.
    async fn quiesce(&self) -> Result<(), AdapterFailure>;
}

/// What [`JobWorkspace::bundle_result`] needs. Nothing of the repository of `tree` is read.
pub struct ResultRequest<'a> {
    /// The bundle the workspace was cloned from; it holds `start`.
    pub input_bundle: &'a Path,
    /// The files the agent left behind.
    pub tree: &'a Path,
    pub start: &'a str,
    pub message: &'a str,
    /// Values that no added or changed file or path may hold. Covers this result only, not what
    /// the agent's commands upload themselves.
    pub registry: &'a SecretRegistry,
    pub out: &'a Path,
}

#[async_trait]
pub trait JobWorkspace: Send + Sync {
    /// Leaves a detached `HEAD` at `sha`, verified.
    async fn clone_bundle(
        &self,
        bundle: &Path,
        dir: &Path,
        sha: &str,
    ) -> Result<(), WorkspaceError>;
    /// Commits the files of `tree` on top of `start` outside the workspace and bundles that
    /// commit into `out`. Returns its id, or `None` when nothing changed.
    async fn bundle_result(
        &self,
        request: ResultRequest<'_>,
    ) -> Result<Option<String>, WorkspaceError>;
}

#[async_trait]
pub trait InstructionSource: Send + Sync {
    /// The root `AGENTS.md` at the revision.
    async fn agents_md(&self, revision: &str) -> Result<Option<AgentsMd>, RepoError>;
}

#[async_trait]
pub trait AttemptRecords: Send + Sync {
    async fn pin(&self, env: &TaskEnvelope) -> Result<(), AttemptRecordError>;
    async fn record_client(
        &self,
        project: ProjectId,
        attempt: AttemptId,
        client: ClientKind,
        outcome: &AdapterOutcome,
    ) -> Result<(), AttemptRecordError>;
}

#[async_trait]
pub trait CapabilityCatalogue: Send + Sync {
    async fn store(
        &self,
        client: ClientKind,
        probe: &ClientProbe,
        source: ProbeSource,
    ) -> Result<(), CatalogueError>;
    async fn current(&self, client: ClientKind) -> Result<Option<CatalogueEntry>, CatalogueError>;
}
