use chrono::{Duration, Utc};
use olympus_core::{
    clock::Clock,
    ids::new_id,
    testing::{ManualClock, TestDb, fixtures::insert_ready_steps},
    workflow::timers::{TimerOutcome, fire_due},
};
use uuid::Uuid;

// A retry timer exercises the scheduler without depending on graph settlement.
async fn retry_fixture(count: usize) -> (TestDb, ManualClock, Vec<Uuid>) {
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(Utc::now());
    let steps = insert_ready_steps(&db, count, clock.now()).await;
    let mut ids = Vec::new();
    for (index, step) in steps.into_iter().enumerate() {
        sqlx::query("UPDATE olympus.step SET status='blocked' WHERE id=$1")
            .bind(step.0)
            .execute(&db.admin)
            .await
            .unwrap();
        let id = new_id();
        sqlx::query("INSERT INTO olympus.timer (id, project_id, run_id, step_id, kind, due_at, created_at) SELECT $1, project_id, run_id, id, 'retry', $2, $3 FROM olympus.step WHERE id=$4")
            .bind(id).bind(clock.now() + Duration::milliseconds(index as i64)).bind(clock.now()).bind(step.0)
            .execute(&db.admin).await.unwrap();
        ids.push(id);
    }
    (db, clock, ids)
}

#[tokio::test]
async fn timer_not_due_does_not_fire() {
    let (db, clock, _) = retry_fixture(1).await;
    clock.advance(Duration::milliseconds(-1));
    assert!(fire_due(&db.app, &clock, 100).await.unwrap().is_empty());
    clock.advance(Duration::milliseconds(1));
    assert_eq!(fire_due(&db.app, &clock, 100).await.unwrap().len(), 1);
    assert!(fire_due(&db.app, &clock, 100).await.unwrap().is_empty());
}

#[tokio::test]
async fn concurrent_fire_due_fires_once() {
    let (db, clock, ids) = retry_fixture(1).await;
    let (a, b) = tokio::join!(
        fire_due(&db.app, &clock, 100),
        fire_due(&db.app, &clock, 100)
    );
    let results: Vec<_> = a.unwrap().into_iter().chain(b.unwrap()).collect();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].timer_id, ids[0]);
    assert!(matches!(results[0].outcome, TimerOutcome::Resumed));
    let (state, fired): (String, bool) =
        sqlx::query_as("SELECT state::text, fired_at IS NOT NULL FROM olympus.timer WHERE id=$1")
            .bind(ids[0])
            .fetch_one(&db.admin)
            .await
            .unwrap();
    assert_eq!((state.as_str(), fired), ("fired", true));
}

#[tokio::test]
async fn locked_timer_is_skipped_and_limit_bounds_candidates() {
    let (db, clock, ids) = retry_fixture(2).await;
    clock.advance(Duration::milliseconds(2));
    let mut lock = db.admin.begin().await.unwrap();
    sqlx::query("SELECT id FROM olympus.timer WHERE id=$1 FOR UPDATE")
        .bind(ids[0])
        .fetch_one(&mut *lock)
        .await
        .unwrap();
    let first = tokio::time::timeout(
        std::time::Duration::from_secs(3),
        fire_due(&db.app, &clock, 1),
    )
    .await
    .expect("locked timer must be skipped")
    .unwrap();
    assert!(
        first.is_empty(),
        "limit applies to candidates, not successful fires"
    );
    lock.commit().await.unwrap();
    let next = fire_due(&db.app, &clock, 1).await.unwrap();
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].timer_id, ids[0]);
    let last = fire_due(&db.app, &clock, 1).await.unwrap();
    assert_eq!(last.len(), 1);
    assert_eq!(last[0].timer_id, ids[1]);
}

#[tokio::test]
async fn stale_timer_is_cancelled() {
    let (db, clock, ids) = retry_fixture(1).await;
    sqlx::query("UPDATE olympus.step SET status='ready' WHERE id=(SELECT step_id FROM olympus.timer WHERE id=$1)")
        .bind(ids[0]).execute(&db.admin).await.unwrap();
    let result = fire_due(&db.app, &clock, 100).await.unwrap();
    assert_eq!(result.len(), 1);
    assert!(matches!(result[0].outcome, TimerOutcome::Cancelled));
    let (state, fired): (String, bool) =
        sqlx::query_as("SELECT state::text, fired_at IS NOT NULL FROM olympus.timer WHERE id=$1")
            .bind(ids[0])
            .fetch_one(&db.admin)
            .await
            .unwrap();
    assert_eq!((state.as_str(), fired), ("cancelled", false));
}

