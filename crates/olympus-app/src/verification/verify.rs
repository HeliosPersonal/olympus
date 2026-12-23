//! Composes the recorded heads, runs the checks of the context pack and stores the verdict.

use bytes::Bytes;
use futures::{StreamExt, stream};
use olympus_domain::{
    domain::actor::Actor,
    evidence::{
        CheckReport, CheckResult, EvidenceDoc, STORED_TAIL_BYTES, TreeEntry, VerdictOutcome,
        VerdictRow, check_qa_ownership, clean_text, composition_message, outcome, validate_report,
        verify_ref,
    },
    ids::ArtifactId,
    redact::Surface,
    workflow::{
        context_pack::{ContextPackDoc, MAX_DOCUMENT_BYTES},
        roles::Role,
    },
};
use uuid::Uuid;

use super::{
    VerificationService, VerifyError, findings,
    ports::{
        CheckRequest, CheckRunnerError, CurrentBrief, Inserted, Merge, NewVerdict,
        VerificationInputs, VerificationLedgerError,
    },
};
use crate::{
    artifacts::{self, ArtifactError, NewArtifact, store::PutLimits},
    execution::Claim,
    worktrees::{ports::RoleBranchRow, roles::WorktreeError},
};

const MAX_EVIDENCE_BYTES: u64 = 67_108_864;
const EVIDENCE_TYPE: &str = "application/vnd.olympus.evidence+json";
const STORED_NAME_BYTES: usize = 800;

/// The recorded work of both roles.
struct Heads {
    developer: RoleBranchRow,
    qa: RoleBranchRow,
}

/// The composed commit and the checks of QA that its tree holds.
struct Composed {
    parent: Option<String>,
    commit: String,
    tree: String,
    manifest: Vec<TreeEntry>,
}

fn ledger(failure: VerificationLedgerError) -> VerifyError {
    match failure {
        VerificationLedgerError::LeaseLost => VerifyError::LeaseLost,
        VerificationLedgerError::StaleCriteria { current_revision } => VerifyError::StaleCriteria {
            current_revision: Some(current_revision),
        },
        VerificationLedgerError::Raced => VerifyError::Raced,
        VerificationLedgerError::Adapter(error) => VerifyError::Ledger(error),
    }
}

fn scope(role: Role, failure: WorktreeError) -> VerifyError {
    match failure {
        WorktreeError::Scope(violations) => VerifyError::ScopeViolation(role, violations),
        WorktreeError::NotDescendant => VerifyError::NotDescendant(role),
        WorktreeError::NoCommits => VerifyError::MissingContribution(role),
        WorktreeError::TooManyChanges(_)
        | WorktreeError::TooManyTreeEntries(_)
        | WorktreeError::InflatedTooLarge(_) => VerifyError::TooLarge(role),
        WorktreeError::Git(error) => VerifyError::Git(error),
        WorktreeError::Ledger(error) => VerifyError::Roles(error),
        other => VerifyError::Git(crate::worktrees::ports::WorktreeGitError::Git(
            other.to_string(),
        )),
    }
}

/// The brief that both roles pinned last.
fn pinned_brief(inputs: &VerificationInputs) -> Result<&CurrentBrief, VerifyError> {
    let Some(brief) = &inputs.brief else {
        return Err(VerifyError::StaleCriteria {
            current_revision: None,
        });
    };
    if [brief.developer_pin, brief.qa_pin] != [Some(brief.id); 2] {
        return Err(VerifyError::StaleCriteria {
            current_revision: Some(brief.revision),
        });
    }
    Ok(brief)
}

impl VerificationService {
    /// Returns the verdict of the current heads and brief, and checks only when no `pass` or
    /// `fail` verdict of them exists. A failure that a role has to answer leaves a finding.
    pub async fn verify_pair(
        &self,
        actor: &Actor,
        claim: &Claim,
    ) -> Result<VerdictRow, VerifyError> {
        let failure = match self.verify(actor, claim).await {
            Ok(verdict) => return Ok(verdict),
            Err(failure) => failure,
        };
        if let Some(finding) = findings::finding(&failure) {
            self.ports
                .ledger
                .record_finding(claim, finding)
                .await
                .map_err(ledger)?;
        }
        Err(failure)
    }

