//! AC-11 restart, upgrade and semantics hold tests (rust-core T11).

// reason: test code may spawn processes with an explicit environment
#![allow(clippy::disallowed_methods)]

#[allow(dead_code)]
mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{DateTime, Duration as TimeDelta, Utc};
use olympus_app::{
    capacity::{Instance, InstanceRegistry},
    execution::{ExecutionError, StepEngine},
    reads::PortalReads,
};
use olympus_domain::{
    domain::actor::Actor,
    ids::{RunId, StepId},
    storage::claims::{ClaimConfig, ClaimRef},
    workflow::{
        semantics::{SemanticsPolicy, SemanticsVersion},
        step_result::{StepReceipt, StepResult},
    },
};
use olympus_orchestrator::scheduler;
use olympus_platform::clock::SystemClock;
use olympus_postgres::{
    PgCapacity, PgExecution, PgPortalReads, storage::claims::claim_next,
    workflow::start_run::StartRunOutput,
};
use olympus_testkit::ManualClock;
use support::measure::{self, Report, Sampler, write_report};
use support::{Cluster, process};

const HELD: &str = "SELECT count(*) FROM olympus.run WHERE status='blocked' AND status_reason='unsupported_semantics_version'";

fn upgraded_policy() -> SemanticsPolicy {
    SemanticsPolicy {
        current: SemanticsVersion(2),
        supported: vec![SemanticsVersion(1), SemanticsVersion(2)],
    }
}

async fn wait_for_claim_of(cluster: &Cluster, worker: &str) {
    let sql = format!(
        "SELECT count(*) FROM olympus.step WHERE status='claimed' AND lease_owner='{worker}'"
    );
    cluster
        .wait_count("a claim of the worker", &sql, 1, Duration::from_secs(10))
        .await;
}

fn run_ids(outputs: &[StartRunOutput]) -> Vec<uuid::Uuid> {
    outputs.iter().map(|o| o.run.id.0).collect()
}

#[tokio::test]
async fn restart_recovers_without_duplicates() {
    let cluster = Cluster::start(6).await;
    let _a = process::spawn(&cluster, "orch-a").await;
    let mut b = process::spawn(&cluster, "orch-b").await;
    let sampler = Sampler::start(&cluster);
    let started = Instant::now();
    cluster.start_runs(20, &SemanticsPolicy::release()).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    wait_for_claim_of(&cluster, "orch-b").await;
    b.kill_hard();
    tokio::time::sleep(Duration::from_millis(200)).await;

    let abandoned: Vec<(uuid::Uuid, uuid::Uuid, i64, DateTime<Utc>)> = sqlx::query_as("SELECT id, step_id, fencing_token, lease_expires_at FROM olympus.attempt WHERE worker_id='orch-b' AND status='started'")
        .fetch_all(&cluster.db.admin)
        .await
        .unwrap();
    assert!(!abandoned.is_empty(), "orch-b died holding a claim");
    let engine = PgExecution::new(cluster.app.clone(), Arc::new(SystemClock));
    for (attempt, step, token, expires) in &abandoned {
        let sql = format!(
            "SELECT count(*) FROM olympus.execution_history WHERE event_name='workflow.step.lease_expired' AND attempt_id='{attempt}'"
        );
        cluster
            .wait_count("the reclaim", &sql, 1, Duration::from_secs(20))
            .await;
        let (actor, occurred): (String, DateTime<Utc>) = sqlx::query_as("SELECT actor, occurred_at FROM olympus.execution_history WHERE event_name='workflow.step.lease_expired' AND attempt_id=$1")
            .bind(attempt)
            .fetch_one(&cluster.db.admin)
            .await
            .unwrap();
        assert_eq!(actor, "orchestrator:orch-a");
        assert!(
            occurred >= *expires && occurred - *expires <= TimeDelta::milliseconds(5_200),
            "lease expired at {expires}, reclaimed at {occurred}"
        );
        let receipt = StepReceipt {
            claim: ClaimRef {
                step_id: StepId(*step),
                fencing_token: *token,
            },
            result: StepResult::Succeeded,
            artifacts: vec![],
            detail: serde_json::json!({}),
        };
        let stale = engine
            .commit_result(&Actor::Orchestrator("orch-b".into()), receipt)
            .await;
        assert!(
            matches!(stale, Err(ExecutionError::Stale(_))),
            "a late commit of the dead worker is stale: {stale:?}"
        );
    }
    cluster.drain(20).await;
    assert_eq!(measure::duplicate_claims(&cluster).await, 0);
    assert_eq!(measure::duplicate_receipts(&cluster).await, 0);
    let samples = sampler.finish().await;
    write_report(
        &cluster,
        Report {
            scenario: "restart",
            runs: 20,
            workers: 2,
            samples,
            drain_ms: started.elapsed().as_millis(),
            restarts: 1,
            held_runs: 0,
        },
    )
    .await;
}

