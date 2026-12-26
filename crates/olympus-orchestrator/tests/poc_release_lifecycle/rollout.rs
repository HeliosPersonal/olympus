//! L8 to L11: one dispatch, one claim, a confirmed rollout over a restart and a finding.

use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use chrono::{DateTime, TimeDelta, Utc};
use olympus_app::{
    execution::{Claim, StepEngine, WorkQueue},
    release::{
        approval::{ClaimRequest, DeployCaller, GuardError, ReleaseApproval, ReportOutcome},
        observe::{ObservationSource, RawSample, SampleKind, SourceError, SourceQuery},
    },
};
use olympus_domain::{
    clock::Clock,
    domain::actor::Actor,
    ids::{ProjectId, RunId},
    release::approval::ClaimDenial,
};
use olympus_orchestrator::{
    dispatch::{StepExecutor, StepReceiptBody},
    observe::tick,
    release::deploy::DeployExecutor,
};
use olympus_postgres::{
    PgExecution,
    release::{PgReleaseApproval, observe::PgReleaseObservations},
    storage::claims::{ClaimConfig, ClaimRef, claim_next},
    workflow::receipts::{StepReceipt, StepResult, commit_result},
};
use olympus_testkit::{
    ManualClock,
    release::{FakeDispatcher, claim_request, report_request},
};
use sqlx::{PgPool, postgres::PgPoolOptions};

use crate::{
    gate::Approved,
    world::{Slice, TARGET, count, d0, d1, within},
};

/// The pinned deploy workflow of the release target of the harness.
pub fn deploy_caller(project: ProjectId) -> DeployCaller {
    let repository = "fixture-owner/infrastructure";
    DeployCaller {
        project,
        repository: repository.to_owned(),
        workflow: format!("{repository}/.github/workflows/olympus-deploy.yml@refs/heads/main"),
        git_ref: "refs/heads/main".to_owned(),
        environment: None,
    }
}

pub fn deployed_nothing(dispatcher: &FakeDispatcher, id: &str) {
    assert!(
        dispatcher.requests().is_empty(),
        "{id}: {:?}",
        dispatcher.requests()
    );
}

/// What the deployment left.
pub struct Released {
    pub rolled_out: DateTime<Utc>,
}

async fn execute(
    approvals: &Arc<PgReleaseApproval>,
    dispatcher: &Arc<FakeDispatcher>,
    claim: &Claim,
) -> StepReceiptBody {
    let executor = DeployExecutor {
        dispatcher: dispatcher.clone(),
        operations: approvals.clone(),
        poll: Duration::from_millis(10),
        wait: Duration::from_millis(50),
    };
    within("the deploy step", executor.execute(claim)).await
}

/// Completes every ready step of the released run.
async fn drain(app: &PgPool, clock: &ManualClock) {
    for _ in 0..10 {
        let claim = claim_next(app, clock, "drain", &ClaimConfig::default())
            .await
            .expect("claim");
        let Some(claim) = claim else { return };
        let receipt = StepReceipt {
            claim: ClaimRef {
                step_id: claim.step_id,
                fencing_token: claim.fencing_token,
            },
            result: StepResult::Succeeded,
            artifacts: Vec::new(),
            detail: serde_json::json!({}),
        };
        commit_result(app, clock, &Actor::System, receipt)
            .await
            .expect("commit");
    }
    panic!("the run never ran out of ready steps");
}

async fn observation_status(slice: &Slice, run: RunId) -> Vec<String> {
    sqlx::query_scalar("SELECT status::text FROM olympus.release_observation WHERE run_id = $1")
        .bind(run.as_uuid())
        .fetch_all(&slice.db.admin)
        .await
        .expect("read the observations")
}

async fn live_digest(slice: &Slice) -> String {
    sqlx::query_scalar("SELECT base_digest FROM olympus.release_target")
        .fetch_one(&slice.db.admin)
        .await
        .expect("the live digest")
}

/// The released image restarted twice within the window.
struct Restarting(DateTime<Utc>);

#[async_trait]
impl ObservationSource for Restarting {
    async fn fetch(&self, query: &SourceQuery) -> Result<Vec<RawSample>, SourceError> {
        Ok([(60, 0.0), (120, 2.0)]
            .into_iter()
            .map(|(seconds, value)| RawSample {
                kind: SampleKind::Restarts,
                observed_at: self.0 + TimeDelta::seconds(seconds),
                value,
                namespace: query.namespace.clone(),
                deployment: query.deployment.clone(),
                series: "constant-learning-7d9f-abc/app".into(),
                image_digest: Some(d1()),
            })
            .collect())
    }
}

pub async fn observe(slice: &Slice, clock: &Arc<ManualClock>, rolled_out: DateTime<Utc>) {
    let observations = PgReleaseObservations::new(slice.db.app.clone(), clock.clone());
    let source = Restarting(rolled_out);
    within(
        "the tick",
        tick(&observations, Some(&source), clock.as_ref()),
    )
    .await
    .expect("tick");
}

