// reason: test code may read the wall clock and the filesystem
#![allow(clippy::disallowed_methods)]
//! Maintenance of AC-14 in the orchestrator: the operational snapshot, the retention sweep and the
//! audit checkpoint loop. Database-backed through `TestDb`, as the `olympus_app` role.
//! The loop test uses a failing fake port and paused Tokio time.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Duration as ChronoDuration, TimeZone, Utc};
use olympus_app::maintenance::{Maintenance, MaintenanceError};
use olympus_domain::artifacts::key::{OBJECTS_DIR, StorageKey};
use olympus_domain::clock::Clock;
use olympus_domain::domain::actor::Actor;
use olympus_domain::ids::{ArtifactId, ProjectId, RunId, StepId};
use olympus_domain::maintenance::OpsSnapshot;
use olympus_orchestrator::maintenance::{MaintenanceSettings, SweepError, collect, run, sweep};
use olympus_orchestrator::worker::WorkerConfigError;
use olympus_platform::telemetry::ops_metrics::OpsMetrics;
use olympus_postgres::maintenance::PgMaintenance;
use olympus_postgres::storage::audit::{self, NewAudit};
use olympus_testkit::{ManualClock, TestDb, fixtures::insert_ready_steps, new_id};
use sqlx::Row;
use std::os::unix::fs::PermissionsExt;
use std::process::{Child, Command, Stdio};
use std::time::Instant;
use tempfile::TempDir;

const CAPACITY_VAR: &str = "OLYMPUS_ARTIFACT_VOLUME_CAPACITY_BYTES";

const WORKER: &str = "orchestrator-test";
const CAPACITY_BYTES: u64 = 21_474_836_480;
const TRANSCRIPT: &str = "application/x-olympus-transcript";
const BUNDLE: &str = "application/x-git-bundle";
const EVIDENCE: &str = "application/vnd.olympus.evidence+json";
const PLAIN_JSON: &str = "application/json";
const OBJECT_BYTES: usize = 16;

fn start() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 25, 10, 0, 0)
        .single()
        .expect("valid instant")
}

fn settings(artifact_root: Option<&Path>, backup_root: Option<&Path>) -> MaintenanceSettings {
    MaintenanceSettings {
        worker_id: WORKER.into(),
        artifact_root: artifact_root.map(Path::to_path_buf),
        artifact_capacity_bytes: CAPACITY_BYTES,
        backup_root: backup_root.map(Path::to_path_buf),
    }
}

/// The adapter on a pool that connects as `olympus_app`, the role the orchestrator runs as.
async fn adapter(db: &TestDb, clock: Arc<ManualClock>) -> PgMaintenance {
    let pool = sqlx::PgPool::connect(&db.url_for("olympus_app", &db.name))
        .await
        .expect("connect as olympus_app");
    PgMaintenance::new(pool, clock)
}

async fn run_and_project(db: &TestDb, step: StepId) -> (ProjectId, RunId) {
    let row = sqlx::query("SELECT project_id, run_id FROM olympus.step WHERE id = $1")
        .bind(step.as_uuid())
        .fetch_one(&db.admin)
        .await
        .expect("step row");
    (ProjectId(row.get("project_id")), RunId(row.get("run_id")))
}

/// A run with one ready step, moved to `status` (`succeeded`, `failed`, ...).
async fn run_with_status(db: &TestDb, status: &str, now: DateTime<Utc>) -> (ProjectId, RunId) {
    let step = insert_ready_steps(db, 1, now).await[0];
    let (project, run) = run_and_project(db, step).await;
    sqlx::query("UPDATE olympus.run SET status = $2::olympus.run_status WHERE id = $1")
        .bind(run.as_uuid())
        .bind(status)
        .execute(&db.admin)
        .await
        .expect("set run status");
    (project, run)
}