    async fn verify(&self, actor: &Actor, claim: &Claim) -> Result<VerdictRow, VerifyError> {
        let inputs = self
            .ports
            .ledger
            .inputs(claim.project_id, claim.run_id)
            .await
            .map_err(ledger)?
            .ok_or(VerifyError::RunNotFound)?;
        let brief = pinned_brief(&inputs)?;
        let heads = self.heads(claim, &inputs.source_revision).await?;
        let slug = &inputs.project_slug;

        let stored = self
            .ports
            .ledger
            .for_inputs(
                claim.run_id,
                brief.id,
                &heads.developer.head_sha,
                &heads.qa.head_sha,
            )
            .await
            .map_err(ledger)?;
        if let Some(row) = stored.filter(|row| row.outcome != VerdictOutcome::Environment) {
            // Restores a ref that was moved or deleted.
            self.pin(slug, claim, &row.composed_commit_sha).await?;
            return Ok(row);
        }

        for row in [&heads.developer, &heads.qa] {
            self.check(slug, row).await?;
        }
        let composed = self.compose(slug, claim, brief, &heads).await?;
        let report = self.run_checks(slug, claim, brief, &composed).await?;

        let mut row = VerdictRow {
            id: Uuid::nil(),
            project_id: claim.project_id,
            run_id: claim.run_id,
            task_id: inputs.task_id,
            step_id: claim.step_id,
            attempt_id: claim.attempt_id,
            analyst_brief_id: brief.id,
            brief_revision: brief.revision,
            base_sha: heads.developer.base_sha,
            developer_sha: heads.developer.head_sha,
            qa_sha: heads.qa.head_sha,
            parent_composed_sha: composed.parent,
            composed_commit_sha: composed.commit,
            composed_tree_sha: composed.tree,
            outcome: outcome(&report.results),
            runner_environment: clean_text(&report.environment, STORED_NAME_BYTES),
            checks: self.redacted(report.results),
            qa_check_manifest: composed.manifest,
            evidence_artifact_id: ArtifactId(Uuid::nil()),
        };
        row.evidence_artifact_id = self.upload_evidence(actor, claim, &row).await?;
        match self
            .ports
            .ledger
            .insert(actor, claim, NewVerdict { row })
            .await
            .map_err(ledger)?
        {
            Inserted::New(row) | Inserted::Existing(row) => Ok(row),
        }
    }

    /// The branches of both roles, each with work from the source revision of the run.
    async fn heads(&self, claim: &Claim, source_revision: &str) -> Result<Heads, VerifyError> {
        let head = async |role| {
            let row = self
                .ports
                .roles
                .find(claim.project_id, claim.run_id, role)
                .await
                .map_err(VerifyError::Roles)?
                .filter(|row| row.head_sha != row.base_sha)
                .ok_or(VerifyError::MissingContribution(role))?;
            if row.base_sha != source_revision {
                return Err(VerifyError::BaseMismatch(role));
            }
            Ok(row)
        };
        Ok(Heads {
            developer: head(Role::Developer).await?,
            qa: head(Role::Qa).await?,
        })
    }

    /// The checks of the role, as they were when its head was recorded.
    async fn check(&self, slug: &str, row: &RoleBranchRow) -> Result<(), VerifyError> {
        let (git, role) = (&self.ports.git, row.role);
        if !git
            .has_commit(slug, &row.head_sha)
            .await
            .map_err(VerifyError::Git)?
        {
            return Err(VerifyError::UnknownCommit(role));
        }
        if !git
            .is_ancestor(slug, &row.base_sha, &row.head_sha)
            .await
            .map_err(VerifyError::Git)?
        {
            return Err(VerifyError::NotDescendant(role));
        }
        let changed = self
            .ports
            .worktrees
            .recheck(slug, row, &self.rules)
            .await
            .map_err(|failure| scope(role, failure))?;
        if changed.is_empty() {
            return Err(VerifyError::MissingContribution(role));
        }
        Ok(())
    }

    async fn pin(&self, slug: &str, claim: &Claim, commit: &str) -> Result<(), VerifyError> {
        self.ports
            .composition
            .pin(slug, &verify_ref(claim.run_id, commit), commit)
            .await
            .map_err(VerifyError::Git)
    }

    async fn compose(
        &self,
        slug: &str,
        claim: &Claim,
        brief: &CurrentBrief,
        heads: &Heads,
    ) -> Result<Composed, VerifyError> {
        let composition = &self.ports.composition;
        let (developer, qa) = (&heads.developer.head_sha, &heads.qa.head_sha);
        let tree = match composition
            .merge_tree(slug, developer, qa)
            .await
            .map_err(VerifyError::Git)?
        {
            Merge::Clean { tree_sha } => tree_sha,
            Merge::Conflicts(paths) => return Err(VerifyError::MergeConflict(paths)),
        };
        let manifest = composition
            .entries(slug, qa, &self.rules.qa_paths)
            .await
            .map_err(VerifyError::Git)?;
        let held = composition
            .entries(slug, &tree, &self.rules.qa_paths)
            .await
            .map_err(VerifyError::Git)?;
        check_qa_ownership(&manifest, &held).map_err(VerifyError::QaTampering)?;

        let parent = self
            .ports
            .ledger
            .by_run(claim.project_id, claim.run_id)
            .await
            .map_err(ledger)?
            .into_iter()
            .next()
            .map(|row| row.composed_commit_sha);
        let parents: Vec<String> = parent
            .iter()
            .chain([developer, qa])
            .map(String::clone)
            .collect();
        let message = composition_message(claim.run_id, brief.revision, developer, qa);
        let commit = composition
            .commit_tree(slug, &tree, &parents, &message)
            .await
            .map_err(VerifyError::Git)?;
        self.pin(slug, claim, &commit).await?;
        Ok(Composed {
            parent,
            commit,
            tree,
            manifest,
        })
    }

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
    async fn run_checks(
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
        };
        let report = tokio::time::timeout(self.check_limit, self.ports.runner.run(&request))
            .await
            .map_err(|_| VerifyError::Runner(CheckRunnerError::TimedOut))?
            .map_err(VerifyError::Runner)?;
        validate_report(&request.commands, &report).map_err(VerifyError::BadReport)?;
        Ok(report)
    }

    /// The results as they are stored: redacted first, then cut.
    fn redacted(&self, results: Vec<CheckResult>) -> Vec<CheckResult> {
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

    async fn upload_evidence(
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
