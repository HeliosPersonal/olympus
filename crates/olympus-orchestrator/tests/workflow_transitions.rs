use chrono::{Duration, Utc};
use olympus_core::{
    clock::Clock,
    domain::actor::Actor,
    storage::claims::{claim_next, reclaim_expired, ClaimConfig, ClaimRef},
    testing::{fixtures::insert_ready_steps, ManualClock, TestDb},
    workflow::{
        receipts::{ArtifactRef, StepReceipt, StepResult},
        transitions::{
            commit_result, commit_result_with_failpoint, CommitError, CommitFailpoint,
            CommitOutcome,
        },
    },
};

fn receipt(claim: ClaimRef, result: StepResult) -> StepReceipt {
    StepReceipt {
        claim,
        result,
        artifacts: Vec::<ArtifactRef>::new(),
        detail: serde_json::json!({}),
    }
}

#[tokio::test]
async fn duplicate_completion_is_noop() {
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(Utc::now());
    insert_ready_steps(&db, 1, clock.now()).await;
    let c = claim_next(&db.app, &clock, "worker", &ClaimConfig::default())
        .await
        .unwrap()
        .unwrap();
    let reference = ClaimRef {
        step_id: c.step_id,
        fencing_token: c.fencing_token,
    };
    let first = commit_result(
        &db.app,
        &clock,
        &Actor::System,
        receipt(reference.clone(), StepResult::Succeeded),
    )
    .await
    .unwrap();
    let second = commit_result(
        &db.app,
        &clock,
        &Actor::System,
        receipt(reference, StepResult::Succeeded),
    )
    .await
    .unwrap();
    let CommitOutcome::Committed { receipt_id, .. } = first else {
        panic!("first commit must succeed")
    };
    assert!(matches!(second, CommitOutcome::Duplicate { receipt_id: id } if id == receipt_id));
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.step_receipt")
        .fetch_one(&db.admin)
        .await
        .unwrap();
    assert_eq!(count, 1);
}

#[tokio::test]
async fn duplicate_with_different_outcome_conflicts() {
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(Utc::now());
    insert_ready_steps(&db, 1, clock.now()).await;
    let c = claim_next(&db.app, &clock, "worker", &ClaimConfig::default())
        .await
        .unwrap()
        .unwrap();
    let reference = ClaimRef {
        step_id: c.step_id,
        fencing_token: c.fencing_token,
    };
    commit_result(
        &db.app,
        &clock,
        &Actor::System,
        receipt(reference.clone(), StepResult::Succeeded),
    )
    .await
    .unwrap();
    assert!(matches!(
        commit_result(
            &db.app,
            &clock,
            &Actor::System,
            receipt(
                reference,
                StepResult::Rejected {
                    reason: "different".into()
                }
            )
        )
        .await,
        Err(CommitError::Conflict)
    ));
}

#[tokio::test]
async fn stale_receipt_is_rejected() {
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(Utc::now());
    insert_ready_steps(&db, 1, clock.now()).await;
    let cfg = ClaimConfig::default();
    let c = claim_next(&db.app, &clock, "worker", &cfg)
        .await
        .unwrap()
        .unwrap();
    let reference = ClaimRef {
        step_id: c.step_id,
        fencing_token: c.fencing_token,
    };
    clock.advance(Duration::milliseconds(30_001));
    reclaim_expired(&db.app, &clock, "reclaimer", &cfg)
        .await
        .unwrap();
    claim_next(&db.app, &clock, "other", &cfg)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(
        commit_result(
            &db.app,
            &clock,
            &Actor::System,
            receipt(reference, StepResult::Succeeded)
        )
        .await
        .unwrap(),
        CommitOutcome::Stale
    ));
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.step_receipt")
        .fetch_one(&db.admin)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn failpoint_rolls_back_everything() {
    for failpoint in [
        CommitFailpoint::AfterReceipt,
        CommitFailpoint::AfterDependents,
        CommitFailpoint::BeforeCommit,
    ] {
        let db = TestDb::fresh().await;
        let clock = ManualClock::new(Utc::now());
        insert_ready_steps(&db, 1, clock.now()).await;
        let c = claim_next(&db.app, &clock, "worker", &ClaimConfig::default())
            .await
            .unwrap()
            .unwrap();
        let reference = ClaimRef {
            step_id: c.step_id,
            fencing_token: c.fencing_token,
        };
        assert!(commit_result_with_failpoint(
            &db.app,
            &clock,
            &Actor::System,
            receipt(reference.clone(), StepResult::Succeeded),
            failpoint
        )
        .await
        .is_err());
        let state: (String, i64) =
            sqlx::query_as("SELECT status::text, fencing_token FROM olympus.step WHERE id=$1")
                .bind(c.step_id.0)
                .fetch_one(&db.admin)
                .await
                .unwrap();
        assert_eq!(state, ("claimed".into(), c.fencing_token));
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.step_receipt")
            .fetch_one(&db.admin)
            .await
            .unwrap();
        assert_eq!(count, 0);
        assert!(matches!(
            commit_result(
                &db.app,
                &clock,
                &Actor::System,
                receipt(reference, StepResult::Succeeded)
            )
            .await
            .unwrap(),
            CommitOutcome::Committed { .. }
        ));
    }
}