/// Inserts an artifact row and returns its storage key. Rows are append-only, so the test inserts
/// them with the age they need.
async fn insert_artifact(
    db: &TestDb,
    project: ProjectId,
    run: RunId,
    media_type: &str,
    created_at: DateTime<Utc>,
) -> StorageKey {
    let id = ArtifactId(new_id());
    let key = StorageKey::new(project, id);
    sqlx::query(
        "INSERT INTO olympus.artifact (id, project_id, run_id, name, media_type, size_bytes, \
         sha256, storage_key, created_by, created_at) \
         VALUES ($1, $2, $3, $4, $5, $6, decode(repeat('ab', 32), 'hex'), $7, 'agent-1', $8)",
    )
    .bind(id.0)
    .bind(project.as_uuid())
    .bind(run.as_uuid())
    .bind(format!("{}.bin", id.0))
    .bind(media_type)
    .bind(i64::try_from(OBJECT_BYTES).expect("small"))
    .bind(key.as_str())
    .bind(created_at)
    .execute(&db.admin)
    .await
    .expect("insert artifact row");
    key
}

/// Writes the stored object of `key` under `<root>/objects/<key>`.
fn write_object(root: &Path, key: &StorageKey, bytes: &[u8]) -> PathBuf {
    let path = root.join(OBJECTS_DIR).join(key.as_str());
    std::fs::create_dir_all(path.parent().expect("object parent")).expect("create object dir");
    std::fs::write(&path, bytes).expect("write object");
    path
}

async fn row_count(db: &TestDb, table: &str) -> i64 {
    sqlx::query_scalar::<_, i64>(&format!("SELECT count(*) FROM olympus.{table}"))
        .fetch_one(&db.admin)
        .await
        .expect("count rows")
}

#[tokio::test]
async fn ready_step_age_is_measured() {
    let db = TestDb::fresh().await;
    let clock = Arc::new(ManualClock::new(start()));
    insert_ready_steps(&db, 1, start() - ChronoDuration::seconds(120)).await;
    let port = adapter(&db, clock.clone()).await;
    let snap = port.snapshot(WORKER).await.expect("snapshot");
    assert_eq!(snap.ready_step_age_seconds, 120);

    sqlx::query("UPDATE olympus.capacity SET max_active = 0 WHERE scope = 'agent_jobs'")
        .execute(&db.admin)
        .await
        .expect("cap the agent jobs");
    let capped = port.snapshot(WORKER).await.expect("snapshot");
    assert_eq!(
        capped.ready_step_age_seconds, 0,
        "a zero cap reports no age"
    );

    let empty = TestDb::fresh().await;
    let port = adapter(&empty, clock.clone()).await;
    let snap = port.snapshot(WORKER).await.expect("snapshot");
    assert_eq!(
        snap.ready_step_age_seconds, 0,
        "no ready step reports no age"
    );
}

