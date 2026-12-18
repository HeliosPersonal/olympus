use chrono::{Duration, Utc};
use olympus_core::{
    clock::Clock,
    domain::status::{AttemptStatus, StepStatus},
    storage::claims::{
        ClaimConfig, ClaimError, ClaimRef, claim_next, finish_claim, heartbeat, reclaim_expired,
        require_current,
    },
    testing::{ManualClock, TestDb, fixtures::insert_ready_steps},
};

#[tokio::test]
async fn fencing_token_increases_per_claim() {
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(Utc::now());
    let ids = insert_ready_steps(&db, 1, clock.now()).await;
    let cfg = ClaimConfig::default();
    for token in 1..=3 {
        let claim = claim_next(&db.app, &clock, "worker", &cfg)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(claim.step_id, ids[0]);
        assert_eq!(claim.fencing_token, token);
        if token < 3 {
            clock.advance(Duration::milliseconds(30_001));
            assert_eq!(
                reclaim_expired(&db.app, &clock, "reclaimer", &cfg)
                    .await
                    .unwrap(),
                ids
            );
        }
    }
}

#[tokio::test]
async fn heartbeat_after_reclaim_is_stale() {
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(Utc::now());
    insert_ready_steps(&db, 1, clock.now()).await;
    let cfg = ClaimConfig::default();
    let claim = claim_next(&db.app, &clock, "worker", &cfg)
        .await
        .unwrap()
        .unwrap();
    let reference = ClaimRef {
        step_id: claim.step_id,
        fencing_token: claim.fencing_token,
    };
    clock.advance(Duration::milliseconds(30_001));
    assert!(matches!(
        heartbeat(&db.app, &clock, &reference, &cfg).await,
        Err(ClaimError::LeaseExpired)
    ));
    reclaim_expired(&db.app, &clock, "reclaimer", &cfg)
        .await
        .unwrap();
    assert!(matches!(
        heartbeat(&db.app, &clock, &reference, &cfg).await,
        Err(ClaimError::Stale { .. })
    ));
}

#[tokio::test]
async fn stale_attempt_cannot_finish() {
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(Utc::now());
    insert_ready_steps(&db, 1, clock.now()).await;
    let cfg = ClaimConfig::default();
    let first = claim_next(&db.app, &clock, "first", &cfg)
        .await
        .unwrap()
        .unwrap();
    let old = ClaimRef {
        step_id: first.step_id,
        fencing_token: first.fencing_token,
    };
    clock.advance(Duration::milliseconds(30_001));
    let mut conn = db.app.acquire().await.unwrap();
    assert!(require_current(&mut conn, &old).await.is_ok());
    reclaim_expired(&db.app, &clock, "reclaimer", &cfg)
        .await
        .unwrap();
    let second = claim_next(&db.app, &clock, "second", &cfg)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(
        require_current(&mut conn, &old).await,
        Err(ClaimError::Stale { .. })
    ));
    assert!(matches!(
        finish_claim(
            &mut conn,
            &clock,
            &old,
            StepStatus::Succeeded,
            AttemptStatus::Succeeded
        )
        .await,
        Err(ClaimError::Stale { .. })
    ));
    let current = ClaimRef {
        step_id: second.step_id,
        fencing_token: second.fencing_token,
    };
    finish_claim(
        &mut conn,
        &clock,
        &current,
        StepStatus::Succeeded,
        AttemptStatus::Succeeded,
    )
    .await
    .unwrap();
}

#[test]
fn claim_config_validation() {
    let mut cfg = ClaimConfig {
        lease_ms: 4_999,
        ..ClaimConfig::default()
    };
    assert!(cfg.validate().is_err());
    cfg = ClaimConfig::default();
    cfg.heartbeat_ms = cfg.lease_ms / 3 + 1;
    assert!(cfg.validate().is_err());
    cfg = ClaimConfig::default();
    cfg.reclaim_batch = 501;
    assert!(cfg.validate().is_err());
}
