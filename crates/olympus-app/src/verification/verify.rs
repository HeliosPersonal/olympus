//! Reads the recorded heads, composes them and stores the verdict of their checks.

use olympus_domain::{
    domain::actor::Actor,
    evidence::{
        TreeEntry, VerdictOutcome, VerdictRow, check_qa_ownership, clean_text, composition_message,
        outcome, verify_ref,
    },
    ids::ArtifactId,
    workflow::roles::Role,
};
use uuid::Uuid;

use super::{
    VerificationService, VerifyError, findings,
    ports::{
        CurrentBrief, Inserted, Merge, NewVerdict, VerificationInputs, VerificationLedgerError,
    },
};
use crate::{
    execution::Claim,
    worktrees::{ports::RoleBranchRow, roles::WorktreeError},
};

pub(super) const STORED_NAME_BYTES: usize = 800;

/// The recorded work of both roles.
struct Heads {
    developer: RoleBranchRow,
    qa: RoleBranchRow,
}

/// The composed commit and the checks of QA that its tree holds.
pub(super) struct Composed {
    parent: Option<String>,
    pub(super) commit: String,
    pub(super) tree: String,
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
            self.restore(slug, claim, brief, &heads, &row).await?;
            return Ok(row);
        }

        for row in [&heads.developer, &heads.qa] {
            self.check(slug, row).await?;
        }
        let parent = self
            .ports
            .ledger
            .by_run(claim.project_id, claim.run_id)
            .await
            .map_err(ledger)?
            .into_iter()
            .next()
            .map(|row| row.composed_commit_sha);
        let composed = self.compose(slug, claim, brief, &heads, parent).await?;
        self.pin(slug, claim, &composed.commit).await?;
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

    /// Restores the ref of a stored verdict that was moved or deleted. A mirror that was made
    /// again has lost the composed commit too, which is then composed again.
    async fn restore(
        &self,
        slug: &str,
        claim: &Claim,
        brief: &CurrentBrief,
        heads: &Heads,
        row: &VerdictRow,
    ) -> Result<(), VerifyError> {
        let commit = &row.composed_commit_sha;
        if !self.has_composed(slug, commit).await? {
            let parent = row.parent_composed_sha.clone();
            let composed = self.compose(slug, claim, brief, heads, parent).await?;
            if composed.commit != *commit {
                return Err(VerifyError::ComposedLost);
            }
        }
        self.pin(slug, claim, commit).await
    }

    async fn has_composed(&self, slug: &str, commit: &str) -> Result<bool, VerifyError> {
        self.ports
            .composition
            .resolve(slug, commit)
            .await
            .map(|found| found.is_some())
            .map_err(VerifyError::Git)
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
        parent: Option<String>,
    ) -> Result<Composed, VerifyError> {
        let composition = &self.ports.composition;
        let (developer, qa) = (&heads.developer.head_sha, &heads.qa.head_sha);
        let tree = match composition
            .merge_tree(slug, &heads.developer.base_sha, developer, qa)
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

        // A parent that the mirror lost stays in the record but not in the history.
        let kept = match &parent {
            Some(sha) if self.has_composed(slug, sha).await? => Some(sha),
            _ => None,
        };
        let parents: Vec<String> = kept
            .into_iter()
            .chain([developer, qa])
            .map(String::clone)
            .collect();
        let message = composition_message(claim.run_id, brief.revision, developer, qa);
        let commit = composition
            .commit_tree(slug, &tree, &parents, &message)
            .await
            .map_err(VerifyError::Git)?;
        Ok(Composed {
            parent,
            commit,
            tree,
            manifest,
        })
    }
}