#[tokio::test]
async fn lease_job_and_quota_counts() {
    let db = TestDb::fresh().await;
    let clock = Arc::new(ManualClock::new(start()));
    let steps = insert_ready_steps(&db, 3, start()).await;
    let (project, run) = run_and_project(&db, steps[0]).await;

    let account = new_id();
    sqlx::query(
        "INSERT INTO olympus.provider_account (id, project_id, name, client, billing_mode, \
         concurrency_limit, secret_ref, created_at, updated_at) \
         VALUES ($1, $2, 'main', 'claude_code', 'subscription', 1, 'olympus-provider-main', $3, $3)",
    )
    .bind(account)
    .bind(project.as_uuid())
    .bind(start())
    .execute(&db.admin)
    .await
    .expect("insert an account");
    let grant = new_id();
    sqlx::query(
        "INSERT INTO olympus.execution_grant (id, project_id, namespace, roles, expires_at, \
         created_by, created_at) \
         VALUES ($1, $2, 'olympus-agents', '{developer}', $3, 'test', $4)",
    )
    .bind(grant)
    .bind(project.as_uuid())
    .bind(start() + ChronoDuration::hours(1))
    .bind(start())
    .execute(&db.admin)
    .await
    .expect("insert a grant");

    // Three finished Jobs: two succeeded, one timed out.
    for (index, (step, outcome)) in steps
        .iter()
        .zip(["succeeded", "succeeded", "timeout"])
        .enumerate()
    {
        let attempt = new_id();
        sqlx::query(
            "INSERT INTO olympus.attempt (id, project_id, run_id, step_id, attempt_no, iteration, \
             fencing_token, worker_id, status, started_at) \
             VALUES ($1, $2, $3, $4, 1, 0, 1, 'worker', 'started', $5)",
        )
        .bind(attempt)
        .bind(project.as_uuid())
        .bind(run.as_uuid())
        .bind(step.as_uuid())
        .bind(start())
        .execute(&db.admin)
        .await
        .expect("insert an attempt");
        sqlx::query(
            "INSERT INTO olympus.agent_job (attempt_id, project_id, run_id, step_id, account_id, \
             grant_id, role, namespace, operation_key, job_name, egress_revision, \
             input_artifact_ids, state, outcome, created_at, updated_at, finished_at) \
             VALUES ($1, $2, $3, $4, $5, $6, 'developer', 'olympus-agents', $7, $8, 1, '{}', \
             'finished', $9, $10, $10, $10)",
        )
        .bind(attempt)
        .bind(project.as_uuid())
        .bind(run.as_uuid())
        .bind(step.as_uuid())
        .bind(account)
        .bind(grant)
        .bind(format!("op-{index}-{}", new_id()))
        .bind(format!("job-{index}-{}", new_id()))
        .bind(outcome)
        .bind(start())
        .execute(&db.admin)
        .await
        .expect("insert a finished job");
    }

    // Three lease expiries in the history.
    for step in &steps {
        sqlx::query(
            "INSERT INTO olympus.execution_history (id, project_id, run_id, step_id, event_name, \
             schema_version, actor, occurred_at) \
             VALUES ($1, $2, $3, $4, 'workflow.step.lease_expired', 1, 'orchestrator', $5)",
        )
        .bind(new_id())
        .bind(project.as_uuid())
        .bind(run.as_uuid())
        .bind(step.as_uuid())
        .bind(start())
        .execute(&db.admin)
        .await
        .expect("insert a lease expiry");
    }

    // One step parked by the quota.
    sqlx::query("UPDATE olympus.step SET status = 'blocked', status_reason = 'quota_exhausted' WHERE id = $1")
        .bind(steps[2].as_uuid())
        .execute(&db.admin)
        .await
        .expect("park a step");

    let port = adapter(&db, clock).await;
    let snap = port.snapshot(WORKER).await.expect("snapshot");
    assert_eq!(snap.lease_expirations, 3);
    let mut outcomes = snap.job_outcomes.clone();
    outcomes.sort();
    assert_eq!(
        outcomes,
        vec![("succeeded".to_owned(), 2), ("timeout".to_owned(), 1)]
    );
    assert_eq!(snap.quota_parked_steps, 1);
}

#[tokio::test]
async fn outbox_age_counts_only_due_pending_rows() {
    let db = TestDb::fresh().await;
    let clock = Arc::new(ManualClock::new(start()));
    let now = clock.now();
    let rows = [
        (
            "due-ninety",
            "pending",
            now - ChronoDuration::seconds(90),
            None,
        ),
        (
            "due-later",
            "pending",
            now + ChronoDuration::seconds(60),
            None,
        ),
        (
            "delivered",
            "delivered",
            now - ChronoDuration::seconds(500),
            Some(now - ChronoDuration::seconds(400)),
        ),
    ];
    for (key, state, due, delivered_at) in rows {
        sqlx::query(
            "INSERT INTO olympus.outbox (id, kind, priority, state, dedupe_key, payload, created_at, \
             due_at, available_at, delivered_at) \
             VALUES ($1, 'digest', 'low', $2, $3, '{}', $4, $5, $5, $6)",
        )
        .bind(new_id())
        .bind(state)
        .bind(key)
        .bind(now - ChronoDuration::seconds(600))
        .bind(due)
        .bind(delivered_at)
        .execute(&db.admin)
        .await
        .expect("insert an outbox row");
    }

    let port = adapter(&db, clock).await;
    let snap = port.snapshot(WORKER).await.expect("snapshot");
    assert_eq!(snap.outbox_pending_age_seconds, 90);
}

