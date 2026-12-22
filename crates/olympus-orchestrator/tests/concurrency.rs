//! AC-11 load tests (rust-core T11): 20 active tasks, a shared cap of 6 and two orchestrator
//! processes on PostgreSQL.

#[allow(dead_code)]
mod support;

use std::sync::Arc;
use std::time::Duration;

use chrono::Duration as TimeDelta;
use olympus_app::capacity::CapacityControl;
use olympus_domain::{clock::Clock, workflow::semantics::SemanticsPolicy};
use olympus_orchestrator::{
    executor,
    worker::{WorkerConfigError, WorkerSettings},
};
use olympus_platform::clock::SystemClock;
use support::doubles::{PanickingExecutor, Ports, Recorder, SlowExecutor};
use support::{Cluster, Profile, load::standard_load, process};

#[tokio::test]
async fn twenty_active_tasks_drain() {
    let result = standard_load("twenty-active").await;
    assert_eq!(result.succeeded, 20, "every run succeeds");
    assert!(
        result.samples.running_runs >= 20,
        "20 runs are running at one instant, saw {}",
        result.samples.running_runs
    );
    assert!(
        result.drain_ms <= 120_000,
        "drain took {} ms",
        result.drain_ms
    );
}

#[tokio::test]
async fn cap_is_independent_of_task_count() {
    let result = standard_load("cap-independent").await;
    assert_eq!(
        result.report["high_water_slots"], 6,
        "report: {}",
        result.report
    );
}

#[tokio::test]
async fn mixed_states_observed() {
    let samples = standard_load("mixed-states").await.samples;
    assert!(samples.ready >= 1, "queued work: {samples:?}");
    assert!(samples.claimed >= 1, "running work: {samples:?}");
    assert!(samples.waiting_human >= 1, "approval wait: {samples:?}");
    assert!(
        samples.parallel_runs >= 1,
        "dev and qa claimed together: {samples:?}"
    );
}

#[tokio::test]
async fn waiting_steps_use_no_slot() {
    let result = standard_load("waiting-no-slot").await;
    assert_eq!(result.waiting_while_idle, 10);
    assert_eq!(result.active_while_waiting, 0);
}

#[tokio::test]
async fn two_workers_share_cap() {
    let result = standard_load("two-workers").await;
    assert!(
        result.attempts_by_a >= 5 && result.attempts_by_b >= 5,
        "both processes work: orch-a {}, orch-b {}",
        result.attempts_by_a,
        result.attempts_by_b
    );
    assert_eq!(result.report["high_water_slots"], 6);
}

#[tokio::test]
async fn cap_zero_pauses_without_cancel() {
    const AUDIT: &str =
        "SELECT count(*) FROM olympus.audit_event WHERE event_name='capacity.agent_jobs.changed'";
    let cluster = Cluster::start(6).await;
    let _a = process::spawn(&cluster, "orch-a").await;
    let _b = process::spawn(&cluster, "orch-b").await;
    cluster.start_runs(20, &SemanticsPolicy::release()).await;
    cluster
        .wait_count(
            "the first claims",
            "SELECT count(*) FROM olympus.attempt",
            1,
            Duration::from_secs(10),
        )
        .await;
    let audits_before = cluster.count(AUDIT).await;
    cluster.set_cap(0).await;
    let t0 = SystemClock.now();
    tokio::time::sleep(Duration::from_millis(4_200)).await;

    let started_while_paused: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.attempt a JOIN olympus.step s ON s.id=a.step_id WHERE s.node_kind IN ('agent','llm','operation') AND a.started_at BETWEEN $1 AND $2")
        .bind(t0 + TimeDelta::seconds(1))
        .bind(t0 + TimeDelta::seconds(4))
        .fetch_one(&cluster.db.admin)
        .await
        .unwrap();
    assert_eq!(started_while_paused, 0, "no Job is created at cap zero");
    assert!(
        cluster
            .count("SELECT count(*) FROM olympus.step WHERE status='ready' AND node_kind IN ('agent','operation')")
            .await
            > 0,
        "capped work is still queued, so the pause was observed"
    );
    assert_eq!(
        cluster
            .count("SELECT count(*) FROM olympus.run WHERE status='running'")
            .await,
        20
    );
    assert_eq!(
        cluster
            .count("SELECT count(*) FROM olympus.execution_history WHERE event_name='workflow.run.cancel_requested'")
            .await,
        0
    );
    assert_eq!(cluster.capacity.agent_cap().await.unwrap().max_active, 0);

    cluster.set_cap(6).await;
    cluster.drain(20).await;
    assert_eq!(cluster.count(AUDIT).await - audits_before, 2);
}

#[tokio::test]
async fn report_contains_latency() {
    let report = standard_load("latency").await.report;
    let latency = &report["queue_latency_ms"];
    assert!(latency["count"].as_u64().unwrap() >= 80, "{report}");
    assert!(latency["p95"].as_i64().unwrap() <= 8_000, "{report}");
    assert!(latency["max"].as_i64().unwrap() <= 20_000, "{report}");
}

