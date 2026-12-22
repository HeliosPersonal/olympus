//! Submission of the analyst's brief and of its later revisions.

use std::sync::Arc;

use olympus_domain::{
    clock::SharedClock,
    domain::actor::Actor,
    ids::{AttemptId, ProjectId, RunId},
    workflow::analyst_brief::{BriefDoc, BriefError, BriefFacts, validate_brief},
};

use super::{
    Documents, document_meta,
    ledger::{AnalystBriefRow, BriefLedger, LedgerError, NewBrief, Rejection},
};
use crate::artifacts::{ArtifactCatalog, ArtifactError, store::ArtifactStore};

#[derive(Debug, Clone)]
pub struct SubmitBrief {
    pub project_id: ProjectId,
    pub run_id: RunId,
    pub analyst_attempt_id: Option<AttemptId>,
    pub expected_current_revision: Option<i32>,
    pub reason: String,
    pub doc: BriefDoc,
}

#[derive(Debug, thiserror::Error)]
pub enum BriefSubmitError {
    #[error("the brief is rejected")]
    Rejected(Vec<BriefError>),
    #[error("run not found")]
    RunNotFound,
    #[error(transparent)]
    Artifact(#[from] ArtifactError),
    #[error(transparent)]
    Ledger(#[from] LedgerError),
}

pub struct BriefSubmission {
    ledger: Arc<dyn BriefLedger>,
    documents: Documents,
    clock: SharedClock,
}

impl BriefSubmission {
    pub fn new(
        ledger: Arc<dyn BriefLedger>,
        catalog: Arc<dyn ArtifactCatalog>,
        store: Arc<dyn ArtifactStore>,
        clock: SharedClock,
    ) -> Self {
        Self {
            ledger,
            documents: Documents { catalog, store },
            clock,
        }
    }

    /// Checks the brief against the run and stores it as the next immutable revision.
    pub async fn execute(
        &self,
        actor: &Actor,
        cmd: SubmitBrief,
    ) -> Result<AnalystBriefRow, BriefSubmitError> {
        let (project, run) = (cmd.project_id, cmd.run_id);
        let facts = self.facts(&cmd).await?;
        let errors = validate_brief(&cmd.doc, &cmd.reason, cmd.expected_current_revision, &facts);
        if !errors.is_empty() {
            return Err(self.reject(actor, &cmd, errors).await);
        }
        let bytes =
            serde_json::to_vec(&cmd.doc).map_err(|error| LedgerError::Adapter(Box::new(error)))?;
        let revision = facts.current_revision.unwrap_or(0) + 1;
        let name = format!("analyst-brief-r{revision}.json");
        let meta = document_meta(actor, (project, run), cmd.analyst_attempt_id, name);
        let artifact = self
            .documents
            .upload(self.clock.as_ref(), meta, bytes)
            .await?;
        let new = NewBrief {
            project_id: project,
            run_id: run,
            revision,
            artifact_id: artifact.id,
            analyst_attempt_id: cmd.analyst_attempt_id,
            reason: cmd.reason.trim().to_owned(),
            doc: cmd.doc.clone(),
        };
        match self.ledger.accept_brief(actor, new).await {
            Err(LedgerError::RevisionTaken { current }) => {
                let errors = vec![BriefError::StaleRevision { current }];
                Err(self.reject(actor, &cmd, errors).await)
            }
            result => Ok(result?),
        }
    }

    /// Records the refusal and returns the error to answer with.
    async fn reject(
        &self,
        actor: &Actor,
        cmd: &SubmitBrief,
        errors: Vec<BriefError>,
    ) -> BriefSubmitError {
        let rejection = Rejection::Brief(errors.clone());
        let recorded = self
            .ledger
            .record_rejection(
                actor,
                cmd.project_id,
                cmd.run_id,
                cmd.analyst_attempt_id,
                rejection,
            )
            .await;
        match recorded {
            Ok(()) => BriefSubmitError::Rejected(errors),
            Err(error) => error.into(),
        }
    }

    async fn facts(&self, cmd: &SubmitBrief) -> Result<BriefFacts, BriefSubmitError> {
        let (project, run) = (cmd.project_id, cmd.run_id);
        let inputs = self
            .ledger
            .run_inputs(project, run)
            .await?
            .ok_or(BriefSubmitError::RunNotFound)?;
        let pack = self
            .ledger
            .pack(project, run, cmd.doc.context_pack_id)
            .await?;
        let current = self.ledger.current_brief(project, run).await?;
        Ok(BriefFacts {
            run_task_id: inputs.task_id,
            run_task_revision: inputs.task_revision,
            context_pack_matches: pack
                .is_some_and(|pack| pack.source_revision == inputs.source_revision),
            current_revision: current.map(|brief| brief.revision),
        })
    }
}
