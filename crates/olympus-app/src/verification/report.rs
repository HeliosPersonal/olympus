//! The check run of a composed commit and the evidence that it leaves.

use bytes::Bytes;
use futures::{StreamExt, stream};
use olympus_domain::{
    domain::actor::Actor,
    evidence::{
        CheckReport, CheckResult, EvidenceDoc, STORED_TAIL_BYTES, VerdictRow, clean_text,
        validate_report,
    },
    ids::ArtifactId,
    redact::Surface,
    workflow::context_pack::{ContextPackDoc, MAX_DOCUMENT_BYTES},
};

use super::{
    VerificationService, VerifyError,
    ports::{CheckRequest, CheckRunnerError, CurrentBrief},
    verify::{Composed, STORED_NAME_BYTES},
};
use crate::{
    artifacts::{self, ArtifactError, NewArtifact, store::PutLimits},
    execution::Claim,
};

const MAX_EVIDENCE_BYTES: u64 = 67_108_864;
const EVIDENCE_TYPE: &str = "application/vnd.olympus.evidence+json";

impl VerificationService {
    /// The test commands of the context pack behind the brief.
    async fn commands(
        &self,
        claim: &Claim,
        brief: &CurrentBrief,
    ) -> Result<Vec<String>, VerifyError> {
        let (catalog, store) = (self.ports.catalog.as_ref(), self.ports.store.as_ref());
        let unreadable = |_| VerifyError::ContextPack("unreadable");
        artifacts::verify(catalog, store, claim.project_id, brief.pack_artifact_id)
            .await
            .map_err(|failure| match failure {
                ArtifactError::ChecksumMismatch => VerifyError::ContextPack("digest"),
                _ => VerifyError::ContextPack("unreadable"),
            })?;
        let (view, mut object) =
            artifacts::open(catalog, store, claim.project_id, brief.pack_artifact_id)
                .await
                .map_err(unreadable)?;
        let expected: String = brief
            .pack_sha256
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if view.sha256 != expected {
            return Err(VerifyError::ContextPack("digest"));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = object.stream.next().await {
            let chunk = chunk.map_err(|_| VerifyError::ContextPack("unreadable"))?;
            if bytes.len() + chunk.len() > MAX_DOCUMENT_BYTES {
                return Err(VerifyError::ContextPack("unreadable"));
            }
            bytes.extend_from_slice(&chunk);
        }
        let pack: ContextPackDoc =
            serde_json::from_slice(&bytes).map_err(|_| VerifyError::ContextPack("unreadable"))?;
        if pack.test_commands.is_empty() {
            return Err(VerifyError::ContextPack("no_commands"));
        }
        Ok(pack.test_commands)
    }

    /// A report that the runner port gave in time and that fits the commands.
    pub(super) async fn run_checks(
        &self,
        slug: &str,
        claim: &Claim,
        brief: &CurrentBrief,
        composed: &Composed,
    ) -> Result<CheckReport, VerifyError> {
        let request = CheckRequest {
            project_id: claim.project_id,
            run_id: claim.run_id,
            step_id: claim.step_id,
            attempt_id: claim.attempt_id,
            slug: slug.to_owned(),
            mirror_dir: self.ports.git.mirror_dir(slug),
            commit_sha: composed.commit.clone(),
            tree_sha: composed.tree.clone(),
            commands: self.commands(claim, brief).await?,
            claim: claim.clone(),
            qa_paths: self.rules.qa_paths.clone(),
        };
        let report = tokio::time::timeout(self.check_limit, self.ports.runner.run(&request))
            .await
            .map_err(|_| VerifyError::Runner(CheckRunnerError::TimedOut))?
            .map_err(VerifyError::Runner)?;
        validate_report(&request.commands, &report).map_err(VerifyError::BadReport)?;
        Ok(report)
    }

    /// The results as they are stored: redacted first, then cut.
    pub(super) fn redacted(&self, results: Vec<CheckResult>) -> Vec<CheckResult> {
        let clean = |text: &str, max_bytes| {
            clean_text(&self.redactor.redact(Surface::Transcript, text), max_bytes)
        };
        results
            .into_iter()
            .map(|result| CheckResult {
                stdout_tail: clean(&result.stdout_tail, STORED_TAIL_BYTES),
                stderr_tail: clean(&result.stderr_tail, STORED_TAIL_BYTES),
                skipped_tests: result
                    .skipped_tests
                    .iter()
                    .map(|name| clean(name, STORED_NAME_BYTES))
                    .collect(),
                ..result
            })
            .collect()
    }

    pub(super) async fn upload_evidence(
        &self,
        actor: &Actor,
        claim: &Claim,
        row: &VerdictRow,
    ) -> Result<ArtifactId, VerifyError> {
        let document = EvidenceDoc {
            schema_version: 1,
            run_id: row.run_id,
            task_id: row.task_id,
            analyst_brief_id: row.analyst_brief_id,
            brief_revision: row.brief_revision,
            base_sha: &row.base_sha,
            developer_sha: &row.developer_sha,
            qa_sha: &row.qa_sha,
            composed_commit_sha: &row.composed_commit_sha,
            composed_tree_sha: &row.composed_tree_sha,
            environment: &row.runner_environment,
            checks: &row.checks,
            qa_check_manifest: &row.qa_check_manifest,
        };
        let bytes =
            serde_json::to_vec(&document).map_err(|error| VerifyError::Ledger(Box::new(error)))?;
        let name: String = row.composed_commit_sha.chars().take(12).collect();
        let meta = NewArtifact {
            project_id: claim.project_id,
            run_id: claim.run_id,
            step_id: Some(claim.step_id),
            attempt_id: Some(claim.attempt_id),
            name: format!("verification-{name}.json"),
            media_type: EVIDENCE_TYPE.to_owned(),
            created_by: actor.clone(),
        };
        let limits = PutLimits {
            max_bytes: MAX_EVIDENCE_BYTES,
            expected_sha256: None,
        };
        let body = Box::pin(stream::iter([Ok(Bytes::from(bytes))]));
        artifacts::upload(
            self.ports.catalog.as_ref(),
            self.ports.store.as_ref(),
            self.clock.as_ref(),
            meta,
            body,
            limits,
        )
        .await
        .map(|view| view.id)
        .map_err(VerifyError::Artifact)
    }
}