#[tokio::test]
async fn upgrade_keeps_supported_runs() {
    let cluster = Cluster::start(6).await;
    let _a = process::spawn(&cluster, "orch-a").await;
    let mut b = process::spawn(&cluster, "orch-b").await;
    let sampler = Sampler::start(&cluster);
    let started = Instant::now();
    let old = cluster.start_runs(20, &SemanticsPolicy::release()).await;
    wait_for_claim_of(&cluster, "orch-b").await;
    b.kill_hard();
    let _b2 = process::spawn_with_semantics(&cluster, "orch-b2", "2", "1,2").await;
    let new = cluster.start_runs(5, &upgraded_policy()).await;
    assert!(old.iter().all(|o| o.run.semantics_version == 1));
    assert!(new.iter().all(|o| o.run.semantics_version == 2));
    cluster.drain(25).await;

    for (ids, version) in [(run_ids(&old), 1), (run_ids(&new), 2)] {
        let pinned: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM olympus.run WHERE id=ANY($1) AND semantics_version=$2 AND status='succeeded'",
        )
        .bind(&ids)
        .bind(version)
        .fetch_one(&cluster.db.admin)
        .await
        .unwrap();
        assert_eq!(pinned, ids.len() as i64, "runs of version {version}");
    }
    let foreign: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM olympus.attempt WHERE run_id=ANY($1) AND worker_id<>'orch-b2'",
    )
    .bind(run_ids(&new))
    .fetch_one(&cluster.db.admin)
    .await
    .unwrap();
    assert_eq!(foreign, 0, "only the upgraded worker runs version 2");
    assert_eq!(
        cluster
            .count("SELECT count(*) FROM olympus.execution_history WHERE event_name='workflow.run.held'")
            .await,
        0
    );
    let samples = sampler.finish().await;
    write_report(
        &cluster,
        Report {
            scenario: "upgrade",
            runs: 25,
            workers: 2,
            samples,
            drain_ms: started.elapsed().as_millis(),
            restarts: 1,
            held_runs: 0,
        },
    )
    .await;
}

#[tokio::test]
async fn unsupported_runs_hold_with_reason() {
    let cluster = Cluster::start(0).await;
    let mut a = process::spawn(&cluster, "orch-a").await;
    let mut b2 = process::spawn_with_semantics(&cluster, "orch-b2", "2", "1,2").await;
    let sampler = Sampler::start(&cluster);
    let runs = cluster.start_runs(5, &SemanticsPolicy::release()).await;
    assert_eq!(a.terminate().await.code(), Some(0));
    assert_eq!(b2.terminate().await.code(), Some(0));
    assert_eq!(
        cluster
            .count(
                "SELECT count(*) FROM olympus.orchestrator_instance WHERE stopped_at IS NOT NULL"
            )
            .await,
        2
    );
    assert_eq!(cluster.count(HELD).await, 0);

    let started = Instant::now();
    let _c = process::spawn_with_semantics(&cluster, "orch-c", "3", "2,3").await;
    cluster
        .wait_count("five held runs", HELD, 5, Duration::from_secs(3))
        .await;
    let reads = PgPortalReads::new(cluster.app.clone());
    for output in &runs {
        let view = reads
            .run(cluster.project, output.run.id)
            .await
            .unwrap()
            .expect("the run is readable");
        assert_eq!(view["status"], "blocked");
        assert_eq!(view["status_reason"], "unsupported_semantics_version");
    }
    let samples = sampler.finish().await;
    write_report(
        &cluster,
        Report {
            scenario: "unsupported",
            runs: 5,
            workers: 1,
            samples,
            drain_ms: started.elapsed().as_millis(),
            restarts: 2,
            held_runs: 5,
        },
    )
    .await;
}

/// The ports of one tick on a manual clock, with five running runs pinned to version 1.
struct Held {
    cluster: Cluster,
    clock: Arc<ManualClock>,
    queue: PgExecution,
    instances: PgCapacity,
    runs: Vec<RunId>,
}

impl Held {
    async fn new() -> Self {
        let cluster = Cluster::start(1000).await;
        let outputs = cluster.start_runs(5, &SemanticsPolicy::release()).await;
        let now = DateTime::from_timestamp_micros(Utc::now().timestamp_micros() + 60_000_000)
            .expect("the time fits PostgreSQL precision");
        let clock = Arc::new(ManualClock::new(now));
        Self {
            queue: PgExecution::new(cluster.app.clone(), clock.clone()),
            instances: PgCapacity::new(cluster.app.clone(), clock.clone()),
            runs: outputs.iter().map(|o| o.run.id).collect(),
            cluster,
            clock,
        }
    }

    async fn seen(&self, worker_id: &str, supported: &[i32]) {
        let instance = Instance {
            worker_id: worker_id.into(),
            current_semantics: *supported.last().expect("a supported version"),
            supported_semantics: supported.to_vec(),
        };
        self.instances.heartbeat(&instance).await.expect("register");
    }

