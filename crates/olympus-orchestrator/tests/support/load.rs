//! The standard load: two workers, 20 runs, cap 6, half approved first and the rest later.

use std::time::{Duration, Instant};

use olympus_app::capacity::CapacityControl;
use olympus_domain::workflow::semantics::SemanticsPolicy;
use serde_json::Value;

use super::measure::{Report, Sampler, Samples, write_report};
use super::{Cluster, process};

pub struct LoadResult {
    pub report: Value,
    pub samples: Samples,
    pub succeeded: i64,
    pub attempts_by_a: i64,
    pub attempts_by_b: i64,
    /// Capped slots in use while the unapproved runs wait and nothing else is runnable.
    pub active_while_waiting: i64,
    pub waiting_while_idle: i64,
    pub drain_ms: u128,
}

pub async fn standard_load(scenario: &'static str) -> LoadResult {
    let profile = super::Profile::load();
    let cap = i32::try_from(profile.number("cap")).expect("the cap fits i32");
    let cluster = Cluster::start(cap).await;
    let runs = profile.number("runs");
    let approved = profile.number("approved_runs") as i64;
    let within = Duration::from_millis(profile.number("drain_timeout_ms"));
    let _a = process::spawn(&cluster, "orch-a").await;
    let _b = process::spawn(&cluster, "orch-b").await;
    let sampler = Sampler::start(&cluster);
    let started = Instant::now();
    cluster.start_runs(runs, &SemanticsPolicy::release()).await;
    let after_last_start = Instant::now();
    cluster
        .wait_count(
            "enough runs waiting for approval",
            "SELECT count(*) FROM olympus.step WHERE node_key='approval' AND status='waiting'",
            approved,
            within,
        )
        .await;
    let delay = Duration::from_millis(profile.number("approval_after_ms"));
    tokio::time::sleep(delay.saturating_sub(after_last_start.elapsed())).await;
    cluster.approve_waiting(approved).await;
    let idle = format!(
        "SELECT (SELECT count(*) FROM olympus.run WHERE status='succeeded') * CASE WHEN \
         (SELECT count(*) FROM olympus.step WHERE status IN ('ready','claimed'))=0 AND \
         (SELECT count(*) FROM olympus.step WHERE node_key='approval' AND status='waiting')={} \
         THEN 1 ELSE 0 END",
        runs as i64 - approved
    );
    cluster
        .wait_count(
            "approved runs done and the rest waiting",
            &idle,
            approved,
            within,
        )
        .await;
    let active_while_waiting = cluster
        .capacity
        .agent_cap()
        .await
        .expect("read the agent cap")
        .active;
    let waiting_while_idle = cluster
        .count("SELECT count(*) FROM olympus.step WHERE node_key='approval' AND status='waiting'")
        .await;
    cluster.drain(runs).await;
    let drain_ms = started.elapsed().as_millis();
    let samples = sampler.finish().await;
    let report = write_report(
        &cluster,
        Report {
            scenario,
            runs,
            workers: profile.number("workers"),
            samples: samples.clone(),
            drain_ms,
            restarts: 0,
            held_runs: 0,
        },
    )
    .await;
    let succeeded = cluster
        .count("SELECT count(*) FROM olympus.run WHERE status='succeeded'")
        .await;
    let attempts_by_a = cluster
        .count("SELECT count(*) FROM olympus.attempt WHERE worker_id='orch-a'")
        .await;
    let attempts_by_b = cluster
        .count("SELECT count(*) FROM olympus.attempt WHERE worker_id='orch-b'")
        .await;
    LoadResult {
        report,
        samples,
        succeeded,
        attempts_by_a,
        attempts_by_b,
        active_while_waiting,
        waiting_while_idle,
        drain_ms,
    }
}
