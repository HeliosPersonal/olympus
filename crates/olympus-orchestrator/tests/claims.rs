// reason: test code may read the environment and the wall clock
#![allow(clippy::disallowed_methods)]
use chrono::{Duration, Utc};
use olympus_domain::{clock::Clock, domain::status::AttemptStatus, domain::status::StepStatus};
use olympus_postgres::{
    storage::claims::ClaimConfig, storage::claims::ClaimError, storage::claims::ClaimRef,
    storage::claims::claim_next, storage::claims::finish_claim, storage::claims::heartbeat,
    storage::claims::reclaim_expired, storage::claims::require_current,
};
use olympus_testkit::{ManualClock, TestDb, fixtures::insert_ready_steps};

fn test_now() -> chrono::DateTime<Utc> {
    chrono::DateTime::from_timestamp_micros(Utc::now().timestamp_micros())
        .expect("current time fits PostgreSQL precision")
}

#[tokio::test]
async fn fencing_token_increases_per_claim() {
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(test_now());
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
            let persisted: (String, i64) =
                sqlx::query_as("SELECT status::text, fencing_token FROM olympus.step WHERE id=$1")
                    .bind(ids[0].0)
                    .fetch_one(&db.admin)
                    .await
                    .unwrap();
            assert_eq!(persisted, ("ready".into(), token));
        }
    }
}

