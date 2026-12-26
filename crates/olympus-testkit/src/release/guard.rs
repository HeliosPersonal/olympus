//! The requests of the Helios guard.

use serde_json::Value;
use uuid::Uuid;

use olympus_app::release::approval::{ClaimRequest, DeployCaller, ReportRequest};
use olympus_domain::ids::ProjectId;

use super::{DEPLOY_REPOSITORY, DEPLOY_WORKFLOW};

/// The caller of the pinned deploy workflow.
pub fn deploy_caller(project: ProjectId) -> DeployCaller {
    DeployCaller {
        project,
        repository: DEPLOY_REPOSITORY.into(),
        workflow: DEPLOY_WORKFLOW.into(),
        git_ref: "refs/heads/main".into(),
        environment: None,
    }
}

/// A claim of the approval for attempt 1 of the workflow run.
pub fn claim_request(approval_id: Uuid, subject: &Value, workflow_run_id: &str) -> ClaimRequest {
    let text = |key: &str| subject[key].as_str().expect("subject value").to_owned();
    ClaimRequest {
        approval_id,
        target: text("target"),
        image_digest: text("image_digest"),
        source_sha: text("source_sha"),
        live_digest: None,
        workflow_run_id: workflow_run_id.into(),
        workflow_run_attempt: 1,
    }
}

/// A healthy, successful report of attempt 1 of the workflow run.
pub fn report_request(
    operation_key: &str,
    workflow_run_id: &str,
    digest: &str,
    rolled_out: chrono::DateTime<chrono::Utc>,
) -> ReportRequest {
    ReportRequest {
        operation_key: operation_key.into(),
        workflow_run_id: workflow_run_id.into(),
        workflow_run_attempt: 1,
        succeeded: true,
        observed_generation: 7,
        observed_digest: Some(digest.into()),
        rollout_completed_at: Some(rolled_out),
        healthy: true,
        reason: None,
    }
}
