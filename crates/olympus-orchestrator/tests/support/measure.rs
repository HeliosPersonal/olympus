//! Sampler, interval sweep, latency, duplicate counts and the report file of a load scenario.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use tokio::sync::watch;
use tokio::task::JoinHandle;

use super::Cluster;

/// The `olympus_app` role limit of the fixture cluster.
pub const ROLE_CONNECTION_LIMIT: i64 = 20;

/// Maxima seen by the sampler.
#[derive(Debug, Clone, Default)]
pub struct Samples {
    pub slots: i64,
    pub running_runs: i64,
    pub ready: i64,
    pub claimed: i64,
    pub waiting_human: i64,
    pub parallel_runs: i64,
    pub connections: i64,
}

pub struct Sampler {
    stop: watch::Sender<bool>,
    task: JoinHandle<Samples>,
}

const STATE_SQL: &str = "SELECT \
 (SELECT count(*) FROM olympus.step WHERE status='claimed' AND node_kind IN ('agent','llm','operation')), \
 (SELECT count(*) FROM olympus.run WHERE status='running'), \
 (SELECT count(*) FROM olympus.step WHERE status='ready'), \
 (SELECT count(*) FROM olympus.step WHERE status='claimed'), \
 (SELECT count(*) FROM olympus.step WHERE status='waiting' AND node_kind='human'), \
 (SELECT count(*) FROM (SELECT run_id FROM olympus.step WHERE status='claimed' AND node_key IN ('dev','qa') GROUP BY run_id HAVING count(DISTINCT node_key)=2) p)";

impl Sampler {
    /// Samples the step states every 25 ms and `pg_stat_activity` every 100 ms.
    // reason: the test owns the sampler task and `finish` joins it
    #[allow(clippy::disallowed_methods)]
    pub fn start(cluster: &Cluster) -> Self {
        let pool = cluster.db.admin.clone();
        let database = cluster.db.name.clone();
        let (stop, stopped) = watch::channel(false);
        let task = tokio::spawn(async move {
            let mut seen = Samples::default();
            let mut last_connections: Option<Instant> = None;
            let mut ticker = tokio::time::interval(Duration::from_millis(25));
            while !*stopped.borrow() {
                ticker.tick().await;
                let row: (i64, i64, i64, i64, i64, i64) = sqlx::query_as(STATE_SQL)
                    .fetch_one(&pool)
                    .await
                    .expect("sample the step states");
                seen.slots = seen.slots.max(row.0);
                seen.running_runs = seen.running_runs.max(row.1);
                seen.ready = seen.ready.max(row.2);
                seen.claimed = seen.claimed.max(row.3);
                seen.waiting_human = seen.waiting_human.max(row.4);
                seen.parallel_runs = seen.parallel_runs.max(row.5);
                if last_connections.is_none_or(|at| at.elapsed() >= Duration::from_millis(100)) {
                    last_connections = Some(Instant::now());
                    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM pg_stat_activity WHERE usename='olympus_app' AND datname=$1")
                        .bind(&database)
                        .fetch_one(&pool)
                        .await
                        .expect("sample pg_stat_activity");
                    seen.connections = seen.connections.max(count);
                }
            }
            seen
        });
        Self { stop, task }
    }

    pub async fn finish(self) -> Samples {
        self.stop.send(true).expect("the sampler is running");
        self.task.await.expect("the sampler did not panic")
    }
}

/// Largest overlap of capped attempts; an end sorts before a start at the same instant.
pub async fn swept_high_water(cluster: &Cluster) -> i64 {
    let rows: Vec<(DateTime<Utc>, Option<DateTime<Utc>>)> = sqlx::query_as("SELECT a.started_at, a.finished_at FROM olympus.attempt a JOIN olympus.step s ON s.id=a.step_id WHERE s.node_kind IN ('agent','llm','operation')")
        .fetch_all(&cluster.db.admin)
        .await
        .expect("read the attempt intervals");
    let mut events = Vec::new();
    for (start, end) in rows {
        events.push((start, 1_i64));
        if let Some(end) = end {
            events.push((end, -1));
        }
    }
    events.sort();
    let (mut open, mut high) = (0, 0);
    for (_, delta) in events {
        open += delta;
        high = high.max(open);
    }
    high
}

#[derive(Debug, Clone, Copy)]
pub struct Latency {
    pub count: usize,
    pub p50: i64,
    pub p95: i64,
    pub max: i64,
}

