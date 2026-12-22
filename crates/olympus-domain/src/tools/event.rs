//! What a GitHub webhook says about a pull request.
//!
//! A webhook may lower a state at once. `success` and `approved` come only from an
//! authoritative read, because one event covers one suite or one reviewer.

use chrono::{DateTime, Utc};
use serde_json::Value;

use super::{
    is_sha,
    state::{CheckState, PrState, PullRequestStatus, ReviewState, is_failure},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PullRequestChange {
    Changed {
        number: i32,
        head_sha: String,
        base_ref: String,
        state: PrState,
        updated_at: DateTime<Utc>,
    },
    Reviewed {
        number: i32,
        changes_requested: bool,
    },
    Checked {
        head_sha: String,
        failed: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GithubEvent {
    pub repository: String,
    pub change: PullRequestChange,
}

/// `None` for an event that Olympus does not read, and for a missing or malformed field.
pub fn parse_event(event: &str, payload: &Value) -> Option<GithubEvent> {
    let repository = text(&payload["repository"]["full_name"])?;
    let action = payload["action"].as_str()?;
    let change = match (event, action) {
        ("pull_request", "opened" | "reopened" | "synchronize" | "closed" | "edited") => {
            changed(&payload["pull_request"])?
        }
        ("pull_request_review", "submitted" | "dismissed") => PullRequestChange::Reviewed {
            number: number(&payload["pull_request"]["number"])?,
            changes_requested: action == "submitted"
                && payload["review"]["state"].as_str()? == "changes_requested",
        },
        ("check_suite" | "workflow_run", "completed") => PullRequestChange::Checked {
            head_sha: sha(&payload[event]["head_sha"])?,
            failed: is_failure(payload[event]["conclusion"].as_str()?),
        },
        _ => return None,
    };
    Some(GithubEvent { repository, change })
}

fn changed(pull_request: &Value) -> Option<PullRequestChange> {
    let state = match pull_request["state"].as_str()? {
        "open" => PrState::Open,
        "closed" => PrState::Closed,
        _ => return None,
    };
    Some(PullRequestChange::Changed {
        number: number(&pull_request["number"])?,
        head_sha: sha(&pull_request["head"]["sha"])?,
        base_ref: text(&pull_request["base"]["ref"])?,
        state: if pull_request["merged"].as_bool()? {
            PrState::Merged
        } else {
            state
        },
        updated_at: pull_request["updated_at"].as_str()?.parse().ok()?,
    })
}

fn text(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|text| !text.is_empty() && !text.contains('\0'))
        .map(str::to_owned)
}

fn sha(value: &Value) -> Option<String> {
    value.as_str().filter(|sha| is_sha(sha)).map(str::to_owned)
}

fn number(value: &Value) -> Option<i32> {
    let number = i32::try_from(value.as_i64()?).ok()?;
    (number >= 1).then_some(number)
}

/// The status after a change, `None` when the change is about another head or is older than
/// the status. The caller has matched the number.
pub fn apply_change(
    status: &PullRequestStatus,
    change: &PullRequestChange,
) -> Option<PullRequestStatus> {
    let mut next = status.clone();
    match change {
        PullRequestChange::Changed {
            head_sha,
            base_ref,
            state,
            updated_at,
            ..
        } => {
            if *updated_at < status.provider_updated_at {
                return None;
            }
            if *head_sha != status.head_sha {
                next.check_state = CheckState::Pending;
            }
            next.head_sha = head_sha.clone();
            next.base_ref = base_ref.clone();
            next.state = *state;
            next.provider_updated_at = *updated_at;
        }
        PullRequestChange::Reviewed {
            changes_requested, ..
        } => {
            if *changes_requested {
                next.review_state = ReviewState::ChangesRequested;
            }
        }
        PullRequestChange::Checked { head_sha, failed } => {
            if *head_sha != status.head_sha {
                return None;
            }
            if *failed {
                next.check_state = CheckState::Failure;
            }
        }
    }
    Some(next)
}
