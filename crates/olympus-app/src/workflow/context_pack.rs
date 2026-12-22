//! Submission of the explorer's context pack.

use std::{collections::BTreeMap, sync::Arc};

use olympus_domain::{
    clock::SharedClock,
    domain::actor::Actor,
    ids::{AttemptId, ProjectId, RunId},
    workflow::context_pack::{
        ContextPackDoc, MAX_CONVENTIONS, MAX_FILES, PackError, PackFacts, PathFact, is_safe_path,
        validate_context_pack,
    },
};

use super::{
    Documents, document_meta,
    ledger::{BriefLedger, ContextPackRow, LedgerError, NewContextPack, Rejection},
    repo::{RepoError, RepoReader},
};
use crate::artifacts::{ArtifactCatalog, ArtifactError, store::ArtifactStore};

/// Uploads and inserts are repeated this many times when another submitter takes the revision.
const ATTEMPTS: usize = 3;

#[derive(Debug, Clone)]
pub struct SubmitContextPack {
    pub project_id: ProjectId,
    pub run_id: RunId,
    pub explorer_attempt_id: Option<AttemptId>,
    pub doc: ContextPackDoc,
}

#[derive(Debug, thiserror::Error)]
pub enum SubmitError {
    #[error("the context pack is rejected")]
    Rejected(Vec<PackError>),
    #[error("run not found")]
    RunNotFound,
    #[error(transparent)]
    Repo(#[from] RepoError),
    #[error(transparent)]
    Artifact(#[from] ArtifactError),
    #[error(transparent)]
    Ledger(#[from] LedgerError),
}

pub struct ContextPackSubmission {
    ledger: Arc<dyn BriefLedger>,
    documents: Documents,
    repo: Arc<dyn RepoReader>,
    clock: SharedClock,
}

impl ContextPackSubmission {
    pub fn new(
        ledger: Arc<dyn BriefLedger>,
        catalog: Arc<dyn ArtifactCatalog>,
        store: Arc<dyn ArtifactStore>,
        repo: Arc<dyn RepoReader>,
        clock: SharedClock,
    ) -> Self {
        Self {
            ledger,
            documents: Documents { catalog, store },
            repo,
            clock,
        }
    }

    /// Verifies the pack against the run's source revision and stores it as a new revision.
    pub async fn execute(
        &self,
        actor: &Actor,
        cmd: SubmitContextPack,
    ) -> Result<ContextPackRow, SubmitError> {
        let (project, run) = (cmd.project_id, cmd.run_id);
        let errors = validate_context_pack(&cmd.doc, &self.facts(&cmd).await?);
        if !errors.is_empty() {
            let rejection = Rejection::ContextPack(errors.clone());
            self.ledger
                .record_rejection(actor, project, run, cmd.explorer_attempt_id, rejection)
                .await?;
            return Err(SubmitError::Rejected(errors));
        }
        let bytes =
            serde_json::to_vec(&cmd.doc).map_err(|error| LedgerError::Adapter(Box::new(error)))?;
        let latest = self.ledger.latest_pack_revision(project, run).await?;
        let mut revision = latest.unwrap_or(0) + 1;
        let mut attempt = 1;
        loop {
            let name = format!("context-pack-r{revision}.json");
            let meta = document_meta(actor, (project, run), cmd.explorer_attempt_id, name);
            let artifact = self
                .documents
                .upload(self.clock.as_ref(), meta, bytes.clone())
                .await?;
            let new = NewContextPack {
                project_id: project,
                run_id: run,
                revision,
                artifact_id: artifact.id,
                explorer_attempt_id: cmd.explorer_attempt_id,
                doc: cmd.doc.clone(),
            };
            match self.ledger.accept_pack(actor, new).await {
                Err(LedgerError::RevisionTaken { current }) if attempt < ATTEMPTS => {
                    revision = current + 1;
                    attempt += 1;
                }
                result => return Ok(result?),
            }
        }
    }

    /// Loads what the rules need. The repository is asked about safe paths only.
    async fn facts(&self, cmd: &SubmitContextPack) -> Result<PackFacts, SubmitError> {
        let doc = &cmd.doc;
        let inputs = self
            .ledger
            .run_inputs(cmd.project_id, cmd.run_id)
            .await?
            .ok_or(SubmitError::RunNotFound)?;
        let revision = inputs.source_revision;
        let commit_exists = self.repo.has_commit(&revision).await?;
        let mut paths: BTreeMap<String, PathFact> = BTreeMap::new();
        if commit_exists && doc.source_revision == revision {
            let files = doc.files.iter().take(MAX_FILES).map(|file| &file.path);
            let sources = doc.conventions.iter().take(MAX_CONVENTIONS);
            for path in files.chain(sources.map(|convention| &convention.source_path)) {
                if is_safe_path(path) && !paths.contains_key(path) {
                    let fact = self.repo.path_fact(&revision, path).await?;
                    paths.insert(path.clone(), fact);
                }
            }
        }
        let (findings, tasks) = self
            .ledger
            .existing_refs(cmd.project_id, &doc.prior_findings, &doc.similar_tasks)
            .await?;
        Ok(PackFacts {
            run_source_revision: revision,
            commit_exists,
            paths,
            findings,
            tasks,
        })
    }
}
