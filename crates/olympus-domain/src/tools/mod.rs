//! Pure rules of the named Git, pull request and CI tools.

mod authorize;
mod event;
mod keys;
mod operation;
mod protected;
mod recovery;
mod state;

pub use authorize::{CallFacts, TargetFacts, ToolDenied, ToolGrant, authorize, check_target};
pub use event::{GithubEvent, PullRequestChange, apply_change, parse_event};
pub use keys::{WriteTarget, ci_input, operation_key, write_target};
pub use operation::{
    CI_ENVIRONMENT, EvidenceClass, Operation, OperationKind, OperationRole, Permissions,
    ToolRequest, required_permissions, role_operations,
};
pub use protected::{InvalidPattern, ProtectedPaths, workflow_changes};
pub use recovery::{
    ABANDONED_AFTER, BlockReason, Judgement, MAX_SENDS, Observed, ObservedPull, SETTLE_AFTER,
    expected_revision, judge,
};
pub use state::{
    CheckRun, CheckState, PrState, PullRequestStatus, Review, ReviewState, aggregate_checks,
    aggregate_reviews,
};

/// A full commit id in lower-case hex.
fn is_sha(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}
