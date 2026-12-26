//! L3 to L7: nothing is deployed until a valid decision names the qualified candidate.

use std::sync::Arc;

use chrono::{SecondsFormat, TimeDelta};
use olympus_app::{
    execution::WorkQueue,
    release::{
        NewEvidence, ProducerIdentity, ReleaseEvidence,
        approval::{GuardError, ReleaseApproval},
    },
};
use olympus_domain::{
    clock::Clock,
    ids::RunId,
    release::{
        EvidenceKind, Reason,
        approval::{ApprovalDenial, ClaimDenial},
    },
};
use olympus_postgres::{
    PgExecution,
    release::{PgReleaseApproval, PgReleaseEvidence},
    storage::claims::ClaimConfig,
    workflow::signals::SignalError,
};
use olympus_testkit::{
    ManualClock,
    release::{FakeDispatcher, approve_release, candidate_subject, claim_request},
};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    harness::REPOSITORY,
    rollout::{deploy_caller, deployed_nothing},
    world::{BUILD_WORKFLOW, Slice, TARGET, count, d0, d1, within},
};

/// What the valid decision left.
pub struct Approved {
    pub subject: Value,
    pub approval_id: Uuid,
    pub source_sha: String,
    pub dispatcher: Arc<FakeDispatcher>,
}

/// `tests` and `smoke` of the candidate, from the producer of the harness build evidence.
async fn record_checks(slice: &Slice, clock: &Arc<ManualClock>, run: RunId, source_sha: &str) {
    let at = |seconds| {
        (clock.now() - TimeDelta::seconds(seconds)).to_rfc3339_opts(SecondsFormat::Secs, true)
    };
    let tests = json!({"suite":"dotnet-test","passed":3,"failed":0,"skipped":0});
    let smoke = json!({"status":"passed","fixture_id":"smoke-0123456789",
        "image_digest_run":d1(),"health_status":200,"cleanup":"removed",
        "started_at":at(120),"finished_at":at(60)});
    let evidence = PgReleaseEvidence::new(slice.db.app.clone(), clock.clone());
    for (kind, result) in [(EvidenceKind::Tests, tests), (EvidenceKind::Smoke, smoke)] {
        evidence
            .record_evidence(NewEvidence {
                project: slice.project,
                run,
                target: TARGET.to_owned(),
                kind,
                source_sha: source_sha.to_owned(),
                image_digest: d1(),
                producer: ProducerIdentity {
                    repository: REPOSITORY.to_owned(),
                    workflow: BUILD_WORKFLOW.to_owned(),
                    git_ref: "refs/heads/main".to_owned(),
                    run_id: "42".to_owned(),
                    run_attempt: 1,
                },
                result,
                observed_at: clock.now(),
            })
            .await
            .expect("L4: record the evidence");
    }
}

/// No approval, release approval, deploy operation or dispatch exists.
async fn assert_nothing_approved(slice: &Slice, dispatcher: &FakeDispatcher, id: &str) {
    for table in [
        "approval",
        "release_approval",
        "operation WHERE kind = 'deploy'",
    ] {
        assert_eq!(count(&slice.db.admin, table).await, 0, "{id}: {table}");
    }
    deployed_nothing(dispatcher, id);
}

pub async fn decide(
    slice: &Slice,
    clock: &Arc<ManualClock>,
    run: RunId,
    source_sha: &str,
) -> Approved {
    let dispatcher = Arc::new(FakeDispatcher::default());
    let early = json!({"target": TARGET, "image_digest": d1(), "source_sha": source_sha,
        "verification_revision": Uuid::now_v7().to_string()});
    let refused = approve_release(&slice.db.app, clock, slice.project, run, early).await;
    let Err(SignalError::Denied(ApprovalDenial::NotQualified(reasons))) = refused else {
        panic!("L3: a decision before the smoke: {refused:?}");
    };
    assert_eq!(
        reasons,
        [Reason::MissingTests, Reason::MissingSmoke],
        "L3: only the checks are missing"
    );
    assert_nothing_approved(slice, &dispatcher, "L3").await;

    record_checks(slice, clock, run, source_sha).await;
    let subject = candidate_subject(&slice.db.app, clock.clone(), slice.project, run).await;
    assert_eq!(subject["image_digest"], d1(), "L4: the candidate digest");
    assert_eq!(
        subject["source_sha"], source_sha,
        "L4: the candidate commit"
    );

    let mut wrong = subject.clone();
    wrong["image_digest"] = json!(d0());
    let refused = approve_release(&slice.db.app, clock, slice.project, run, wrong).await;
    assert!(
        matches!(
            refused,
            Err(SignalError::Denied(ApprovalDenial::SubjectMismatch))
        ),
        "L5: another candidate: {refused:?}"
    );
    assert_nothing_approved(slice, &dispatcher, "L5").await;

    let approvals = PgReleaseApproval::new(slice.db.app.clone(), clock.clone());
    let request = claim_request(Uuid::now_v7(), &subject, "699");
    let refused = approvals
        .claim(&deploy_caller(slice.project), request)
        .await;
    assert!(
        matches!(
            refused,
            Err(GuardError::Denied(ClaimDenial::ApprovalNotFound))
        ),
        "L6: a claim without an approval: {refused:?}"
    );
    let engine = PgExecution::new(slice.db.app.clone(), clock.clone());
    let claim = within(
        "the claim of L6",
        engine.claim_next("deploy-worker", &ClaimConfig::default()),
    )
    .await
    .expect("claim");
    assert!(
        claim.is_none(),
        "L6: no step runs before the decision: {claim:?}"
    );
    assert_nothing_approved(slice, &dispatcher, "L6").await;

    approve_release(&slice.db.app, clock, slice.project, run, subject.clone())
        .await
        .expect("L7: the valid decision is accepted");
    let operation = format!("operation WHERE operation_key = '{run}:deploy:0'");
    for table in ["approval", "release_approval", operation.as_str()] {
        assert_eq!(count(&slice.db.admin, table).await, 1, "L7: {table}");
    }
    let approval_id: Uuid =
        sqlx::query_scalar("SELECT approval_id FROM olympus.release_approval WHERE run_id = $1")
            .bind(run.as_uuid())
            .fetch_one(&slice.db.admin)
            .await
            .expect("L7: the release approval");
    Approved {
        subject,
        approval_id,
        source_sha: source_sha.to_owned(),
        dispatcher,
    }
}
