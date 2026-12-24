//! The portal's run start and the orchestrator's claim loop of the browser-closed scenario.
//!
//! The loop mirrors the dispatcher: a human step begins its wait, an operation is reserved
//! before it is committed, a join succeeds. The outcomes the scenario scripts are the ones the
//! card names: the first `developer` claim exhausts the quota, and every `gate_implementation`
//! claim fails while `gate_fails` holds.

use olympus_app::execution::{Claim, Housekeeping, StepEngine, WorkQueue};
use olympus_domain::{
    domain::{actor::Actor, status::NodeKind},
    ids::ProjectId,
    storage::claims::{ClaimConfig, ClaimRef},
    workflow::{
        failure::FailureClass,
        step_result::{StepReceipt, StepResult},
    },
};
use olympus_postgres::PgExecution;
use olympus_testkit::owner_channel::session_for;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{ORIGIN, World, within};

/// The start of the run as the portal sends it: `201`, then the browser is closed.
pub async fn start_from_portal(world: &World, project: ProjectId, task_id: &str) -> Uuid {
    let session = session_for(&world.db, world.owner, 0).await;
    let body = json!({
        "task_id": task_id,
        "expected_task_revision": 1,
        "source_revision": "a".repeat(40),
        "role_policy": {"schema_version": 1, "roles": {}},
        "budget": {"schema_version": 1, "max_wall_clock_ms": 7_200_000, "max_attempts_per_step": 3, "max_cost_usd_micros": null},
        "route": {"schema_version": 1, "kind": "production_only", "targets": ["production"]},
        "workflow_key": "delivery",
    });
    let url = format!("{}/api/v1/projects/{}/runs", world.api_url, project.0);
    let response = within(
        reqwest::Client::new()
            .post(url)
            .header("cookie", session.cookie)
            .header("origin", ORIGIN)
            .header("x-csrf-token", session.csrf_token)
            .header("Idempotency-Key", "owner-channel-e2e-start")
            .json(&body)
            .send(),
    )
    .await
    .expect("the run request");
    let status = response.status().as_u16();
    let answer: Value = within(response.json()).await.expect("the run answer");
    assert_eq!(status, 201, "{answer}");
    let run = answer["run"]["id"].as_str().expect("the run id");
    let run: Uuid = run.parse().expect("a run UUID");
    within(sqlx::query("DELETE FROM olympus.session").execute(&world.db.admin))
        .await
        .expect("the browser is closed");
    run
}

/// The scripted outcomes that the driver consumes as it claims.
#[derive(Debug)]
pub struct Script {
    /// The first `developer` claim fails with `QuotaExhausted`.
    pub quota_once: bool,
    /// Every `gate_implementation` claim fails.
    pub gate_fails: bool,
    /// The `gate_implementation` claims so far.
    pub gate_claims: u32,
}

/// One orchestrator, with the engine of the postgres adapter.
pub struct Driver {
    engine: PgExecution,
}

impl Driver {
    pub fn new(world: &World) -> Self {
        Self {
            engine: PgExecution::new(world.db.app.clone(), world.clock.clone()),
        }
    }

    pub async fn next_claim(&self) -> Option<Claim> {
        within(self.engine.claim_next("worker", &ClaimConfig::default()))
            .await
            .expect("a claim")
    }

    /// Claims and commits until no step is ready.
    pub async fn drive(&self, script: &mut Script) {
        while let Some(claim) = self.next_claim().await {
            match claim.node_kind {
                NodeKind::Human => within(self.engine.begin_wait(&claim))
                    .await
                    .expect("the wait begins"),
                NodeKind::Join => self.commit(&claim, StepResult::Succeeded).await,
                NodeKind::Operation => {
                    within(self.engine.reserve_operation(&claim))
                        .await
                        .expect("the operation is reserved");
                    self.commit(&claim, StepResult::Succeeded).await;
                }
                NodeKind::Gate => {
                    let implementation = claim.node_key == "gate_implementation";
                    if implementation {
                        script.gate_claims += 1;
                    }
                    let result = if implementation && script.gate_fails {
                        StepResult::GateFailed {
                            reason: "tests failed".into(),
                        }
                    } else {
                        StepResult::GatePassed
                    };
                    self.commit(&claim, result).await;
                }
                _ => {
                    let result = if script.quota_once && claim.node_key == "developer" {
                        script.quota_once = false;
                        StepResult::Failed {
                            class: FailureClass::QuotaExhausted,
                            message: "quota exhausted".into(),
                        }
                    } else {
                        StepResult::Succeeded
                    };
                    self.commit(&claim, result).await;
                }
            }
        }
    }

    /// Fires the timers that are due, at most `limit`.
    pub async fn fire_timers(&self) -> usize {
        within(self.engine.fire_due_timers(10))
            .await
            .expect("the timers fire")
    }

    async fn commit(&self, claim: &Claim, result: StepResult) {
        let receipt = StepReceipt {
            claim: ClaimRef {
                step_id: claim.step_id,
                fencing_token: claim.fencing_token,
            },
            result,
            artifacts: vec![],
            detail: json!({}),
        };
        within(
            self.engine
                .commit_result(&Actor::Orchestrator("worker".into()), receipt),
        )
        .await
        .expect("the result is committed");
    }
}

/// `(status, status_reason)` of the run.
pub async fn run_status(world: &World, run: Uuid) -> (String, Option<String>) {
    within(
        sqlx::query_as("SELECT status::text, status_reason FROM olympus.run WHERE id = $1")
            .bind(run)
            .fetch_one(&world.db.admin),
    )
    .await
    .expect("the run status")
}

/// The status of the step of `node` in the run.
pub async fn step_status(world: &World, run: Uuid, node: &str) -> String {
    within(
        sqlx::query_scalar(
            "SELECT status::text FROM olympus.step WHERE run_id = $1 AND node_key = $2",
        )
        .bind(run)
        .bind(node)
        .fetch_one(&world.db.admin),
    )
    .await
    .expect("the step status")
}