#[tokio::test]
async fn fire_due_rejects_invalid_limits() {
    let (db, clock, _) = retry_fixture(0).await;
    for limit in [0, -1, 501] {
        assert!(matches!(
            fire_due(&db.app, &clock, limit).await,
            Err(olympus_core::workflow::timers::TimerError::InvalidLimit)
        ));
    }
}

#[tokio::test]
async fn cancel_with_no_claimed_step_finishes_immediately() {
    use olympus_core::{
        domain::actor::Actor,
        ids::RunId,
        workflow::cancel::{CancelOutcome, cancel_run},
    };
    let (db, clock, ids) = retry_fixture(1).await;
    let run: Uuid = sqlx::query_scalar("SELECT run_id FROM olympus.timer WHERE id=$1")
        .bind(ids[0])
        .fetch_one(&db.admin)
        .await
        .unwrap();
    let outcome = cancel_run(&db.app, &clock, RunId(run), &Actor::System, "requested")
        .await
        .unwrap();
    assert!(matches!(
        outcome,
        CancelOutcome::Requested { cancelling: false }
    ));
    let state: (String, bool) =
        sqlx::query_as("SELECT status::text, finished_at IS NOT NULL FROM olympus.run WHERE id=$1")
            .bind(run)
            .fetch_one(&db.admin)
            .await
            .unwrap();
    assert_eq!((state.0.as_str(), state.1), ("cancelled", true));
    let (step, timer): (String, String) = sqlx::query_as("SELECT s.status::text,t.state::text FROM olympus.timer t JOIN olympus.step s ON s.id=t.step_id WHERE t.id=$1").bind(ids[0]).fetch_one(&db.admin).await.unwrap();
    assert_eq!((step.as_str(), timer.as_str()), ("cancelled", "cancelled"));
    assert!(matches!(
        cancel_run(&db.app, &clock, RunId(run), &Actor::System, "requested")
            .await
            .unwrap(),
        CancelOutcome::AlreadyTerminal
    ));
}

#[tokio::test]
async fn cancel_deadline_forces_cancelled() {
    use olympus_core::{
        domain::actor::Actor,
        storage::claims::{ClaimConfig, ClaimError, ClaimRef, claim_next, heartbeat},
        workflow::cancel::{CancelOutcome, cancel_run, enforce_deadlines},
    };
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(Utc::now());
    insert_ready_steps(&db, 1, clock.now()).await;
    let cfg = ClaimConfig::default();
    let claim = claim_next(&db.app, &clock, "cancel-test", &cfg)
        .await
        .unwrap()
        .unwrap();
    let reference = ClaimRef {
        step_id: claim.step_id,
        fencing_token: claim.fencing_token,
    };
    assert!(matches!(
        cancel_run(&db.app, &clock, claim.run_id, &Actor::System, "stop")
            .await
            .unwrap(),
        CancelOutcome::Requested { cancelling: true }
    ));
    assert!(
        heartbeat(&db.app, &clock, &reference, &cfg)
            .await
            .unwrap()
            .cancel_requested
    );
    clock.advance(Duration::milliseconds(59_999));
    assert!(enforce_deadlines(&db.app, &clock).await.unwrap().is_empty());
    clock.advance(Duration::milliseconds(1));
    assert_eq!(
        enforce_deadlines(&db.app, &clock).await.unwrap(),
        vec![claim.run_id]
    );
    let state: (String, String, String) = sqlx::query_as("SELECT r.status::text,s.status::text,a.status::text FROM olympus.run r JOIN olympus.step s ON s.run_id=r.id JOIN olympus.attempt a ON a.step_id=s.id WHERE s.id=$1").bind(claim.step_id.0).fetch_one(&db.admin).await.unwrap();
    assert_eq!(
        (state.0.as_str(), state.1.as_str(), state.2.as_str()),
        ("cancelled", "cancelled", "cancelled")
    );
    assert!(matches!(
        heartbeat(&db.app, &clock, &reference, &cfg).await,
        Err(ClaimError::Stale { .. })
    ));
}
