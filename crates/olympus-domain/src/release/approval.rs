//! Pure rules of the approval of one production candidate.

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;

use super::{Reason, Verdict};
use crate::{
    ids::{ProjectId, RunId},
    workflow::operations::OperationState,
};

/// How long an approval can be claimed; the last second is still valid.
pub const APPROVAL_TTL_SECS: i64 = 1800;

/// Why an `approved` decision is not bound to a candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalDenial {
    NotWaiting,
    CandidateNotFound,
    InvalidSubject,
    Superseded,
    StaleTarget,
    NotQualified(Vec<Reason>),
    SubjectMismatch,
    DeployStepMissing,
}

impl ApprovalDenial {
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotWaiting => "approval_not_waiting",
            Self::CandidateNotFound => "candidate_not_found",
            Self::InvalidSubject => "invalid_subject",
            Self::Superseded => "candidate_superseded",
            Self::StaleTarget => "candidate_stale_target",
            Self::NotQualified(_) => "candidate_not_qualified",
            Self::SubjectMismatch => "approval_subject_mismatch",
            Self::DeployStepMissing => "deploy_step_missing",
        }
    }
}

/// Why a claim of an approval is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimDenial {
    ApprovalNotFound,
    TargetMismatch,
    DigestMismatch,
    SourceMismatch,
    Revoked,
    Consumed,
    Expired,
    Superseded,
    TargetRevisionStale,
}

impl ClaimDenial {
    pub fn code(self) -> &'static str {
        match self {
            Self::ApprovalNotFound => "approval_not_found",
            Self::TargetMismatch => "target_mismatch",
            Self::DigestMismatch => "digest_mismatch",
            Self::SourceMismatch => "source_mismatch",
            Self::Revoked => "approval_revoked",
            Self::Consumed => "approval_consumed",
            Self::Expired => "approval_expired",
            Self::Superseded => "candidate_superseded",
            Self::TargetRevisionStale => "target_revision_stale",
        }
    }
}

/// The portal page of one approval, relative to the public origin.
pub fn approval_page_path(project: ProjectId, run: RunId, node_key: &str) -> String {
    format!("/#approval/{project}/{run}/{node_key}")
}

/// The stored candidate a decision is compared with.
pub struct SubjectFacts<'a> {
    pub target: &'a str,
    pub image_digest: &'a str,
    pub source_sha: &'a str,
    pub superseded: bool,
    pub verification_revision: Option<&'a str>,
    pub verdict: &'a Verdict,
}

/// Whether the subject names exactly the candidate, and the candidate may be approved.
pub fn check_subject(subject: &Value, facts: &SubjectFacts<'_>) -> Result<(), ApprovalDenial> {
    const KEYS: [&str; 4] = [
        "target",
        "image_digest",
        "source_sha",
        "verification_revision",
    ];
    let given = subject
        .as_object()
        .filter(|map| map.len() == KEYS.len())
        .and_then(|map| {
            KEYS.iter()
                .map(|key| map.get(*key).and_then(Value::as_str))
                .collect::<Option<Vec<_>>>()
        })
        .ok_or(ApprovalDenial::InvalidSubject)?;
    if facts.superseded {
        return Err(ApprovalDenial::Superseded);
    }
    if facts.verdict.reasons.contains(&Reason::TargetChanged) {
        return Err(ApprovalDenial::StaleTarget);
    }
    let Some(revision) = facts
        .verification_revision
        .filter(|_| facts.verdict.qualified)
    else {
        return Err(ApprovalDenial::NotQualified(facts.verdict.reasons.clone()));
    };
    if given != [facts.target, facts.image_digest, facts.source_sha, revision] {
        return Err(ApprovalDenial::SubjectMismatch);
    }
    Ok(())
}