#[tokio::test]
async fn database_connections_are_reported() {
    let db = TestDb::fresh().await;
    let clock = Arc::new(ManualClock::new(start()));
    let port = adapter(&db, clock).await;
    let snap = port.snapshot(WORKER).await.expect("snapshot");
    assert!(
        snap.db_connections_used >= 1,
        "the adapter's own pool is counted"
    );
    assert_eq!(snap.db_connections_limit, 20, "the olympus_app role limit");
}

#[tokio::test]
async fn volume_and_backup_age_are_measured() {
    let db = TestDb::fresh().await;
    let clock = Arc::new(ManualClock::new(start()));
    let port = adapter(&db, clock.clone()).await;
    let artifacts = TempDir::new().expect("artifact root");
    let backup = TempDir::new().expect("backup root");
    let outside = TempDir::new().expect("outside file");

    let first = StorageKey::new(ProjectId(new_id()), ArtifactId(new_id()));
    let second = StorageKey::new(ProjectId(new_id()), ArtifactId(new_id()));
    write_object(artifacts.path(), &first, &[7_u8; 10]);
    write_object(artifacts.path(), &second, &[9_u8; 20]);
    let big = outside.path().join("big.bin");
    std::fs::write(&big, vec![1_u8; 5000]).expect("write outside file");
    std::os::unix::fs::symlink(&big, artifacts.path().join(OBJECTS_DIR).join("link"))
        .expect("create symlink");

    let marker = clock.now() - ChronoDuration::seconds(3600);
    std::fs::write(
        backup.path().join("LATEST.json"),
        format!(
            r#"{{"set_id":"20261225T080000Z","created_at":"{}"}}"#,
            marker.to_rfc3339()
        ),
    )
    .expect("write marker");

    let snap = collect(
        &port,
        &*clock,
        &settings(Some(artifacts.path()), Some(backup.path())),
    )
    .await
    .expect("collect");
    assert_eq!(
        snap.artifact_used_bytes,
        Some(30),
        "symlinks are not followed"
    );
    assert_eq!(snap.artifact_capacity_bytes, Some(CAPACITY_BYTES));
    assert_eq!(snap.backup_present, Some(true));
    assert_eq!(snap.backup_age_seconds, Some(3600));

    let empty = TempDir::new().expect("empty backup root");
    let snap = collect(
        &port,
        &*clock,
        &settings(Some(artifacts.path()), Some(empty.path())),
    )
    .await
    .expect("collect");
    assert_eq!(snap.backup_present, Some(false), "no marker is not present");
    assert_eq!(snap.backup_age_seconds, None, "no marker has no age");
}

#[tokio::test]
async fn tick_age_follows_the_instance_row() {
    let db = TestDb::fresh().await;
    let clock = Arc::new(ManualClock::new(start()));
    sqlx::query(
        "INSERT INTO olympus.orchestrator_instance (worker_id, supported_semantics, \
         current_semantics, started_at, last_seen_at) VALUES ($1, '{1}', 1, $2, $2)",
    )
    .bind(WORKER)
    .bind(start())
    .execute(&db.admin)
    .await
    .expect("insert the instance row");
    let port = adapter(&db, clock.clone()).await;

    let snap = collect(&port, &*clock, &settings(None, None))
        .await
        .expect("collect");
    assert_eq!(snap.tick_age_seconds, Some(0));

    clock.advance(ChronoDuration::seconds(200));
    let snap = collect(&port, &*clock, &settings(None, None))
        .await
        .expect("collect");
    assert_eq!(snap.tick_age_seconds, Some(200));
}

