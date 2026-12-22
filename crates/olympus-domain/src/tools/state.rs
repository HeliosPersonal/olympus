//! The state of a pull request and how check runs and reviews add up.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrState {
    Open,
    Closed,
    Merged,
}

impl PrState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Closed => "closed",
            Self::Merged => "merged",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    None,
    Pending,
    Success,
    Failure,
}

impl CheckState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Pending => "pending",
            Self::Success => "success",
            Self::Failure => "failure",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewState {
    None,
    Approved,
    ChangesRequested,
}

impl ReviewState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Approved => "approved",
            Self::ChangesRequested => "changes_requested",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequestStatus {
    pub head_sha: String,
    pub base_ref: String,
    pub state: PrState,
    pub check_state: CheckState,
    pub review_state: ReviewState,
    pub provider_updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRun {
    pub status: String,
    pub conclusion: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Review {
    pub user: String,
    pub state: String,
}

/// Whether a conclusion of a finished check says that it failed.
pub(super) fn is_failure(conclusion: &str) -> bool {
    matches!(
        conclusion,
        "failure" | "timed_out" | "cancelled" | "action_required" | "startup_failure" | "stale"
    )
}

pub fn aggregate_checks(runs: &[CheckRun]) -> CheckState {
    let conclusion = |run: &CheckRun| run.conclusion.clone().unwrap_or_default();
    if runs.is_empty() {
        CheckState::None
    } else if runs.iter().any(|run| is_failure(&conclusion(run))) {
        CheckState::Failure
    } else if runs.iter().all(|run| {
        run.status == "completed"
            && matches!(conclusion(run).as_str(), "success" | "neutral" | "skipped")
    }) {
        CheckState::Success
    } else {
        CheckState::Pending
    }
}

/// `reviews` are oldest first.
pub fn aggregate_reviews(reviews: &[Review]) -> ReviewState {
    let latest: BTreeMap<&str, &str> = reviews
        .iter()
        .filter(|review| {
            matches!(
                review.state.as_str(),
                "APPROVED" | "CHANGES_REQUESTED" | "DISMISSED"
            )
        })
        .map(|review| (review.user.as_str(), review.state.as_str()))
        .collect();
    let any = |state| latest.values().any(|latest| *latest == state);
    if any("CHANGES_REQUESTED") {
        ReviewState::ChangesRequested
    } else if any("APPROVED") {
        ReviewState::Approved
    } else {
        ReviewState::None
    }
}