#[tokio::test]
async fn heartbeat_after_reclaim_is_stale() {
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(test_now());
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
    let clock = ManualClock::new(test_now());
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
    let state: (String, i64, String, i32) = sqlx::query_as("SELECT s.status::text, s.fencing_token, a.status::text, a.attempt_no FROM olympus.step s JOIN olympus.attempt a ON a.id=$2 WHERE s.id=$1").bind(second.step_id.0).bind(second.attempt_id.0).fetch_one(&db.admin).await.unwrap();
    assert_eq!(state, ("claimed".into(), 2, "started".into(), 2));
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

async fn extra_pool(db: &TestDb, max: u32) -> sqlx::PgPool {
    sqlx::postgres::PgPoolOptions::new()
        .max_connections(max)
        .connect(&db.url_for("olympus_app", &db.name))
        .await
        .expect("connect test worker pool")
}

#[tokio::test]
async fn two_pools_claim_each_step_once() {
    let db = TestDb::fresh().await;
    let clock = std::sync::Arc::new(ManualClock::new(test_now()));
    let ids = insert_ready_steps(&db, 50, clock.now()).await;
    // The connection limit of the application role counts every test database of the cluster, so
    // the pools leave room for the tests that run beside this one.
    let pools = [extra_pool(&db, 5).await, extra_pool(&db, 5).await];
    let mut tasks = tokio::task::JoinSet::new();
    for (index, pool) in pools.iter().enumerate() {
        for _ in 0..16 {
            let pool = pool.clone();
            let clock = clock.clone();
            tasks.spawn(async move {
                let mut claims = Vec::new();
                loop {
                    let claimed = claim_next(
                        &pool,
                        clock.as_ref(),
                        &format!("worker-{index}"),
                        &ClaimConfig::default(),
                    )
                    .await;
                    match claimed {
                        Ok(Some(claim)) => claims.push((claim.step_id, claim.fencing_token)),
                        Ok(None) => break,
                        // 32 claimers queue on one capacity row. A slow database makes one wait
                        // past the claim timeout, and a worker then polls again.
                        Err(ClaimError::Timeout) => {}
                        Err(error) => panic!("claim: {error}"),
                    }
                }
                claims
            });
        }
    }
    let mut claims = Vec::new();
    while let Some(result) = tasks.join_next().await {
        claims.extend(result.unwrap());
    }
    assert_eq!(claims.len(), 50);
    assert!(claims.iter().all(|(_, token)| *token == 1));
    let unique: std::collections::HashSet<_> = claims.into_iter().map(|(id, _)| id).collect();
    assert_eq!(unique.len(), 50);
    assert!(ids.iter().all(|id| unique.contains(id)));
}

#[tokio::test]
async fn claim_transaction_obeys_timeouts() {
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(test_now());
    insert_ready_steps(&db, 1, clock.now()).await;
    let mut locked = db.admin.begin().await.unwrap();
    sqlx::query("LOCK TABLE olympus.step IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *locked)
        .await
        .unwrap();
    let start = std::time::Instant::now();
    assert!(matches!(
        claim_next(&db.app, &clock, "worker", &ClaimConfig::default()).await,
        Err(ClaimError::Timeout)
    ));
    let elapsed = start.elapsed();
    eprintln!("claim timeout elapsed: {elapsed:?}");
    assert!(
        (std::time::Duration::from_millis(800)..=std::time::Duration::from_secs(3))
            .contains(&elapsed)
    );
    locked.rollback().await.unwrap();
}

#[tokio::test]
async fn claim_skips_locked_rows() {
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(test_now());
    let ids = insert_ready_steps(&db, 2, clock.now()).await;
    let mut locked = db.admin.begin().await.unwrap();
    sqlx::query("SELECT id FROM olympus.step WHERE id = $1 FOR UPDATE")
        .bind(ids[0].0)
        .execute(&mut *locked)
        .await
        .unwrap();
    let claim = tokio::time::timeout(
        std::time::Duration::from_millis(500),
        claim_next(&db.app, &clock, "worker", &ClaimConfig::default()),
    )
    .await
    .unwrap()
    .unwrap()
    .unwrap();
    assert_eq!(claim.step_id, ids[1]);
    locked.rollback().await.unwrap();
}

#[tokio::test]
async fn claim_sets_lease() {
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(test_now());
    insert_ready_steps(&db, 1, clock.now()).await;
    let claim = claim_next(&db.app, &clock, "worker", &ClaimConfig::default())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(claim.lease_expires_at, clock.now() + Duration::seconds(30));
    let attempt: (String, i64) =
        sqlx::query_as("SELECT status::text, fencing_token FROM olympus.attempt WHERE id=$1")
            .bind(claim.attempt_id.0)
            .fetch_one(&db.admin)
            .await
            .unwrap();
    assert_eq!(attempt, ("started".into(), 1));
    let history: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.execution_history WHERE step_id=$1 AND event_name='workflow.step.claimed'").bind(claim.step_id.0).fetch_one(&db.admin).await.unwrap();
    assert_eq!(history, 1);
}

#[tokio::test]
async fn heartbeat_extends_current_lease() {
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(test_now());
    insert_ready_steps(&db, 1, clock.now()).await;
    let cfg = ClaimConfig::default();
    let claim = claim_next(&db.app, &clock, "worker", &cfg)
        .await
        .unwrap()
        .unwrap();
    clock.advance(Duration::seconds(10));
    let reference = ClaimRef {
        step_id: claim.step_id,
        fencing_token: claim.fencing_token,
    };
    let result = heartbeat(&db.app, &clock, &reference, &cfg).await.unwrap();
    assert_eq!(result.lease_expires_at, clock.now() + Duration::seconds(30));
    let leases: (chrono::DateTime<Utc>, chrono::DateTime<Utc>) = sqlx::query_as("SELECT s.lease_expires_at, a.lease_expires_at FROM olympus.step s JOIN olympus.attempt a ON a.step_id=s.id WHERE a.id=$1").bind(claim.attempt_id.0).fetch_one(&db.admin).await.unwrap();
    assert_eq!(leases, (result.lease_expires_at, result.lease_expires_at));
}

#[tokio::test]
async fn heartbeat_with_old_token_is_stale() {
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(test_now());
    insert_ready_steps(&db, 1, clock.now()).await;
    let cfg = ClaimConfig::default();
    let first = claim_next(&db.app, &clock, "first", &cfg)
        .await
        .unwrap()
        .unwrap();
    clock.advance(Duration::milliseconds(30_001));
    reclaim_expired(&db.app, &clock, "reclaimer", &cfg)
        .await
        .unwrap();
    claim_next(&db.app, &clock, "second", &cfg)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(
        heartbeat(
            &db.app,
            &clock,
            &ClaimRef {
                step_id: first.step_id,
                fencing_token: first.fencing_token
            },
            &cfg
        )
        .await,
        Err(ClaimError::Stale { .. })
    ));
}

#[test]
fn worker_id_has_expected_format() {
    let id = olympus_orchestrator::queue::new_worker_id();
    let parts: Vec<_> = id.split(':').collect();
    assert_eq!(parts.len(), 3);
    assert!(!parts[0].is_empty());
    assert!(parts[1].parse::<u32>().is_ok());
    let uuid = uuid::Uuid::parse_str(parts[2]).unwrap();
    assert_eq!(uuid.get_version_num(), 7);
}

#[tokio::test]
async fn poll_once_claims_one_step_or_none() {
    let db = TestDb::fresh().await;
    let clock = std::sync::Arc::new(ManualClock::new(test_now()));
    insert_ready_steps(&db, 1, clock.now()).await;
    let worker = olympus_orchestrator::queue::QueueWorker {
        queue: std::sync::Arc::new(olympus_postgres::PgExecution::new(
            db.app.clone(),
            clock.clone(),
        )),
        worker_id: "worker".into(),
        cfg: ClaimConfig::default(),
    };
    assert!(worker.poll_once().await.unwrap().is_some());
    assert!(worker.poll_once().await.unwrap().is_none());
}

#[tokio::test]
async fn lease_guard_renews_lease() {
    let db = TestDb::fresh().await;
    let clock = std::sync::Arc::new(ManualClock::new(test_now()));
    insert_ready_steps(&db, 1, clock.now()).await;
    let worker = olympus_orchestrator::queue::QueueWorker {
        queue: std::sync::Arc::new(olympus_postgres::PgExecution::new(
            db.app.clone(),
            clock.clone(),
        )),
        worker_id: "worker".into(),
        cfg: ClaimConfig {
            heartbeat_ms: 50,
            ..ClaimConfig::default()
        },
    };
    let claim = worker.poll_once().await.unwrap().unwrap();
    let _guard = worker.start_heartbeat(&claim);
    let mut previous = claim.lease_expires_at;
    let mut changes = 0;
    for _ in 0..20 {
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        clock.advance(Duration::seconds(1));
        let current: chrono::DateTime<Utc> =
            sqlx::query_scalar("SELECT lease_expires_at FROM olympus.step WHERE id=$1")
                .bind(claim.step_id.0)
                .fetch_one(&db.admin)
                .await
                .unwrap();
        if current > previous {
            changes += 1;
            previous = current;
        }
    }
    assert!(changes >= 2, "observed {changes} renewals");
}

#[tokio::test]
async fn lease_guard_lost_is_cancelled_on_stale() {
    let db = TestDb::fresh().await;
    let clock = std::sync::Arc::new(ManualClock::new(test_now()));
    insert_ready_steps(&db, 1, clock.now()).await;
    let worker = olympus_orchestrator::queue::QueueWorker {
        queue: std::sync::Arc::new(olympus_postgres::PgExecution::new(
            db.app.clone(),
            clock.clone(),
        )),
        worker_id: "worker".into(),
        cfg: ClaimConfig {
            heartbeat_ms: 50,
            ..ClaimConfig::default()
        },
    };
    let claim = worker.poll_once().await.unwrap().unwrap();
    let guard = worker.start_heartbeat(&claim);
    clock.advance(Duration::milliseconds(30_001));
    // The running heartbeat takes FOR UPDATE on the step, and reclaim_expired
    // uses FOR UPDATE SKIP LOCKED, so a reclaim that overlaps a heartbeat tick
    // skips the step. Retry until the lock is released and the step is reclaimed.
    let mut reclaimed = Vec::new();
    for _ in 0..100 {
        reclaimed = reclaim_expired(&db.app, clock.as_ref(), "reclaimer", &worker.cfg)
            .await
            .unwrap();
        if !reclaimed.is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert!(
        !reclaimed.is_empty(),
        "reclaim_expired never reclaimed the step after 100 attempts while the heartbeat held its lock"
    );
    // The old heartbeat can also hold the step lock when the new worker tries to claim it.
    let next = tokio::time::timeout(std::time::Duration::from_millis(500), async {
        loop {
            if let Some(next) = claim_next(&db.app, clock.as_ref(), "other", &worker.cfg)
                .await
                .expect("claim a ready step")
            {
                break next;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("claim the reclaimed step");
    assert_eq!(next.step_id, claim.step_id);
    tokio::time::timeout(
        std::time::Duration::from_millis(500),
        guard.lost().cancelled(),
    )
    .await
    .expect("lost lease cancellation");
}

#[tokio::test]
async fn claims_child_claim_and_hang() {
    if std::env::var_os("OLYMPUS_CLAIM_CHILD").is_none() {
        return;
    }
    let url = std::env::var("OLYMPUS_CLAIM_CHILD_URL").unwrap();
    let instant =
        chrono::DateTime::parse_from_rfc3339(&std::env::var("OLYMPUS_CLAIM_CHILD_CLOCK").unwrap())
            .unwrap()
            .with_timezone(&Utc);
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(2)
        .connect(&url)
        .await
        .unwrap();
    claim_next(
        &pool,
        &ManualClock::new(instant),
        "child",
        &ClaimConfig::default(),
    )
    .await
    .unwrap()
    .unwrap();
    std::future::pending::<()>().await;
}

#[tokio::test]
async fn killed_process_leaves_step_reclaimable() {
    use nix::{
        sys::signal::{Signal, kill},
        unistd::Pid,
    };
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(test_now());
    let ids = insert_ready_steps(&db, 1, clock.now()).await;
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "claims_child_claim_and_hang", "--nocapture"])
        .env("OLYMPUS_CLAIM_CHILD", "1")
        .env(
            "OLYMPUS_CLAIM_CHILD_URL",
            db.url_for("olympus_app", &db.name),
        )
        .env("OLYMPUS_CLAIM_CHILD_CLOCK", clock.now().to_rfc3339())
        .spawn()
        .unwrap();
    let wait = async {
        loop {
            let status: String =
                sqlx::query_scalar("SELECT status::text FROM olympus.step WHERE id=$1")
                    .bind(ids[0].0)
                    .fetch_one(&db.admin)
                    .await
                    .unwrap();
            if status == "claimed" {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    };
    if tokio::time::timeout(std::time::Duration::from_secs(5), wait)
        .await
        .is_err()
    {
        let _ = child.kill();
        let _ = child.wait();
        panic!("child did not claim");
    }
    kill(Pid::from_raw(child.id() as i32), Signal::SIGKILL).unwrap();
    child.wait().unwrap();
    clock.advance(Duration::milliseconds(30_001));
    let cfg = ClaimConfig::default();
    assert_eq!(
        reclaim_expired(&db.app, &clock, "reclaimer", &cfg)
            .await
            .unwrap(),
        ids
    );
    assert_eq!(
        claim_next(&db.app, &clock, "second", &cfg)
            .await
            .unwrap()
            .unwrap()
            .fencing_token,
        2
    );
}

#[tokio::test]
async fn crashed_worker_step_is_reclaimed() {
    let db = TestDb::fresh().await;
    let clock = std::sync::Arc::new(ManualClock::new(test_now()));
    let ids = insert_ready_steps(&db, 1, clock.now()).await;
    let pool = extra_pool(&db, 2).await;
    let task_clock = clock.clone();
    let task = tokio::spawn(async move {
        claim_next(
            &pool,
            task_clock.as_ref(),
            "crashed",
            &ClaimConfig::default(),
        )
        .await
        .unwrap()
        .unwrap();
        std::future::pending::<()>().await;
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let status: String =
                sqlx::query_scalar("SELECT status::text FROM olympus.step WHERE id=$1")
                    .bind(ids[0].0)
                    .fetch_one(&db.admin)
                    .await
                    .unwrap();
            if status == "claimed" {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("worker did not claim within five seconds");
    task.abort();
    let _ = task.await;
    clock.advance(Duration::milliseconds(30_001));
    let cfg = ClaimConfig::default();
    assert_eq!(
        reclaim_expired(&db.app, clock.as_ref(), "reclaimer", &cfg)
            .await
            .unwrap(),
        ids
    );
    let state: (String, String) = sqlx::query_as("SELECT s.status::text, a.status::text FROM olympus.step s JOIN olympus.attempt a ON a.step_id=s.id WHERE s.id=$1").bind(ids[0].0).fetch_one(&db.admin).await.unwrap();
    assert_eq!(state, ("ready".into(), "abandoned".into()));
    let history: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.execution_history WHERE step_id=$1 AND event_name='workflow.step.lease_expired' AND cause='lease_expired'").bind(ids[0].0).fetch_one(&db.admin).await.unwrap();
    assert_eq!(history, 1);
    assert_eq!(
        claim_next(&db.app, clock.as_ref(), "second", &cfg)
            .await
            .unwrap()
            .unwrap()
            .fencing_token,
        2
    );
}

#[tokio::test]
async fn heartbeat_after_expiry_is_rejected() {
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(test_now());
    insert_ready_steps(&db, 1, clock.now()).await;
    let cfg = ClaimConfig::default();
    let claim = claim_next(&db.app, &clock, "worker", &cfg)
        .await
        .unwrap()
        .unwrap();
    clock.advance(Duration::seconds(31));
    assert!(matches!(
        heartbeat(
            &db.app,
            &clock,
            &ClaimRef {
                step_id: claim.step_id,
                fencing_token: claim.fencing_token
            },
            &cfg
        )
        .await,
        Err(ClaimError::LeaseExpired)
    ));
    let lease: chrono::DateTime<Utc> =
        sqlx::query_scalar("SELECT lease_expires_at FROM olympus.step WHERE id=$1")
            .bind(claim.step_id.0)
            .fetch_one(&db.admin)
            .await
            .unwrap();
    assert_eq!(lease, claim.lease_expires_at);
}

#[tokio::test]
async fn late_result_before_reclaim_is_current() {
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(test_now());
    insert_ready_steps(&db, 1, clock.now()).await;
    let claim = claim_next(&db.app, &clock, "worker", &ClaimConfig::default())
        .await
        .unwrap()
        .unwrap();
    clock.advance(Duration::seconds(31));
    let mut conn = db.app.acquire().await.unwrap();
    let reference = ClaimRef {
        step_id: claim.step_id,
        fencing_token: claim.fencing_token,
    };
    require_current(&mut conn, &reference).await.unwrap();
    finish_claim(
        &mut conn,
        &clock,
        &reference,
        StepStatus::Succeeded,
        AttemptStatus::Succeeded,
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn active_agent_slots_counts_claimed_agent_steps_only() {
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(test_now());
    let ids = insert_ready_steps(&db, 3, clock.now()).await;
    sqlx::query("UPDATE olympus.step SET node_kind='join' WHERE id=$1")
        .bind(ids[1].0)
        .execute(&db.admin)
        .await
        .unwrap();
    sqlx::query("UPDATE olympus.step SET status='waiting' WHERE id=$1")
        .bind(ids[2].0)
        .execute(&db.admin)
        .await
        .unwrap();
    let cfg = ClaimConfig::default();
    assert!(
        claim_next(&db.app, &clock, "worker", &cfg)
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        claim_next(&db.app, &clock, "worker", &cfg)
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(
        olympus_postgres::storage::claims::active_agent_slots(&db.app)
            .await
            .unwrap(),
        1
    );
}

#[tokio::test]
async fn claim_filters_future_steps_kinds_and_non_running_runs() {
    use olympus_domain::domain::status::NodeKind;
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(test_now());
    let ids = insert_ready_steps(&db, 3, clock.now()).await;
    sqlx::query("UPDATE olympus.step SET available_at=$2 WHERE id=$1")
        .bind(ids[0].0)
        .bind(clock.now() + Duration::seconds(1))
        .execute(&db.admin)
        .await
        .unwrap();
    sqlx::query("UPDATE olympus.step SET node_kind='join' WHERE id=$1")
        .bind(ids[1].0)
        .execute(&db.admin)
        .await
        .unwrap();
    let cfg = ClaimConfig {
        kinds: vec![NodeKind::Agent],
        ..ClaimConfig::default()
    };
    sqlx::query("UPDATE olympus.run SET status='blocked' WHERE id=(SELECT run_id FROM olympus.step WHERE id=$1)").bind(ids[2].0).execute(&db.admin).await.unwrap();
    assert!(
        claim_next(&db.app, &clock, "worker", &cfg)
            .await
            .unwrap()
            .is_none()
    );
    sqlx::query("UPDATE olympus.run SET status='running' WHERE id=(SELECT run_id FROM olympus.step WHERE id=$1)").bind(ids[2].0).execute(&db.admin).await.unwrap();
    assert_eq!(
        claim_next(&db.app, &clock, "worker", &cfg)
            .await
            .unwrap()
            .unwrap()
            .step_id,
        ids[2]
    );
    assert!(
        claim_next(&db.app, &clock, "worker", &cfg)
            .await
            .unwrap()
            .is_none()
    );
    clock.advance(Duration::seconds(1));
    assert_eq!(
        claim_next(&db.app, &clock, "worker", &cfg)
            .await
            .unwrap()
            .unwrap()
            .step_id,
        ids[0]
    );
    assert!(
        claim_next(&db.app, &clock, "worker", &cfg)
            .await
            .unwrap()
            .is_none()
    );
    let join_cfg = ClaimConfig {
        kinds: vec![NodeKind::Join],
        ..ClaimConfig::default()
    };
    assert_eq!(
        claim_next(&db.app, &clock, "worker", &join_cfg)
            .await
            .unwrap()
            .unwrap()
            .step_id,
        ids[1]
    );
}

#[tokio::test]
async fn reclaim_respects_batch_and_records_exact_metadata() {
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(test_now());
    insert_ready_steps(&db, 3, clock.now()).await;
    let cfg = ClaimConfig {
        reclaim_batch: 2,
        ..ClaimConfig::default()
    };
    let mut claims = Vec::new();
    for _ in 0..3 {
        claims.push(
            claim_next(&db.app, &clock, "worker", &cfg)
                .await
                .unwrap()
                .unwrap(),
        );
    }
    let claim = &claims[0];
    let attempt: (i32, i32, i64, String, String, chrono::DateTime<Utc>) = sqlx::query_as("SELECT attempt_no, iteration, fencing_token, worker_id, status::text, lease_expires_at FROM olympus.attempt WHERE id=$1").bind(claim.attempt_id.0).fetch_one(&db.admin).await.unwrap();
    assert_eq!(
        attempt,
        (
            1,
            claim.iteration,
            1,
            "worker".into(),
            "started".into(),
            claim.lease_expires_at
        )
    );
    let history: (String, String, String, serde_json::Value) = sqlx::query_as("SELECT from_status, to_status, actor, payload FROM olympus.execution_history WHERE step_id=$1 AND event_name='workflow.step.claimed'").bind(claim.step_id.0).fetch_one(&db.admin).await.unwrap();
    assert_eq!(
        (&history.0[..], &history.1[..], &history.2[..]),
        ("ready", "claimed", "orchestrator:worker")
    );
    assert_eq!(history.3["schema_version"], 1);
    assert_eq!(history.3["fencing_token"], 1);
    assert_eq!(history.3["attempt_no"], 1);
    let expiry =
        chrono::DateTime::parse_from_rfc3339(history.3["lease_expires_at"].as_str().unwrap())
            .unwrap()
            .with_timezone(&Utc);
    assert_eq!(expiry, claim.lease_expires_at);
    clock.advance(Duration::milliseconds(30_001));
    let reclaimed = reclaim_expired(&db.app, &clock, "reclaimer", &cfg)
        .await
        .unwrap();
    assert_eq!(reclaimed.len(), 2);
    let remaining: i64 =
        sqlx::query_scalar("SELECT count(*) FROM olympus.step WHERE status='claimed'")
            .fetch_one(&db.admin)
            .await
            .unwrap();
    assert_eq!(remaining, 1);
    for id in reclaimed {
        let metadata: (String, Option<chrono::DateTime<Utc>>, String, String, String) = sqlx::query_as("SELECT a.status::text, a.finished_at, h.from_status, h.to_status, h.cause FROM olympus.attempt a JOIN olympus.execution_history h ON h.step_id=a.step_id WHERE a.step_id=$1 AND h.event_name='workflow.step.lease_expired'").bind(id.0).fetch_one(&db.admin).await.unwrap();
        assert_eq!(
            metadata,
            (
                "abandoned".into(),
                Some(clock.now()),
                "claimed".into(),
                "ready".into(),
                "lease_expired".into()
            )
        );
    }
    assert_eq!(
        reclaim_expired(&db.app, &clock, "reclaimer", &cfg)
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn heartbeat_and_reclaim_report_lock_timeout() {
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(test_now());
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
    let mut lock = db.admin.begin().await.unwrap();
    sqlx::query("LOCK TABLE olympus.step IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *lock)
        .await
        .unwrap();
    let started = std::time::Instant::now();
    assert!(matches!(
        heartbeat(&db.app, &clock, &reference, &cfg).await,
        Err(ClaimError::Timeout)
    ));
    assert!(
        (std::time::Duration::from_millis(800)..=std::time::Duration::from_secs(3))
            .contains(&started.elapsed())
    );
    clock.advance(Duration::seconds(31));
    let started = std::time::Instant::now();
    assert!(matches!(
        reclaim_expired(&db.app, &clock, "reclaimer", &cfg).await,
        Err(ClaimError::Timeout)
    ));
    assert!(
        (std::time::Duration::from_millis(800)..=std::time::Duration::from_secs(3))
            .contains(&started.elapsed())
    );
    lock.rollback().await.unwrap();
}

#[tokio::test]
async fn heartbeat_and_reclaim_report_statement_timeout() {
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(test_now());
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
    sqlx::query("CREATE FUNCTION olympus.test_slow_step() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN PERFORM pg_sleep(3); RETURN NEW; END $$").execute(&db.admin).await.unwrap();
    sqlx::query("CREATE TRIGGER test_slow_step BEFORE UPDATE ON olympus.step FOR EACH ROW EXECUTE FUNCTION olympus.test_slow_step()").execute(&db.admin).await.unwrap();
    let started = std::time::Instant::now();
    assert!(matches!(
        heartbeat(&db.app, &clock, &reference, &cfg).await,
        Err(ClaimError::Timeout)
    ));
    assert!(
        (std::time::Duration::from_millis(1800)..=std::time::Duration::from_secs(4))
            .contains(&started.elapsed())
    );
    clock.advance(Duration::seconds(31));
    let started = std::time::Instant::now();
    assert!(matches!(
        reclaim_expired(&db.app, &clock, "reclaimer", &cfg).await,
        Err(ClaimError::Timeout)
    ));
    assert!(
        (std::time::Duration::from_millis(1800)..=std::time::Duration::from_secs(4))
            .contains(&started.elapsed())
    );
}

#[tokio::test]
async fn finish_claim_rolls_back_step_when_attempt_update_fails() {
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(test_now());
    insert_ready_steps(&db, 1, clock.now()).await;
    let claim = claim_next(&db.app, &clock, "worker", &ClaimConfig::default())
        .await
        .unwrap()
        .unwrap();
    sqlx::query("CREATE FUNCTION olympus.test_fail_attempt() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'injected attempt update failure'; END $$").execute(&db.admin).await.unwrap();
    sqlx::query("CREATE TRIGGER test_fail_attempt BEFORE UPDATE ON olympus.attempt FOR EACH ROW EXECUTE FUNCTION olympus.test_fail_attempt()").execute(&db.admin).await.unwrap();
    let mut conn = db.app.acquire().await.unwrap();
    let reference = ClaimRef {
        step_id: claim.step_id,
        fencing_token: claim.fencing_token,
    };
    assert!(
        finish_claim(
            &mut conn,
            &clock,
            &reference,
            StepStatus::Succeeded,
            AttemptStatus::Succeeded
        )
        .await
        .is_err()
    );
    type FinishState = (
        String,
        i64,
        Option<String>,
        Option<chrono::DateTime<Utc>>,
        Option<chrono::DateTime<Utc>>,
        String,
        Option<chrono::DateTime<Utc>>,
    );
    let state: FinishState = sqlx::query_as("SELECT s.status::text, s.fencing_token, s.lease_owner, s.lease_expires_at, s.finished_at, a.status::text, a.finished_at FROM olympus.step s JOIN olympus.attempt a ON a.id=$2 WHERE s.id=$1").bind(claim.step_id.0).bind(claim.attempt_id.0).fetch_one(&db.admin).await.unwrap();
    assert_eq!(
        state,
        (
            "claimed".into(),
            claim.fencing_token,
            Some("worker".into()),
            Some(claim.lease_expires_at),
            None,
            "started".into(),
            None
        )
    );
}
