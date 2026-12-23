//! `DeliveryExecutor` gives the `Dispatcher` what the step handler returns (T8, pull request C).

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use olympus_app::{
    delivery::{StepHandler, StepOutcome},
    execution::Claim,
};
use olympus_domain::{
    domain::status::NodeKind,
    ids::{ArtifactId, AttemptId, ProjectId, RunId, StepId},
    workflow::step_result::{ArtifactRef, StepResult},
};
use olympus_orchestrator::{delivery::DeliveryExecutor, dispatch::StepExecutor};
use serde_json::json;
use uuid::Uuid;

struct Stub {
    outcome: StepOutcome,
    claims: Mutex<Vec<StepId>>,
}

#[async_trait]
impl StepHandler for Stub {
    async fn handle(&self, claim: &Claim) -> StepOutcome {
        self.claims.lock().expect("claims").push(claim.step_id);
        self.outcome.clone()
    }
}

#[tokio::test]
async fn executor_copies_the_outcome() {
    let stub = Arc::new(Stub {
        outcome: StepOutcome {
            result: StepResult::Rejected {
                reason: "ci_timeout".to_owned(),
            },
            artifacts: vec![ArtifactRef {
                artifact_id: ArtifactId(Uuid::now_v7()),
                name: "agent-result.json".to_owned(),
            }],
            detail: json!({"head_sha": "abc"}),
        },
        claims: Mutex::default(),
    });
    let claim = Claim {
        step_id: StepId::from_uuid(Uuid::now_v7()),
        run_id: RunId::from_uuid(Uuid::now_v7()),
        project_id: ProjectId::from_uuid(Uuid::now_v7()),
        node_key: "ci".to_owned(),
        node_kind: NodeKind::Operation,
        iteration: 0,
        attempt_id: AttemptId::from_uuid(Uuid::now_v7()),
        attempt_no: 1,
        fencing_token: 1,
        worker_id: "worker".to_owned(),
        lease_expires_at: chrono::DateTime::UNIX_EPOCH,
    };
    let executor = DeliveryExecutor {
        handler: stub.clone(),
    };

    let body = executor.execute(&claim).await;

    assert_eq!(body.result, stub.outcome.result);
    let artifacts = |refs: &[ArtifactRef]| -> Vec<(ArtifactId, String)> {
        refs.iter()
            .map(|found| (found.artifact_id, found.name.clone()))
            .collect()
    };
    assert_eq!(
        artifacts(&body.artifacts),
        artifacts(&stub.outcome.artifacts)
    );
    assert_eq!(body.detail, stub.outcome.detail);
    assert_eq!(*stub.claims.lock().expect("claims"), [claim.step_id]);
}