    async fn tick(&self) -> scheduler::TickReport {
        let cfg = ClaimConfig::default();
        scheduler::tick(&self.queue, &self.queue, &self.instances, "tick", &cfg)
            .await
            .expect("tick")
    }

    async fn claim(&self, supported: &[i32]) -> bool {
        let cfg = ClaimConfig {
            supported_semantics: supported.to_vec(),
            ..ClaimConfig::default()
        };
        claim_next(&self.cluster.app, self.clock.as_ref(), "claimer", &cfg)
            .await
            .expect("claim")
            .is_some()
    }
}

#[tokio::test]
async fn hold_tick_with_manual_clock() {
    let held = Held::new().await;
    held.seen("new-build", &[2, 3]).await;
    held.clock.advance(TimeDelta::seconds(10));
    let report = held.tick().await;
    assert_eq!((report.runs_held, report.runs_resumed), (5, 0));
    for run in &held.runs {
        let findings: Vec<(String, serde_json::Value)> = sqlx::query_as("SELECT severity::text, detail FROM olympus.finding WHERE run_id=$1 AND kind='semantics_unsupported'")
            .bind(run.0)
            .fetch_all(&held.cluster.db.admin)
            .await
            .unwrap();
        assert_eq!(
            findings,
            vec![(
                "blocking".into(),
                serde_json::json!({"semantics_version":1})
            )]
        );
    }
    assert_eq!(
        held.cluster
            .count("SELECT count(*) FROM olympus.execution_history WHERE event_name='workflow.run.held' AND from_status='running' AND to_status='blocked' AND cause='unsupported_semantics_version'")
            .await,
        5
    );
    assert_eq!(held.tick().await.runs_held, 0, "a held run stays held once");
    assert!(!held.claim(&[1, 2, 3]).await, "held runs give no claim");
}

#[tokio::test]
async fn held_run_resumes_when_supported() {
    let held = Held::new().await;
    held.seen("new-build", &[2, 3]).await;
    assert_eq!(held.tick().await.runs_held, 5);
    held.seen("compatible-build", &[1, 2, 3]).await;
    let report = held.tick().await;
    assert_eq!((report.runs_held, report.runs_resumed), (0, 5));
    assert_eq!(
        held.cluster
            .count(
                "SELECT count(*) FROM olympus.run WHERE status='running' AND status_reason IS NULL"
            )
            .await,
        5
    );
    assert_eq!(
        held.cluster
            .count("SELECT count(*) FROM olympus.execution_history WHERE event_name='workflow.run.resumed'")
            .await,
        5
    );
    assert!(held.claim(&[1, 2, 3]).await, "resumed runs are claimable");
}

#[tokio::test]
async fn instance_liveness_window() {
    let held = Held::new().await;
    held.seen("old-build", &[1]).await;
    held.clock.advance(TimeDelta::seconds(59));
    assert_eq!(held.tick().await.runs_held, 0, "seen 59 s ago is live");
    held.clock.advance(TimeDelta::seconds(2));
    assert_eq!(held.tick().await.runs_held, 5, "seen 61 s ago is not live");
}

#[tokio::test]
async fn run_with_claimed_step_is_not_held() {
    let held = Held::new().await;
    assert!(held.claim(&[1]).await);
    held.seen("new-build", &[2, 3]).await;
    assert_eq!(held.tick().await.runs_held, 4);
    assert_eq!(
        held.cluster
            .count("SELECT count(*) FROM olympus.run r WHERE r.status='running' AND EXISTS (SELECT 1 FROM olympus.step s WHERE s.run_id=r.id AND s.status='claimed')")
            .await,
        1
    );
}

#[tokio::test]
async fn development_variables_need_development_env() {
    let cluster = Cluster::start(1000).await;
    for (name, value) in [
        ("OLYMPUS_ORCH_EXECUTOR", "fixture"),
        ("OLYMPUS_SEMANTICS_CURRENT", "1"),
    ] {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_olympus-orchestrator"));
        command
            .env_remove("OLYMPUS_ENV")
            .env_remove("OLYMPUS_ORCH_EXECUTOR")
            .env_remove("OLYMPUS_SEMANTICS_CURRENT")
            .env_remove("OLYMPUS_SEMANTICS_SUPPORTED")
            .env(
                "OLYMPUS_DATABASE_URL",
                cluster.db.url_for("olympus_app", &cluster.db.name),
            )
            .env(name, value);
        if name == "OLYMPUS_SEMANTICS_CURRENT" {
            command.env("OLYMPUS_SEMANTICS_SUPPORTED", "1");
        }
        let status = process::exit_of(command, Duration::from_secs(10)).await;
        assert!(!status.success(), "{name} without OLYMPUS_ENV: {status}");
    }
}
