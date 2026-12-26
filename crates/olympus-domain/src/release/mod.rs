//! Pure rules of the evidence of a release candidate.

use serde::{Deserialize, Serialize};

pub mod approval;
mod evidence;
pub mod observe;
pub mod rollback;
mod verdict;

pub use evidence::{
    ResultError, is_commit_sha, is_image_digest, is_target_id, is_target_value, result_status,
};
pub use verdict::{CandidateFacts, EvidenceRow, Reason, Verdict, evaluate, verification_revision};

/// How old counted evidence may be.
pub const EVIDENCE_MAX_AGE_SECS: i64 = 86_400;
/// How far ahead of the clock an observation may be.
pub const EVIDENCE_FUTURE_SKEW_SECS: i64 = 300;
/// The only ref whose producers are trusted.
pub const RELEASE_REF: &str = "refs/heads/main";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceKind {
    Build,
    Tests,
    Smoke,
    Pair,
}

impl EvidenceKind {
    /// Every kind, in the order of the verification revision.
    pub const ALL: [Self; 4] = [Self::Build, Self::Tests, Self::Smoke, Self::Pair];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Build => "build",
            Self::Tests => "tests",
            Self::Smoke => "smoke",
            Self::Pair => "pair",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceStatus {
    Passed,
    Failed,
}

impl EvidenceStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
        }
    }
}
