//! The record of accepted and rejected context packs and analyst briefs.

use std::collections::BTreeSet;

use async_trait::async_trait;
use olympus_domain::{
    domain::actor::Actor,
    ids::{ArtifactId, AttemptId, ProjectId, RunId},
    workflow::{
        analyst_brief::{BriefDoc, BriefError},
        context_pack::{ContextPackDoc, PackError},
    },
};
use uuid::Uuid;

use crate::execution::AdapterError;

/// What a run fixes for the documents submitted to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunInputs {
    pub source_revision: String,
    pub task_id: Uuid,
    pub task_revision: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextPackRow {
    pub id: Uuid,
    pub project_id: ProjectId,
    pub run_id: RunId,
    pub revision: i32,
    pub source_revision: String,
    pub artifact_id: ArtifactId,
    pub content_sha256: [u8; 32],
}

#[derive(Debug, Clone)]
pub struct NewContextPack {
    pub project_id: ProjectId,
    pub run_id: RunId,
    pub revision: i32,
    pub artifact_id: ArtifactId,
    pub explorer_attempt_id: Option<AttemptId>,
    pub doc: ContextPackDoc,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalystBriefRow {
    pub id: Uuid,
    pub project_id: ProjectId,
    pub run_id: RunId,
    pub revision: i32,
    pub supersedes_id: Option<Uuid>,
    pub context_pack_id: Uuid,
    pub artifact_id: ArtifactId,
    pub content_sha256: [u8; 32],
}

#[derive(Debug, Clone)]
pub struct NewBrief {
    pub project_id: ProjectId,
    pub run_id: RunId,
    pub revision: i32,
    pub artifact_id: ArtifactId,
    pub analyst_attempt_id: Option<AttemptId>,
    pub reason: String,
    pub doc: BriefDoc,
}

/// Why a submitted document was refused.
#[derive(Debug, Clone)]
pub enum Rejection {
    ContextPack(Vec<PackError>),
    Brief(Vec<BriefError>),
}

#[derive(Debug, thiserror::Error)]
pub enum LedgerError {
    /// The revision to insert is not the highest one plus 1.
    #[error("the revision is taken, the highest is {current}")]
    RevisionTaken { current: i32 },
    #[error(transparent)]
    Adapter(AdapterError),
}

#[async_trait]
pub trait BriefLedger: Send + Sync {
    async fn run_inputs(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Option<RunInputs>, LedgerError>;

    /// The findings and tasks among the given ids that exist in the project.
    async fn existing_refs(
        &self,
        project: ProjectId,
        findings: &[Uuid],
        tasks: &[Uuid],
    ) -> Result<(BTreeSet<Uuid>, BTreeSet<Uuid>), LedgerError>;

    async fn pack(
        &self,
        project: ProjectId,
        run: RunId,
        id: Uuid,
    ) -> Result<Option<ContextPackRow>, LedgerError>;

    /// The highest revision with that source revision.
    async fn pack_for_run(
        &self,
        project: ProjectId,
        run: RunId,
        source_revision: &str,
    ) -> Result<Option<ContextPackRow>, LedgerError>;

    async fn latest_pack_revision(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Option<i32>, LedgerError>;

    /// The highest revision.
    async fn current_brief(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Option<AnalystBriefRow>, LedgerError>;

    async fn accept_pack(
        &self,
        actor: &Actor,
        new: NewContextPack,
    ) -> Result<ContextPackRow, LedgerError>;

    async fn accept_brief(
        &self,
        actor: &Actor,
        new: NewBrief,
    ) -> Result<AnalystBriefRow, LedgerError>;

    async fn record_rejection(
        &self,
        actor: &Actor,
        project: ProjectId,
        run: RunId,
        attempt: Option<AttemptId>,
        rejection: Rejection,
    ) -> Result<(), LedgerError>;
}