#[tokio::test]
async fn expired_files_are_removed() {
    let db = TestDb::fresh().await;
    let clock = Arc::new(ManualClock::new(start()));
    let now = clock.now();
    let (succeeded_project, succeeded) = run_with_status(&db, "succeeded", now).await;
    let transcript_old = insert_artifact(
        &db,
        succeeded_project,
        succeeded,
        TRANSCRIPT,
        now - ChronoDuration::days(31),
    )
    .await;
    let bundle_old = insert_artifact(
        &db,
        succeeded_project,
        succeeded,
        BUNDLE,
        now - ChronoDuration::days(8),
    )
    .await;
    let transcript_young = insert_artifact(
        &db,
        succeeded_project,
        succeeded,
        TRANSCRIPT,
        now - ChronoDuration::days(29),
    )
    .await;
    let bundle_young = insert_artifact(
        &db,
        succeeded_project,
        succeeded,
        BUNDLE,
        now - ChronoDuration::days(6),
    )
    .await;

    let root = TempDir::new().expect("artifact root");
    let old_paths: Vec<PathBuf> = [&transcript_old, &bundle_old]
        .iter()
        .map(|key| write_object(root.path(), key, &[3_u8; OBJECT_BYTES]))
        .collect();
    let young_paths: Vec<PathBuf> = [&transcript_young, &bundle_young]
        .iter()
        .map(|key| write_object(root.path(), key, &[4_u8; OBJECT_BYTES]))
        .collect();

    let port = adapter(&db, clock).await;
    let mut expired: Vec<String> = port
        .expired_objects()
        .await
        .expect("expired objects")
        .iter()
        .map(|key| key.as_str().to_owned())
        .collect();
    expired.sort();
    let mut want = vec![
        transcript_old.as_str().to_owned(),
        bundle_old.as_str().to_owned(),
    ];
    want.sort();
    assert_eq!(
        expired, want,
        "transcripts over 30 days and bundles of succeeded runs over 7 days"
    );

    let report = sweep(&port, root.path()).await.expect("sweep");
    assert_eq!(report.files_removed, 2);
    assert_eq!(report.bytes_freed, 2 * OBJECT_BYTES as u64);
    for path in &old_paths {
        assert!(!path.exists(), "{} must be removed", path.display());
    }
    for path in &young_paths {
        assert!(path.exists(), "{} must stay", path.display());
    }
    assert_eq!(
        row_count(&db, "artifact").await,
        4,
        "rows remain after the sweep"
    );

    let again = sweep(&port, root.path()).await.expect("second sweep");
    assert_eq!(again.files_removed, 0, "a second sweep removes nothing");
    assert_eq!(again.bytes_freed, 0);
}

#[tokio::test]
async fn kept_data_survives_a_sweep() {
    let db = TestDb::fresh().await;
    let clock = Arc::new(ManualClock::new(start()));
    let now = clock.now();
    let (project, succeeded) = run_with_status(&db, "succeeded", now).await;
    let (failed_project, failed) = run_with_status(&db, "failed", now).await;
    let kept = [
        insert_artifact(
            &db,
            project,
            succeeded,
            EVIDENCE,
            now - ChronoDuration::days(400),
        )
        .await,
        insert_artifact(
            &db,
            project,
            succeeded,
            PLAIN_JSON,
            now - ChronoDuration::days(400),
        )
        .await,
        insert_artifact(
            &db,
            failed_project,
            failed,
            BUNDLE,
            now - ChronoDuration::days(400),
        )
        .await,
    ];
    let root = TempDir::new().expect("artifact root");
    let paths: Vec<PathBuf> = kept
        .iter()
        .map(|key| write_object(root.path(), key, &[5_u8; OBJECT_BYTES]))
        .collect();

    sqlx::query(
        "INSERT INTO olympus.execution_history (id, project_id, run_id, event_name, schema_version, \
         actor, occurred_at) VALUES ($1, $2, $3, 'run.status.changed', 1, 'orchestrator', $4)",
    )
    .bind(new_id())
    .bind(project.as_uuid())
    .bind(succeeded.as_uuid())
    .bind(now)
    .execute(&db.admin)
    .await
    .expect("insert history");
    let mut conn = db.admin.acquire().await.expect("admin connection");
    for _ in 0..2 {
        audit::append(
            &mut conn,
            &NewAudit {
                project_id: Some(project),
                actor: Actor::Machine("orchestrator".into()),
                event_name: "run.status.changed",
                payload: serde_json::json!({}),
                occurred_at: now,
            },
        )
        .await
        .expect("append audit");
    }
    drop(conn);
    let history_before = row_count(&db, "execution_history").await;
    let audit_before = row_count(&db, "audit_event").await;

    let port = adapter(&db, clock).await;
    sweep(&port, root.path()).await.expect("sweep");
    for path in &paths {
        assert!(path.exists(), "{} must be kept", path.display());
    }
    assert_eq!(row_count(&db, "execution_history").await, history_before);
    assert_eq!(row_count(&db, "audit_event").await, audit_before);
}