#[tokio::test]
async fn connections_stay_bounded() {
    let report = standard_load("connections").await.report;
    let seen = report["db_connections"]["max_observed"].as_i64().unwrap();
    assert!(seen > 0, "the sampler saw the workers: {report}");
    assert!(seen <= 12, "2 x 5 worker + 2 test connections: {report}");
    assert!(seen <= 20, "the role limit: {report}");
}

#[test]
fn evidence_states_fixture_scope() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/features/rust-core/evidence/queue-load.md"
    );
    let text = std::fs::read_to_string(path).unwrap_or_else(|error| panic!("{path}: {error}"));
    for heading in ["## Fixture", "## Results", "## Limits"] {
        assert!(text.lines().any(|line| line.trim() == heading), "{heading}");
    }
    for (key, value) in Profile::load().entries() {
        let value = value.to_string();
        assert!(
            text.lines().any(|line| line.contains(&key)
                && line
                    .split(|c: char| !c.is_ascii_digit())
                    .any(|token| token == value)),
            "the evidence states {key} = {value}"
        );
    }
    assert!(text.contains(
        "These numbers describe the local fixture only and make no claim about Helios capacity."
    ));
}

#[tokio::test]
async fn failed_heartbeat_skips_the_hold_rule() {
    for (heartbeat_fails, expect_hold) in [(true, false), (false, true)] {
        let ports = Ports::with(Recorder {
            heartbeat_fails,
            ..Recorder::default()
        });
        let executor = Arc::new(SlowExecutor(Duration::ZERO));
        ports
            .run(executor, 1, Duration::from_millis(150))
            .await
            .unwrap();
        let seen = ports.seen();
        assert!(seen.heartbeats >= 2, "the tick loop ran");
        assert_eq!(
            seen.holds > 0,
            expect_hold,
            "heartbeat_fails={heartbeat_fails}, holds={}",
            seen.holds
        );
    }
}

#[tokio::test]
async fn panicked_slot_is_reported_as_an_error() {
    for slots in [1, 2] {
        let ports = Ports::with(Recorder {
            claims_left: 1,
            ..Recorder::default()
        });
        let result = ports
            .run(
                Arc::new(PanickingExecutor),
                slots,
                Duration::from_millis(200),
            )
            .await;
        assert_eq!(ports.seen().claimed, 1);
        assert!(result.is_err(), "{slots} slots: a panicked slot exits Ok");
    }
}

#[tokio::test]
async fn graceful_stop_commits_the_running_step() {
    let ports = Ports::with(Recorder {
        claims_left: 100,
        ..Recorder::default()
    });
    let executor = Arc::new(SlowExecutor(Duration::from_millis(300)));
    ports
        .run(executor, 1, Duration::from_millis(100))
        .await
        .unwrap();
    let seen = ports.seen();
    assert_eq!(seen.claimed, 1, "no claim after the stop request");
    assert_eq!(seen.events, ["commit succeeded", "stop"]);
}

fn settings(vars: &[(&str, &str)]) -> Result<WorkerSettings, WorkerConfigError> {
    let lookup = |key: &str| {
        vars.iter()
            .find(|(name, _)| *name == key)
            .map(|(_, value)| (*value).to_owned())
    };
    WorkerSettings::from_lookup(&lookup, 100)
}

#[test]
fn slot_count_is_limited() {
    assert_eq!(settings(&[]).unwrap().slots, 4);
    for slots in ["1", "10"] {
        assert!(settings(&[("OLYMPUS_ORCH_SLOTS", slots)]).is_ok());
    }
    for slots in ["0", "11", "-1", "abc"] {
        assert!(matches!(
            settings(&[("OLYMPUS_ORCH_SLOTS", slots)]),
            Err(WorkerConfigError::Invalid("OLYMPUS_ORCH_SLOTS"))
        ));
    }
}

#[test]
fn semantics_variables_are_validated() {
    const ENV: (&str, &str) = ("OLYMPUS_ENV", "development");
    const CURRENT: &str = "OLYMPUS_SEMANTICS_CURRENT";
    const SUPPORTED: &str = "OLYMPUS_SEMANTICS_SUPPORTED";
    assert!(settings(&[ENV, (CURRENT, "2"), (SUPPORTED, "1,2")]).is_ok());
    for vars in [
        vec![ENV, (CURRENT, "1")],
        vec![ENV, (SUPPORTED, "1")],
        vec![ENV, (CURRENT, "3"), (SUPPORTED, "1,2")],
    ] {
        assert!(
            matches!(settings(&vars), Err(WorkerConfigError::Invalid(_))),
            "{vars:?}"
        );
    }
}

#[test]
fn fixture_delay_needs_development_env() {
    let result = executor::from_lookup(&|key| {
        (key == "OLYMPUS_FIXTURE_EXECUTOR_MS").then(|| "300".to_owned())
    });
    assert!(matches!(
        result,
        Err(WorkerConfigError::DevelopmentOnly(
            "OLYMPUS_FIXTURE_EXECUTOR_MS"
        ))
    ));
}