/// Ready-to-claimed time of every claim, nearest-rank percentiles.
pub async fn queue_latency(cluster: &Cluster) -> Latency {
    let pairs: Vec<(DateTime<Utc>, DateTime<Utc>)> = sqlx::query_as("SELECT r.occurred_at, c.occurred_at FROM olympus.execution_history c JOIN LATERAL (SELECT occurred_at FROM olympus.execution_history h WHERE h.step_id=c.step_id AND h.event_name='workflow.step.ready' AND h.seq < c.seq ORDER BY h.seq DESC LIMIT 1) r ON true WHERE c.event_name='workflow.step.claimed'")
        .fetch_all(&cluster.db.admin)
        .await
        .expect("read ready and claimed events");
    let mut millis: Vec<i64> = pairs
        .iter()
        .map(|(ready, claimed)| (*claimed - *ready).num_milliseconds())
        .collect();
    millis.sort_unstable();
    let rank = |percent: usize| {
        let index = (millis.len() * percent).div_ceil(100).saturating_sub(1);
        millis.get(index).copied().unwrap_or(0)
    };
    Latency {
        count: millis.len(),
        p50: rank(50),
        p95: rank(95),
        max: rank(100),
    }
}

/// Repeated `(step_id, fencing_token)` claims plus steps with two succeeded attempts.
pub async fn duplicate_claims(cluster: &Cluster) -> i64 {
    cluster
        .count("SELECT (SELECT count(*) FROM (SELECT step_id, payload->>'fencing_token' FROM olympus.execution_history WHERE event_name='workflow.step.claimed' GROUP BY 1,2 HAVING count(*)>1) a) + (SELECT count(*) FROM (SELECT step_id, fencing_token FROM olympus.attempt GROUP BY 1,2 HAVING count(*)>1) b) + (SELECT count(*) FROM (SELECT step_id FROM olympus.attempt WHERE status='succeeded' GROUP BY 1 HAVING count(*)>1) c)")
        .await
}

/// More than one receipt per attempt or per `(run, node, iteration)`.
pub async fn duplicate_receipts(cluster: &Cluster) -> i64 {
    cluster
        .count("SELECT (SELECT count(*) FROM (SELECT attempt_id FROM olympus.step_receipt GROUP BY 1 HAVING count(*)>1) a) + (SELECT count(*) FROM (SELECT s.run_id, s.node_key, s.iteration FROM olympus.step_receipt r JOIN olympus.step s ON s.id=r.step_id GROUP BY 1,2,3 HAVING count(*)>1) b)")
        .await
}

pub struct Report {
    pub scenario: &'static str,
    pub runs: u64,
    pub workers: u64,
    pub samples: Samples,
    pub drain_ms: u128,
    pub restarts: u64,
    pub held_runs: u64,
}

fn report_dir() -> PathBuf {
    // reason: test code reads the report directory override
    #[allow(clippy::disallowed_methods)]
    let configured = std::env::var_os("OLYMPUS_LOAD_REPORT_DIR");
    configured.map_or_else(
        || {
            PathBuf::from(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../target/queue-load"
            ))
        },
        PathBuf::from,
    )
}

/// Measures the database and writes `report-<scenario>.json`. Returns the written record.
pub async fn write_report(cluster: &Cluster, report: Report) -> Value {
    let latency = queue_latency(cluster).await;
    let high_water = swept_high_water(cluster).await.max(report.samples.slots);
    let record = json!({
        "scenario": report.scenario,
        "runs": report.runs,
        "cap": cluster.profile.number("cap"),
        "workers": report.workers,
        "high_water_slots": high_water,
        "queue_latency_ms": {"count": latency.count, "p50": latency.p50, "p95": latency.p95, "max": latency.max},
        "db_connections": {"max_observed": report.samples.connections, "limit": ROLE_CONNECTION_LIMIT},
        "drain_ms": report.drain_ms as u64,
        "restarts": report.restarts,
        "duplicate_claims": duplicate_claims(cluster).await,
        "duplicate_receipts": duplicate_receipts(cluster).await,
        "held_runs": report.held_runs,
    });
    let dir = report_dir();
    std::fs::create_dir_all(&dir).expect("create the report directory");
    let path = dir.join(format!("report-{}.json", report.scenario));
    let text = serde_json::to_string_pretty(&record).expect("serialize the report");
    std::fs::write(path, text).expect("write the report");
    record
}