#[tokio::test]
async fn sweep_refuses_symlinks() {
    let db = TestDb::fresh().await;
    let clock = Arc::new(ManualClock::new(start()));
    let now = clock.now();
    let (project, run) = run_with_status(&db, "succeeded", now).await;
    let key = insert_artifact(
        &db,
        project,
        run,
        TRANSCRIPT,
        now - ChronoDuration::days(31),
    )
    .await;

    let root = TempDir::new().expect("artifact root");
    let outside = TempDir::new().expect("outside file");
    let victim = outside.path().join("victim.bin");
    std::fs::write(&victim, b"outside the store").expect("write victim");
    let link = root.path().join(OBJECTS_DIR).join(key.as_str());
    std::fs::create_dir_all(link.parent().expect("link parent")).expect("create parent");
    std::os::unix::fs::symlink(&victim, &link).expect("create symlink");

    let port = adapter(&db, clock).await;
    // The sweep may skip the symlink or refuse it; either way the file outside the store stays.
    let outcome = sweep(&port, root.path()).await;
    assert!(
        matches!(outcome, Ok(_) | Err(SweepError::OutsideRoot { .. })),
        "a symlink is not removed as a regular file: {outcome:?}"
    );
    assert_eq!(
        std::fs::read(&victim).expect("victim still readable"),
        b"outside the store"
    );
}

#[tokio::test]
async fn sweep_continues_after_a_refused_key() {
    let db = TestDb::fresh().await;
    let clock = Arc::new(ManualClock::new(start()));
    let now = clock.now();

    // Key one: its project directory is a symlink that leaves the store.
    let (refused_project, refused_run) = run_with_status(&db, "succeeded", now).await;
    let refused = insert_artifact(
        &db,
        refused_project,
        refused_run,
        TRANSCRIPT,
        now - ChronoDuration::days(31),
    )
    .await;
    // Key two: an ordinary expired transcript.
    let (expired_project, expired_run) = run_with_status(&db, "succeeded", now).await;
    let expired = insert_artifact(
        &db,
        expired_project,
        expired_run,
        TRANSCRIPT,
        now - ChronoDuration::days(31),
    )
    .await;

    let root = TempDir::new().expect("artifact root");
    let outside = TempDir::new().expect("outside store");
    let artifact_leaf = refused.as_str().rsplit('/').next().expect("artifact id");
    let outside_file = outside.path().join("artifacts").join(artifact_leaf);
    std::fs::create_dir_all(outside_file.parent().expect("outside parent")).expect("outside dir");
    std::fs::write(&outside_file, b"outside").expect("write outside file");
    let objects = root.path().join(OBJECTS_DIR);
    let project_dir = objects
        .join("projects")
        .join(refused_project.as_uuid().to_string());
    std::fs::create_dir_all(objects.join("projects")).expect("projects dir");
    std::os::unix::fs::symlink(outside.path(), &project_dir).expect("project symlink");
    let removable = write_object(root.path(), &expired, &[6_u8; OBJECT_BYTES]);

    let port = adapter(&db, clock).await;
    let Err(error) = sweep(&port, root.path()).await else {
        panic!("the refused key must be reported");
    };
    assert!(
        matches!(error, SweepError::OutsideRoot { .. }),
        "the refusal is OutsideRoot: {error}"
    );
    assert!(
        !removable.exists(),
        "the other expired file is still removed"
    );
    assert_eq!(
        std::fs::read(&outside_file).expect("outside file"),
        b"outside"
    );
}