/// L8 to L11.
pub async fn deploy_and_observe(
    slice: &Slice,
    clock: &Arc<ManualClock>,
    run: RunId,
    approved: &Approved,
) -> Released {
    let dispatcher = &approved.dispatcher;
    let approvals = Arc::new(PgReleaseApproval::new(slice.db.app.clone(), clock.clone()));
    let engine = PgExecution::new(slice.db.app.clone(), clock.clone());
    let claim = within(
        "the claim of the deploy step",
        engine.claim_next("deploy-worker", &ClaimConfig::default()),
    )
    .await
    .expect("claim")
    .expect("L8: the deploy step is ready");
    assert_eq!(
        (claim.run_id, claim.node_key.as_str()),
        (run, "deploy"),
        "L8"
    );
    engine
        .reserve_operation(&claim)
        .await
        .expect("reserve the operation");
    execute(&approvals, dispatcher, &claim).await;
    execute(&approvals, dispatcher, &claim).await;
    let pinned = [(
        TARGET.to_owned(),
        d1(),
        approved.source_sha.clone(),
        approved.approval_id,
    )];
    assert_eq!(dispatcher.requests(), pinned, "L8: one dispatch of D1");

    let caller = deploy_caller(slice.project);
    let request = |digest: String, workflow_run: &str| ClaimRequest {
        image_digest: digest,
        live_digest: Some(d0()),
        ..claim_request(approved.approval_id, &approved.subject, workflow_run)
    };
    let refused = approvals.claim(&caller, request(d0(), "700")).await;
    assert!(
        matches!(
            refused,
            Err(GuardError::Denied(ClaimDenial::DigestMismatch))
        ),
        "L9: another digest: {refused:?}"
    );
    let claimed = approvals
        .claim(&caller, request(d1(), "700"))
        .await
        .expect("L9: the pinned digest is claimed");
    assert_eq!(claimed.action, "deploy", "L9");
    let second = approvals.claim(&caller, request(d1(), "701")).await;
    assert!(
        matches!(second, Err(GuardError::Denied(ClaimDenial::Consumed))),
        "L9: a second workflow run: {second:?}"
    );

    // L10: nothing of the dispatching process is kept.
    let url = slice.db.url_for("olympus_app", &slice.db.name);
    let pool = within(
        "the new pool",
        PgPoolOptions::new().max_connections(4).connect(&url),
    )
    .await
    .expect("connect again");
    let approvals = Arc::new(PgReleaseApproval::new(pool.clone(), clock.clone()));
    let engine = PgExecution::new(pool.clone(), clock.clone());
    let rolled_out = clock.now();
    execute(&approvals, dispatcher, &claim).await;
    assert_eq!(
        dispatcher.requests(),
        pinned,
        "L10: the new adapters do not dispatch again"
    );
    let report = report_request(&claimed.operation_key, "700", &d1(), rolled_out);
    let outcome = approvals
        .report(&caller, report)
        .await
        .expect("L10: report the rollout");
    assert_eq!(outcome, ReportOutcome::Confirmed, "L10");
    let body = execute(&approvals, dispatcher, &claim).await;
    let confirmed =
        format!("operation WHERE operation_key = '{run}:deploy:0' AND state = 'confirmed'");
    assert_eq!(
        count(&slice.db.admin, &confirmed).await,
        1,
        "L10: confirmed"
    );
    assert!(
        matches!(body.result, StepResult::Succeeded),
        "L10: the deploy step succeeds: {:?}",
        body.result
    );
    assert_eq!(dispatcher.requests(), pinned, "L10: still one dispatch");
    assert_eq!(live_digest(slice).await, d1(), "L10: D1 is live");
    assert_eq!(
        observation_status(slice, run).await,
        ["observing"],
        "L10: the report starts one observation"
    );
    let receipt = StepReceipt {
        claim: ClaimRef {
            step_id: claim.step_id,
            fencing_token: claim.fencing_token,
        },
        result: body.result,
        artifacts: body.artifacts,
        detail: body.detail,
    };
    engine
        .commit_result(&Actor::System, receipt)
        .await
        .expect("L10: commit the deploy step");
    drain(&pool, clock).await;

    clock.set(rolled_out + TimeDelta::seconds(200));
    observe(slice, clock, rolled_out).await;
    assert_eq!(
        observation_status(slice, run).await,
        ["finding"],
        "L11: monitoring finds the restarts"
    );
    assert_eq!(count(&slice.db.admin, "release_rollback").await, 0, "L11");
    let view = approvals
        .rollback_status(slice.project, run)
        .await
        .expect("read the rollback")
        .expect("L11: the run exists")
        .expect("L11: the finding has a rollback status");
    assert_eq!(
        (view.state.as_str(), view.blocked_reason.as_deref()),
        ("blocked", Some("no_known_good_digest")),
        "L11"
    );
    Released { rolled_out }
}
