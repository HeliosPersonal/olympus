//! AC-11 agent slot cap and semantics filter of the claim path (rust-core T11).

// reason: test code may read the wall clock
#![allow(clippy::disallowed_methods)]

use std::sync::Arc;

use chrono::{DateTime, Utc};
use olympus_app::capacity::{AgentCap, CapacityControl, CapacityError};
use olympus_domain::{clock::Clock, domain::actor::Actor};
use olympus_postgres::{
    PgCapacity,
    storage::claims::{ClaimConfig, ClaimError, claim_next},
};
use olympus_testkit::{ManualClock, TestDb, fixtures::insert_ready_steps};

fn test_clock() -> Arc<ManualClock> {
    let now = DateTime::from_timestamp_micros(Utc::now().timestamp_micros())
        .expect("current time fits PostgreSQL precision");
    Arc::new(ManualClock::new(now))
}

async fn audits(db: &TestDb) -> Vec<(String, serde_json::Value)> {
    sqlx::query_as("SELECT actor, payload FROM olympus.audit_event WHERE event_name='capacity.agent_jobs.changed' ORDER BY seq")
        .fetch_all(&db.admin)
        .await
        .expect("read the capacity audit events")
}

async fn row(db: &TestDb) -> (i32, String) {
    sqlx::query_as("SELECT max_active, updated_by FROM olympus.capacity WHERE scope='agent_jobs'")
        .fetch_one(&db.admin)
        .await
        .expect("read the capacity row")
}

#[tokio::test]
async fn set_max_active_validates_and_audits() {
    let db = TestDb::fresh().await;
    let capacity = PgCapacity::new(db.app.clone(), test_clock());
    assert_eq!(row(&db).await, (1000, "migration".into()));
    assert_eq!(
        capacity.agent_cap().await.unwrap(),
        AgentCap {
            max_active: 1000,
            active: 0
        }
    );
    for value in [-1, 1001] {
        let result = capacity.set_max_active(&Actor::System, value).await;
        assert!(
            matches!(result, Err(CapacityError::OutOfRange(v)) if v == value),
            "{value}: {result:?}"
        );
    }
    assert!(audits(&db).await.is_empty());
    assert_eq!(row(&db).await, (1000, "migration".into()));

    let actor = Actor::Machine("tester".into());
    assert_eq!(capacity.set_max_active(&actor, 6).await.unwrap(), 1000);
    assert_eq!(row(&db).await, (6, "machine:tester".into()));
    assert_eq!(
        audits(&db).await,
        vec![(
            "machine:tester".into(),
            serde_json::json!({"schema_version":1,"old":1000,"new":6})
        )]
    );
    assert_eq!(capacity.set_max_active(&actor, 0).await.unwrap(), 6);
    assert_eq!(capacity.set_max_active(&actor, 1000).await.unwrap(), 0);
}

#[tokio::test]
async fn claim_next_never_exceeds_cap_under_race() {
    let db = TestDb::fresh().await;
    db.app.close().await;
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(16)
        .connect(&db.url_for("olympus_app", &db.name))
        .await
        .expect("connect the racing pool");
    let clock = test_clock();
    insert_ready_steps(&db, 16, clock.now()).await;
    let capacity = PgCapacity::new(pool.clone(), clock.clone());
    capacity.set_max_active(&Actor::System, 3).await.unwrap();

    let barrier = Arc::new(tokio::sync::Barrier::new(16));
    let mut racers = tokio::task::JoinSet::new();
    for index in 0..16 {
        let (pool, clock, barrier) = (pool.clone(), clock.clone(), barrier.clone());
        racers.spawn(async move {
            barrier.wait().await;
            claim_next(
                &pool,
                clock.as_ref(),
                &format!("racer-{index}"),
                &ClaimConfig::default(),
            )
            .await
        });
    }
    let mut claims = 0;
    while let Some(result) = racers.join_next().await {
        claims += usize::from(result.unwrap().unwrap().is_some());
    }
    assert_eq!(claims, 3);
    assert_eq!(capacity.agent_cap().await.unwrap().active, 3);
}

#[tokio::test]
async fn cap_zero_still_claims_uncapped_kinds() {
    let db = TestDb::fresh().await;
    let clock = test_clock();
    let ids = insert_ready_steps(&db, 7, clock.now()).await;
    let kinds = ["agent", "llm", "operation", "join", "gate", "human", "wait"];
    for (id, kind) in ids.iter().zip(kinds) {
        sqlx::query("UPDATE olympus.step SET node_kind=$2::olympus.node_kind WHERE id=$1")
            .bind(id.0)
            .bind(kind)
            .execute(&db.admin)
            .await
            .unwrap();
    }
    let capacity = PgCapacity::new(db.app.clone(), clock.clone());
    capacity.set_max_active(&Actor::System, 0).await.unwrap();
    let cfg = ClaimConfig::default();
    let mut claimed = std::collections::HashSet::new();
    while let Some(claim) = claim_next(&db.app, clock.as_ref(), "worker", &cfg)
        .await
        .unwrap()
    {
        claimed.insert(claim.step_id);
    }
    assert_eq!(claimed, ids[3..].iter().copied().collect());
    assert_eq!(capacity.agent_cap().await.unwrap().active, 0);
}

#[tokio::test]
async fn claim_skips_unsupported_version() {
    let db = TestDb::fresh().await;
    let clock = test_clock();
    let ids = insert_ready_steps(&db, 1, clock.now()).await;
    let supporting = |supported: Vec<i32>| ClaimConfig {
        supported_semantics: supported,
        ..ClaimConfig::default()
    };
    assert_eq!(ClaimConfig::default().supported_semantics, vec![1]);
    assert!(matches!(
        claim_next(&db.app, clock.as_ref(), "worker", &supporting(vec![])).await,
        Err(ClaimError::InvalidConfig(_))
    ));
    assert!(
        claim_next(&db.app, clock.as_ref(), "worker", &supporting(vec![2, 3]))
            .await
            .unwrap()
            .is_none()
    );
    let claim = claim_next(&db.app, clock.as_ref(), "worker", &supporting(vec![1, 2]))
        .await
        .unwrap()
        .expect("a supported version is claimed");
    assert_eq!(claim.step_id, ids[0]);
}