/// Counts the calls that reached the port, to see which loops are still running.
#[derive(Default)]
struct FailingPort {
    snapshots: AtomicU32,
    sweeps: AtomicU32,
    checkpoints: AtomicU32,
}

fn down() -> MaintenanceError {
    MaintenanceError::Storage("database is down".into())
}

#[async_trait]
impl Maintenance for FailingPort {
    async fn snapshot(&self, _worker_id: &str) -> Result<OpsSnapshot, MaintenanceError> {
        self.snapshots.fetch_add(1, Ordering::SeqCst);
        Err(down())
    }

    async fn expired_objects(&self) -> Result<Vec<StorageKey>, MaintenanceError> {
        self.sweeps.fetch_add(1, Ordering::SeqCst);
        Err(down())
    }

    async fn write_audit_checkpoint(&self) -> Result<(), MaintenanceError> {
        self.checkpoints.fetch_add(1, Ordering::SeqCst);
        Err(down())
    }
}

/// Waits until every loop has reached the port `rounds` times, or fails at the deadline.
async fn every_loop_reached(port: &FailingPort, rounds: u32) {
    let reached = tokio::time::timeout(Duration::from_secs(4 * 3600), async {
        loop {
            let counts = [
                port.snapshots.load(Ordering::SeqCst),
                port.sweeps.load(Ordering::SeqCst),
                port.checkpoints.load(Ordering::SeqCst),
            ];
            if counts.iter().all(|count| *count >= rounds) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
    assert!(
        reached.is_ok(),
        "loops stalled: snapshots={} sweeps={} checkpoints={}",
        port.snapshots.load(Ordering::SeqCst),
        port.sweeps.load(Ordering::SeqCst),
        port.checkpoints.load(Ordering::SeqCst),
    );
}

#[tokio::test(start_paused = true)]
async fn maintenance_continues_after_errors() {
    let port = Arc::new(FailingPort::default());
    let port_dyn: Arc<dyn Maintenance> = port.clone();
    let artifacts = TempDir::new().expect("artifact root");
    let clock = Arc::new(ManualClock::new(start()));
    let settings = settings(Some(artifacts.path()), None);

    tokio::select! {
        never = run(port_dyn, clock, settings, OpsMetrics::global()) => match never {},
        () = every_loop_reached(&port, 2) => {}
    }
    assert!(
        port.snapshots.load(Ordering::SeqCst) >= 2,
        "collect repeats after errors"
    );
    assert!(
        port.sweeps.load(Ordering::SeqCst) >= 2,
        "sweep repeats after errors"
    );
    assert!(
        port.checkpoints.load(Ordering::SeqCst) >= 2,
        "checkpoint repeats after errors"
    );
}

#[tokio::test]
async fn one_checkpoint_per_day() {
    let db = TestDb::fresh().await;
    let clock = Arc::new(ManualClock::new(start()));
    let port = adapter(&db, clock.clone()).await;

    for _ in 0..3 {
        port.write_audit_checkpoint().await.expect("checkpoint");
    }
    clock.set(
        Utc.with_ymd_and_hms(2026, 12, 26, 0, 30, 0)
            .single()
            .expect("next day"),
    );
    port.write_audit_checkpoint().await.expect("checkpoint");

    assert_eq!(row_count(&db, "audit_checkpoint").await, 2);
}

/// A lookup over fixed variables, as `from_lookup` receives it.
fn lookup(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let vars: Vec<(String, String)> = vars
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect();
    move |key: &str| {
        vars.iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.clone())
    }
}

#[test]
fn capacity_setting_defaults_and_rejects_invalid_values() {
    let Ok(unset) = MaintenanceSettings::from_lookup(&lookup(&[]), WORKER.into()) else {
        panic!("an unset capacity takes the default");
    };
    assert_eq!(
        unset.artifact_capacity_bytes, CAPACITY_BYTES,
        "20 GiB by default"
    );

    let Ok(set) =
        MaintenanceSettings::from_lookup(&lookup(&[(CAPACITY_VAR, "1024")]), WORKER.into())
    else {
        panic!("a positive capacity is accepted");
    };
    assert_eq!(set.artifact_capacity_bytes, 1024);

    for invalid in ["0", "-1", "twenty", "", "1.5"] {
        let Err(error) =
            MaintenanceSettings::from_lookup(&lookup(&[(CAPACITY_VAR, invalid)]), WORKER.into())
        else {
            panic!("the capacity {invalid:?} must be a startup error");
        };
        assert!(
            matches!(error, WorkerConfigError::Invalid(name) if name == CAPACITY_VAR),
            "the error names {CAPACITY_VAR} for {invalid:?}"
        );
    }
}

/// A port with an empty database, so that only the volume measurement is under test.
struct QuietPort;

#[async_trait]
impl Maintenance for QuietPort {
    async fn snapshot(&self, _worker_id: &str) -> Result<OpsSnapshot, MaintenanceError> {
        Ok(OpsSnapshot::default())
    }

    async fn expired_objects(&self) -> Result<Vec<StorageKey>, MaintenanceError> {
        Ok(Vec::new())
    }

    async fn write_audit_checkpoint(&self) -> Result<(), MaintenanceError> {
        Ok(())
    }
}

#[tokio::test]
async fn volume_skips_an_unreadable_directory() {
    let root = TempDir::new().expect("artifact root");
    let objects = root.path().join(OBJECTS_DIR);
    let readable = objects.join("readable");
    std::fs::create_dir_all(&readable).expect("readable dir");
    std::fs::write(readable.join("a.bin"), [1_u8; 10]).expect("first file");
    std::fs::write(readable.join("b.bin"), [2_u8; 20]).expect("second file");
    let locked = objects.join("locked");
    std::fs::create_dir_all(&locked).expect("locked dir");
    std::fs::write(locked.join("hidden.bin"), [3_u8; 4000]).expect("hidden file");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000))
        .expect("make the directory unreadable");

    let clock = ManualClock::new(start());
    let result = collect(&QuietPort, &clock, &settings(Some(root.path()), None)).await;
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755))
        .expect("restore the directory permissions");

    let snapshot = result.expect("an unreadable directory does not fail the collection");
    assert_eq!(
        snapshot.artifact_used_bytes,
        Some(30),
        "the rest of the volume is still measured"
    );
    assert_eq!(snapshot.artifact_capacity_bytes, Some(CAPACITY_BYTES));
}

/// Kills the orchestrator when the test ends, even on a panic.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

#[tokio::test]
async fn main_runs_maintenance() {
    let db = TestDb::fresh().await;
    let artifacts = TempDir::new().expect("artifact root");
    let mut running = Running(
        Command::new(env!("CARGO_BIN_EXE_olympus-orchestrator"))
            .env("OLYMPUS_DATABASE_URL", db.url_for("olympus_app", &db.name))
            .env("OLYMPUS_ARTIFACT_ROOT", artifacts.path())
            .env("OLYMPUS_ENV", "development")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .expect("start olympus-orchestrator"),
    );

    // The audit checkpoint loop fires at start, so the day's row appears without any wait on time.
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.audit_checkpoint")
            .fetch_one(&db.admin)
            .await
            .expect("count checkpoints");
        if rows > 0 {
            break;
        }
        if let Some(status) = running.0.try_wait().expect("poll the orchestrator") {
            panic!("olympus-orchestrator exited before maintenance ran: {status}");
        }
        assert!(
            Instant::now() < deadline,
            "main did not write the audit checkpoint within 30 s"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}