/// The stored approval a claim is compared with.
pub struct ClaimFacts<'a> {
    pub target: &'a str,
    pub image_digest: &'a str,
    pub source_sha: &'a str,
    pub revoked: bool,
    /// The run is cancelled or failed, or its deploy step failed.
    pub run_cancelled: bool,
    /// The workflow run and attempt that claimed it.
    pub consumed_by: Option<(&'a str, i32)>,
    pub operation: OperationState,
    pub expires_at: DateTime<Utc>,
    /// Not superseded and still at the approved verification revision.
    pub candidate_current: bool,
    pub target_revision: Option<&'a str>,
}

pub struct ClaimInput<'a> {
    pub target: &'a str,
    pub image_digest: &'a str,
    pub source_sha: &'a str,
    pub live_digest: Option<&'a str>,
    pub run_id: &'a str,
    pub run_attempt: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimDecision {
    Claim,
    AlreadyClaimed,
}

/// The first failing check answers.
pub fn check_claim(
    facts: &ClaimFacts<'_>,
    input: &ClaimInput<'_>,
    now: DateTime<Utc>,
) -> Result<ClaimDecision, ClaimDenial> {
    if facts.target != input.target {
        return Err(ClaimDenial::TargetMismatch);
    }
    if facts.image_digest != input.image_digest {
        return Err(ClaimDenial::DigestMismatch);
    }
    if facts.source_sha != input.source_sha {
        return Err(ClaimDenial::SourceMismatch);
    }
    if facts.revoked || facts.run_cancelled {
        return Err(ClaimDenial::Revoked);
    }
    if let Some(consumer) = facts.consumed_by {
        return if consumer == (input.run_id, input.run_attempt) {
            Ok(ClaimDecision::AlreadyClaimed)
        } else {
            Err(ClaimDenial::Consumed)
        };
    }
    if matches!(
        facts.operation,
        OperationState::Confirmed | OperationState::Failed
    ) {
        return Err(ClaimDenial::Consumed);
    }
    if now > facts.expires_at {
        return Err(ClaimDenial::Expired);
    }
    if !facts.candidate_current {
        return Err(ClaimDenial::Superseded);
    }
    if facts
        .target_revision
        .is_some_and(|revision| input.live_digest != Some(revision))
    {
        return Err(ClaimDenial::TargetRevisionStale);
    }
    Ok(ClaimDecision::Claim)
}

/// What the approval page shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalState {
    Rejected,
    Superseded,
    Blocked,
    ReadyForApproval,
    Deployed,
    Revoked,
    DeployFailed,
    Deploying,
    Expired,
    Approved,
}

/// An approval step without a release approval.
#[derive(Debug, Clone, Copy)]
pub struct UnboundFacts {
    pub rejected: bool,
    pub superseded: bool,
    /// A candidate that qualifies.
    pub qualified: bool,
    pub decided: bool,
    pub waiting: bool,
}

pub fn unbound_state(facts: UnboundFacts) -> ApprovalState {
    if facts.rejected {
        ApprovalState::Rejected
    } else if facts.superseded {
        ApprovalState::Superseded
    } else if !facts.qualified || facts.decided || !facts.waiting {
        ApprovalState::Blocked
    } else {
        ApprovalState::ReadyForApproval
    }
}

/// An approval step with a release approval.
#[derive(Debug, Clone, Copy)]
pub struct BoundFacts {
    pub operation: OperationState,
    pub revoked: bool,
    /// The deploy step failed or was cancelled.
    pub step_failed: bool,
    pub expired: bool,
    pub candidate_current: bool,
}

pub fn bound_state(facts: BoundFacts) -> ApprovalState {
    if facts.operation == OperationState::Confirmed {
        ApprovalState::Deployed
    } else if facts.revoked {
        ApprovalState::Revoked
    } else if facts.operation == OperationState::Failed || facts.step_failed {
        ApprovalState::DeployFailed
    } else if matches!(
        facts.operation,
        OperationState::Dispatched | OperationState::Uncertain
    ) {
        ApprovalState::Deploying
    } else if facts.expired {
        ApprovalState::Expired
    } else if !facts.candidate_current {
        ApprovalState::Superseded
    } else {
        ApprovalState::Approved
    }
}
