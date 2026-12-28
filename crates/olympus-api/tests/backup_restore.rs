// reason: test code reads the wall clock and drives the Docker and cargo CLIs
#![allow(clippy::disallowed_methods)]
//! The backup image, one encrypted backup set and the restore drill (AC-14, T14, ARCH-31).
//!
//! Each test runs the `olympus-backup` scripts in a container built from
//! `deploy/docker/backup.Dockerfile`, against the disposable PostgreSQL of `TestDb`. Docker or the
//! fixture being unavailable fails the test; nothing here is skipped.

use std::collections::BTreeSet;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use bytes::Bytes;
use chrono::{TimeZone, Utc};
use futures::stream;
use olympus_app::artifacts::NewArtifact;
use olympus_app::artifacts::store::{ByteStream, PutLimits};
use olympus_blobstore::PvcStore;
use olympus_domain::artifacts::key::{OBJECTS_DIR, StorageKey};
use olympus_domain::domain::actor::Actor;
use olympus_domain::ids::{ArtifactId, AttemptId, ProjectId, RunId, StepId};
use olympus_postgres::storage::{audit, audit::AuditVerification, roles};
use olympus_testkit::{
    ManualClock, TEST_APP_PASSWORD, TEST_BACKUP_PASSWORD, TEST_MIGRATOR_PASSWORD, TestDb,
    artifact_service::{upload, verify},
    fixtures::insert_ready_steps,
    new_id, require_database_url,
};
use sha2::{Digest, Sha256};
use sqlx::Row;
use tempfile::TempDir;

const IMAGE: &str = "olympus-backup:test";
const RESTORE_DEADLINE: Duration = Duration::from_secs(300);
const SET_ID_FORMAT: &str = "%Y%m%dT%H%M%SZ";
const SET_ID_DEADLINE: Duration = Duration::from_secs(10);

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Builds the backup image once per test binary. A failed build fails the test.
fn image() -> &'static str {
    static BUILT: OnceLock<()> = OnceLock::new();
    BUILT.get_or_init(|| {
        let output = Command::new("docker")
            .current_dir(repo_root())
            .args([
                "build",
                "-f",
                "deploy/docker/backup.Dockerfile",
                "-t",
                IMAGE,
                ".",
            ])
            .output()
            .expect("Docker is required for the backup tests and must be running");
        assert!(
            output.status.success(),
            "docker build of the backup image failed:\n{}",
            tail(&output.stderr)
        );
    });
    IMAGE
}

fn tail(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let start = text.len().saturating_sub(4000);
    text[start..].to_owned()
}

/// Inside the container the fixture is reached through the host gateway on macOS and Windows.
fn in_container(url: &str) -> String {
    if cfg!(target_os = "linux") {
        url.to_owned()
    } else {
        url.replace("127.0.0.1", "host.docker.internal")
    }
}

/// A `docker run` of `entrypoint` with the work directory mounted at `/work`.
/// The container runs as the owner of the work directory, so it writes files the test can read.
fn docker(work: &Path, entrypoint: &str, env: &[(&str, String)], args: &[&str]) -> Output {
    let owner = std::fs::metadata(work).expect("work dir");
    let mut command = Command::new("docker");
    command
        .arg("run")
        .arg("--rm")
        .arg("--user")
        .arg(format!("{}:{}", owner.uid(), owner.gid()))
        .arg("--volume")
        .arg(format!("{}:/work", work.display()))
        .arg("--entrypoint")
        .arg(entrypoint);
    if cfg!(target_os = "linux") {
        command.arg("--network").arg("host");
    }
    for (key, value) in env {
        command.arg("--env").arg(format!("{key}={value}"));
    }
    command.arg(image()).args(args);
    command
        .output()
        .expect("docker run; Docker is required for the backup tests")
}

/// Creates the age identity in the work directory and returns its public recipient.
fn keygen(work: &Path) -> String {
    let owner = std::fs::metadata(work).expect("work dir");
    let output = Command::new("docker")
        .arg("run")
        .arg("--rm")
        .arg("--user")
        .arg(format!("{}:{}", owner.uid(), owner.gid()))
        .arg("--volume")
        .arg(format!("{}:/work", work.display()))
        .arg("--entrypoint")
        .arg("age-keygen")
        .arg(image())
        .args(["-o", "/work/key.txt"])
        .output()
        .expect("docker run age-keygen");
    assert!(output.status.success(), "{}", tail(&output.stderr));
    let identity = std::fs::read_to_string(work.join("key.txt")).expect("identity file");
    identity
        .lines()
        .find_map(|line| line.strip_prefix("# public key: "))
        .expect("age-keygen writes the public key")
        .to_owned()
}

fn backup(work: &Path, database_url: &str, recipient: &str, keep: u32) -> Output {
    run_backup(work, database_url, recipient, keep, &[])
}

/// Runs `backup.sh` with `args` after the image name; `backup` passes none.
fn run_backup(
    work: &Path,
    database_url: &str,
    recipient: &str,
    keep: u32,
    args: &[&str],
) -> Output {
    docker(
        work,
        "/usr/local/bin/backup.sh",
        &[
            ("OLYMPUS_BACKUP_DATABASE_URL", in_container(database_url)),
            ("OLYMPUS_BACKUP_AGE_RECIPIENT", recipient.to_owned()),
            ("OLYMPUS_ARTIFACT_ROOT", "/work/artifacts".to_owned()),
            ("OLYMPUS_BACKUP_ROOT", "/work/backup".to_owned()),
            ("OLYMPUS_BACKUP_KEEP", keep.to_string()),
        ],
        args,
    )
}

fn sets_dir(work: &Path) -> PathBuf {
    work.join("backup").join("sets")
}

/// The names of the complete sets, sorted; `.partial` directories are not sets.
fn set_names(work: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(sets_dir(work))
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

fn latest(work: &Path) -> Vec<u8> {
    std::fs::read(work.join("backup").join("LATEST.json")).expect("LATEST.json")
}

/// The newest set, as the single directory of `sets/` that `LATEST.json` names.
fn newest_set(work: &Path) -> PathBuf {
    let manifest: serde_json::Value = serde_json::from_slice(&latest(work)).expect("LATEST.json");
    let set_id = manifest["set_id"].as_str().expect("set_id");
    sets_dir(work).join(set_id)
}

/// Waits until the clock moves past `previous`, so the next set gets a new identifier.
fn wait_for_new_set_id(previous: &str) {
    let deadline = Instant::now() + SET_ID_DEADLINE;
    loop {
        let now = Utc::now().format(SET_ID_FORMAT).to_string();
        if now != previous {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the clock did not move past {previous}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn sha256_of(path: &Path) -> String {
    hex::encode(Sha256::digest(std::fs::read(path).expect("read file")))
}

fn assert_success(output: &Output, what: &str) {
    assert!(
        output.status.success(),
        "{what} exited {:?}:\n{}",
        output.status.code(),
        tail(&output.stderr)
    );
}

fn assert_failed(output: &Output, what: &str) {
    assert!(
        !output.status.success(),
        "{what} must fail; stdout: {}",
        String::from_utf8_lossy(&output.stdout)
    );
}

/// Fails the test when a failed backup left something behind.
fn assert_no_partial_and_same_latest(work: &Path, latest_before: &[u8], sets_before: &[String]) {
    assert_eq!(latest(work), latest_before, "LATEST.json is byte-identical");
    assert_eq!(set_names(work), sets_before, "the set count is unchanged");
    let leftovers: Vec<String> = set_names(work)
        .into_iter()
        .filter(|name| name.ends_with(".partial"))
        .collect();
    assert!(leftovers.is_empty(), "no .partial directory: {leftovers:?}");
}

struct Scope {
    project: ProjectId,
    run: RunId,
    step: StepId,
    attempt: AttemptId,
}

async fn scope(db: &TestDb) -> Scope {
    let now = Utc.with_ymd_and_hms(2026, 12, 25, 10, 0, 0).unwrap();
    let step = insert_ready_steps(db, 1, now).await[0];
    let row = sqlx::query("SELECT project_id, run_id FROM olympus.step WHERE id = $1")
        .bind(step.as_uuid())
        .fetch_one(&db.admin)
        .await
        .expect("step row");
    let project = ProjectId(row.get("project_id"));
    let run = RunId(row.get("run_id"));
    let attempt = AttemptId(new_id());
    sqlx::query("INSERT INTO olympus.attempt (id,project_id,run_id,step_id,attempt_no,iteration,fencing_token,worker_id,status,started_at) VALUES ($1,$2,$3,$4,1,0,1,'worker','started',now())")
        .bind(attempt.as_uuid()).bind(project.as_uuid()).bind(run.as_uuid()).bind(step.as_uuid())
        .execute(&db.admin).await.expect("attempt row");
    Scope {
        project,
        run,
        step,
        attempt,
    }
}

fn new_artifact(s: &Scope, name: &str) -> NewArtifact {
    NewArtifact {
        project_id: s.project,
        run_id: s.run,
        step_id: Some(s.step),
        attempt_id: Some(s.attempt),
        name: name.into(),
        media_type: "application/octet-stream".into(),
        created_by: Actor::Machine("agent-1".into()),
    }
}

fn body(data: &[u8]) -> ByteStream {
    let items: Vec<Result<Bytes, std::io::Error>> = vec![Ok(Bytes::copy_from_slice(data))];
    Box::pin(stream::iter(items))
}

fn pattern(size: usize, salt: usize) -> Vec<u8> {
    (0..size)
        .map(|b| u8::try_from((b * 31 + salt * 7) % 251).expect("below 251"))
        .collect()
}

/// Uploads the five artifacts of the drill (0, 1, 1 KiB, 1 MiB and 5 MiB) into `store`.
async fn seed_artifacts(
    db: &TestDb,
    store: &PvcStore,
    clock: &ManualClock,
) -> Vec<(ArtifactId, Vec<u8>)> {
    let s = scope(db).await;
    let kib = 1024_usize;
    let mut out = Vec::new();
    for (i, size) in [0, 1, kib, 1024 * kib, 5 * 1024 * kib]
        .into_iter()
        .enumerate()
    {
        let data = pattern(size, i);
        let view = upload(
            &db.app,
            store,
            clock,
            new_artifact(&s, &format!("a{i}.bin")),
            body(&data),
            PutLimits {
                max_bytes: 8 << 20,
                expected_sha256: None,
            },
        )
        .await
        .expect("upload");
        out.push((view.id, data));
    }
    out
}

async fn store_in(root: &Path) -> PvcStore {
    PvcStore::open(root.to_path_buf())
        .await
        .expect("open the artifact store")
}

fn backup_role_url(db: &TestDb) -> String {
    db.url_for("olympus_backup", &db.name)
}

#[tokio::test]
async fn backup_set_is_complete_and_encrypted() {
    image();
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(Utc.with_ymd_and_hms(2026, 12, 25, 10, 0, 0).unwrap());
    let work = TempDir::new().expect("work dir");
    std::fs::create_dir_all(work.path().join("artifacts")).expect("artifact root");
    let store = store_in(&work.path().join("artifacts")).await;
    seed_artifacts(&db, &store, &clock).await;
    olympus_postgres::storage::audit::write_checkpoint(&db.app, &clock)
        .await
        .expect("checkpoint");
    let recipient = keygen(work.path());

    let output = backup(work.path(), &backup_role_url(&db), &recipient, 7);
    assert_success(&output, "backup.sh");

    let set = newest_set(work.path());
    let files: BTreeSet<String> = std::fs::read_dir(&set)
        .expect("set dir")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        files,
        BTreeSet::from([
            "artifacts.tar.age".to_owned(),
            "db.dump.age".to_owned(),
            "manifest.json".to_owned(),
        ]),
        "a set holds exactly three files"
    );
    for name in ["db.dump.age", "artifacts.tar.age"] {
        let bytes = std::fs::read(set.join(name)).expect("encrypted file");
        assert!(
            bytes.starts_with(b"age-encryption.org/v1"),
            "{name} is age-encrypted"
        );
        assert!(
            !bytes.windows(5).any(|w| w == b"PGDMP"),
            "{name} holds no plain dump"
        );
    }

    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(set.join("manifest.json")).expect("manifest"))
            .expect("manifest JSON");
    assert_eq!(manifest["schema_version"], 1);
    assert_eq!(manifest["encryption"], "age");
    assert!(manifest["verified_at"].is_string(), "verified_at is set");
    for (key, file) in [
        ("db_dump", "db.dump.age"),
        ("artifacts", "artifacts.tar.age"),
    ] {
        let entry = &manifest[key];
        assert_eq!(entry["file"], file);
        let path = set.join(file);
        assert_eq!(entry["sha256"], sha256_of(&path), "hash of {file}");
        assert_eq!(
            entry["bytes"].as_u64(),
            Some(std::fs::metadata(&path).expect("metadata").len()),
            "size of {file}"
        );
    }
    let latest_json: serde_json::Value =
        serde_json::from_slice(&latest(work.path())).expect("LATEST.json");
    assert_eq!(latest_json, manifest, "LATEST.json equals the manifest");
}

#[tokio::test]
async fn backup_refuses_other_roles() {
    image();
    let db = TestDb::fresh().await;
    let work = TempDir::new().expect("work dir");
    // An existing objects directory, so that only the role check can stop the run.
    std::fs::create_dir_all(work.path().join("artifacts").join(OBJECTS_DIR))
        .expect("artifact objects");
    let recipient = keygen(work.path());

    for (role, url) in [
        ("olympus_app", db.url_for("olympus_app", &db.name)),
        ("olympus_migrator", db.url_for("olympus_migrator", &db.name)),
    ] {
        let output = backup(work.path(), &url, &recipient, 7);
        assert_failed(&output, &format!("backup as {role}"));
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("the database role must be olympus_backup"),
            "backup as {role} must be refused by the role check: {stderr}"
        );
    }
    assert!(
        set_names(work.path()).is_empty(),
        "no set from another role"
    );

    let pool = sqlx::PgPool::connect(&backup_role_url(&db))
        .await
        .expect("connect as olympus_backup");
    let denied = sqlx::query(
        "INSERT INTO olympus.audit_checkpoint (checkpoint_date, last_seq, last_hash, row_count, created_at) \
         VALUES ('2026-12-01', 0, decode(repeat('00', 32), 'hex'), 0, now())",
    )
    .execute(&pool)
    .await
    .expect_err("olympus_backup cannot insert");
    let code = denied
        .as_database_error()
        .and_then(|e| e.code())
        .map(|c| c.into_owned());
    assert_eq!(code.as_deref(), Some("42501"), "insufficient privilege");
}

#[tokio::test]
async fn restore_drill_from_backup() {
    image();
    let started = Instant::now();
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(Utc.with_ymd_and_hms(2026, 12, 25, 10, 0, 0).unwrap());
    let work = TempDir::new().expect("work dir");
    std::fs::create_dir_all(work.path().join("artifacts")).expect("artifact root");
    let store = store_in(&work.path().join("artifacts")).await;
    let expected = seed_artifacts(&db, &store, &clock).await;
    let checkpoint = audit::write_checkpoint(&db.app, &clock)
        .await
        .expect("checkpoint");
    let recipient = keygen(work.path());

    // Step 1 and 2: the dump is taken by backup.sh, the files second.
    assert_success(
        &backup(work.path(), &backup_role_url(&db), &recipient, 7),
        "backup.sh",
    );
    let runs_before = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM olympus.run")
        .fetch_one(&db.admin)
        .await
        .expect("run count");

    // Disaster: the database and the volume are gone.
    let source = db.name.clone();
    db.app.close().await;
    db.migrator.close().await;
    db.admin.close().await;
    let cluster = sqlx::PgPool::connect(&db.url_for("postgres", "postgres"))
        .await
        .expect("connect cluster database");
    sqlx::query(&format!("DROP DATABASE {source} WITH (FORCE)"))
        .execute(&cluster)
        .await
        .expect("drop source database");
    std::fs::remove_dir_all(work.path().join("artifacts")).expect("drop the volume");

    // Step 4: restore into a fresh database and an empty volume.
    let restore_started = Instant::now();
    let target = format!("restore_{source}");
    sqlx::query(&format!("CREATE DATABASE {target}"))
        .execute(&cluster)
        .await
        .expect("create restore database");
    let fresh = work.path().join("restored-volume");
    std::fs::create_dir_all(&fresh).expect("fresh volume");
    let set = newest_set(work.path());
    let set_in_container = format!(
        "/work/{}",
        set.strip_prefix(work.path())
            .expect("set in work")
            .display()
    );
    let restored_url = in_container(&db.url_for("postgres", &target));
    let output = docker(
        work.path(),
        "/usr/local/bin/restore.sh",
        &[("OLYMPUS_BACKUP_AGE_IDENTITY", "/work/key.txt".to_owned())],
        &[
            set_in_container.as_str(),
            restored_url.as_str(),
            "/work/restored-volume",
        ],
    );
    assert_success(&output, "restore.sh");
    let event = String::from_utf8_lossy(&output.stdout)
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .expect("restore prints its event")
        .to_owned();
    let event: serde_json::Value = serde_json::from_str(&event).expect("restore event JSON");
    assert_eq!(event["event"], "restored");
    assert_eq!(event["rows"], 5);
    assert_eq!(event["files"], 5);

    // Step 4 cont.: bootstrap, then verify every row and the audit chain.
    let restored = sqlx::PgPool::connect(&db.url_for("postgres", &target))
        .await
        .expect("connect restored");
    roles::bootstrap_database(&restored, &target)
        .await
        .expect("prepare restored database");
    let rows: Vec<(uuid::Uuid, uuid::Uuid)> =
        sqlx::query_as("SELECT id, project_id FROM olympus.artifact ORDER BY id")
            .fetch_all(&restored)
            .await
            .expect("restored rows");
    assert_eq!(rows.len(), 5, "five artifact rows");
    assert_eq!(rows.len(), expected.len());
    let fresh_store = store_in(&fresh).await;
    for (id, project) in &rows {
        verify(
            &restored,
            &fresh_store,
            ProjectId(*project),
            ArtifactId(*id),
        )
        .await
        .expect("restored artifact verifies against its checksum");
    }
    assert_eq!(
        files_under(&fresh.join(OBJECTS_DIR)),
        5,
        "five restored files"
    );
    assert!(
        matches!(
            audit::verify(&restored, checkpoint.checkpoint_date)
                .await
                .expect("audit verify"),
            AuditVerification::Ok { .. }
        ),
        "the latest audit checkpoint verifies"
    );
    let owner: String = sqlx::query_scalar(
        "SELECT tableowner FROM pg_tables WHERE schemaname = 'olympus' AND tablename = 'artifact'",
    )
    .fetch_one(&restored)
    .await
    .expect("table owner");
    assert_eq!(owner, "olympus_migrator", "ownership is kept");
    let runs_after = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM olympus.run")
        .fetch_one(&restored)
        .await
        .expect("restored run count");
    assert_eq!(runs_after, runs_before, "run count is equal");

    let elapsed = restore_started.elapsed();
    println!(
        "restore_drill_from_backup: restore_seconds={:.1} total_seconds={:.1}",
        elapsed.as_secs_f64(),
        started.elapsed().as_secs_f64()
    );
    assert!(elapsed <= RESTORE_DEADLINE, "restore took {elapsed:?}");
}

#[tokio::test]
async fn wrong_password_fails_the_backup() {
    image();
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(Utc.with_ymd_and_hms(2026, 12, 25, 10, 0, 0).unwrap());
    let work = TempDir::new().expect("work dir");
    std::fs::create_dir_all(work.path().join("artifacts")).expect("artifact root");
    seed_artifacts(&db, &store_in(&work.path().join("artifacts")).await, &clock).await;
    let recipient = keygen(work.path());
    assert_success(
        &backup(work.path(), &backup_role_url(&db), &recipient, 7),
        "the first backup",
    );
    let latest_before = latest(work.path());
    let sets_before = set_names(work.path());

    let mut url = url::Url::parse(&backup_role_url(&db)).expect("URL");
    url.set_password(Some("not-the-password"))
        .expect("password");
    let output = backup(work.path(), url.as_str(), &recipient, 7);
    assert_failed(&output, "backup with a wrong password");
    assert_no_partial_and_same_latest(work.path(), &latest_before, &sets_before);
}

#[tokio::test]
async fn broken_recipient_fails_the_backup() {
    image();
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(Utc.with_ymd_and_hms(2026, 12, 25, 10, 0, 0).unwrap());
    let work = TempDir::new().expect("work dir");
    std::fs::create_dir_all(work.path().join("artifacts")).expect("artifact root");
    seed_artifacts(&db, &store_in(&work.path().join("artifacts")).await, &clock).await;
    let recipient = keygen(work.path());
    assert_success(
        &backup(work.path(), &backup_role_url(&db), &recipient, 7),
        "the first backup",
    );
    let latest_before = latest(work.path());
    let sets_before = set_names(work.path());

    let output = backup(work.path(), &backup_role_url(&db), "age1broken", 7);
    assert_failed(&output, "backup with a broken recipient");
    assert_no_partial_and_same_latest(work.path(), &latest_before, &sets_before);
}

#[tokio::test]
async fn unreadable_file_fails_the_backup() {
    image();
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(Utc.with_ymd_and_hms(2026, 12, 25, 10, 0, 0).unwrap());
    let work = TempDir::new().expect("work dir");
    std::fs::create_dir_all(work.path().join("artifacts")).expect("artifact root");
    let store = store_in(&work.path().join("artifacts")).await;
    let seeded = seed_artifacts(&db, &store, &clock).await;
    let recipient = keygen(work.path());
    assert_success(
        &backup(work.path(), &backup_role_url(&db), &recipient, 7),
        "the first backup",
    );
    let latest_before = latest(work.path());
    let sets_before = set_names(work.path());

    let (id, _) = &seeded[2];
    let project = project_of(&db, *id).await;
    let object = work
        .path()
        .join("artifacts")
        .join(OBJECTS_DIR)
        .join(StorageKey::new(project, *id).as_str());
    std::fs::set_permissions(&object, std::fs::Permissions::from_mode(0o000))
        .expect("make the object unreadable");
    let output = backup(work.path(), &backup_role_url(&db), &recipient, 7);
    std::fs::set_permissions(&object, std::fs::Permissions::from_mode(0o600))
        .expect("restore the object permissions");
    assert_failed(&output, "backup with an unreadable file");
    assert_no_partial_and_same_latest(work.path(), &latest_before, &sets_before);
}

async fn project_of(db: &TestDb, id: ArtifactId) -> ProjectId {
    ProjectId(
        sqlx::query_scalar("SELECT project_id FROM olympus.artifact WHERE id = $1")
            .bind(id.0)
            .fetch_one(&db.admin)
            .await
            .expect("artifact project"),
    )
}

/// The number of regular files under `dir`, at any depth.
fn files_under(dir: &Path) -> usize {
    std::fs::read_dir(dir).map_or(0, |entries| {
        entries
            .flatten()
            .map(|entry| {
                let path = entry.path();
                if path.is_dir() { files_under(&path) } else { 1 }
            })
            .sum()
    })
}

#[tokio::test]
async fn migration_gate_accepts_the_set() {
    image();
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(Utc.with_ymd_and_hms(2026, 12, 25, 10, 0, 0).unwrap());
    let work = TempDir::new().expect("work dir");
    std::fs::create_dir_all(work.path().join("artifacts")).expect("artifact root");
    seed_artifacts(&db, &store_in(&work.path().join("artifacts")).await, &clock).await;
    let recipient = keygen(work.path());
    assert_success(
        &backup(work.path(), &backup_role_url(&db), &recipient, 7),
        "backup.sh",
    );

    let output = Command::new("cargo")
        .current_dir(repo_root())
        .args([
            "run",
            "--quiet",
            "-p",
            "olympus-migrate",
            "--",
            "check-backup",
        ])
        .env("OLYMPUS_BACKUP_ROOT", work.path().join("backup"))
        .output()
        .expect("cargo run olympus-migrate");
    assert_success(&output, "olympus-migrate check-backup");
}

#[tokio::test]
async fn only_newest_sets_are_kept() {
    image();
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(Utc.with_ymd_and_hms(2026, 12, 25, 10, 0, 0).unwrap());
    let work = TempDir::new().expect("work dir");
    std::fs::create_dir_all(work.path().join("artifacts")).expect("artifact root");
    seed_artifacts(&db, &store_in(&work.path().join("artifacts")).await, &clock).await;
    let recipient = keygen(work.path());

    let mut made: Vec<String> = Vec::new();
    for _ in 0..3 {
        if let Some(previous) = made.last() {
            wait_for_new_set_id(previous);
        }
        assert_success(
            &backup(work.path(), &backup_role_url(&db), &recipient, 2),
            "backup.sh",
        );
        made.push(
            newest_set(work.path())
                .file_name()
                .expect("set name")
                .to_string_lossy()
                .into_owned(),
        );
    }
    assert_eq!(
        set_names(work.path()),
        made[1..].to_vec(),
        "KEEP=2 leaves the two newest sets"
    );
}

/// The path of a host file under the work directory, as the container sees it.
fn in_work(work: &Path, host: &Path) -> String {
    format!(
        "/work/{}",
        host.strip_prefix(work)
            .expect("inside the work directory")
            .display()
    )
}

/// Runs `restore.sh` for `set` into `url`, writing the artifacts under `volume`.
fn restore_into(work: &Path, set: &Path, url: &str, volume: &Path) -> Output {
    let set_arg = in_work(work, set);
    let volume_arg = in_work(work, volume);
    docker(
        work,
        "/usr/local/bin/restore.sh",
        &[("OLYMPUS_BACKUP_AGE_IDENTITY", "/work/key.txt".to_owned())],
        &[set_arg.as_str(), url, volume_arg.as_str()],
    )
}

#[tokio::test]
async fn backup_removes_stale_partials() {
    image();
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(Utc.with_ymd_and_hms(2026, 12, 25, 10, 0, 0).unwrap());
    let work = TempDir::new().expect("work dir");
    std::fs::create_dir_all(work.path().join("artifacts")).expect("artifact root");
    seed_artifacts(&db, &store_in(&work.path().join("artifacts")).await, &clock).await;
    let recipient = keygen(work.path());

    let sets = sets_dir(work.path());
    std::fs::create_dir_all(&sets).expect("sets dir");
    let stale = sets.join("20001231T000000Z.partial");
    let recent = sets.join("20001231T120000Z.partial");
    std::fs::create_dir(&stale).expect("stale partial");
    std::fs::create_dir(&recent).expect("recent partial");
    let two_days_ago = std::time::SystemTime::now() - Duration::from_secs(2 * 24 * 3600);
    std::fs::File::open(&stale)
        .expect("open stale partial")
        .set_modified(two_days_ago)
        .expect("age the stale partial");

    assert_success(
        &backup(work.path(), &backup_role_url(&db), &recipient, 7),
        "backup.sh",
    );
    assert!(
        !stale.exists(),
        "a partial older than 24 hours is removed when a backup starts"
    );
    assert!(
        recent.exists(),
        "a recent partial may belong to a run still writing"
    );
}

#[tokio::test]
async fn restore_ignores_lost_and_found() {
    image();
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(Utc.with_ymd_and_hms(2026, 12, 25, 10, 0, 0).unwrap());
    let work = TempDir::new().expect("work dir");
    std::fs::create_dir_all(work.path().join("artifacts")).expect("artifact root");
    seed_artifacts(&db, &store_in(&work.path().join("artifacts")).await, &clock).await;
    let recipient = keygen(work.path());
    assert_success(
        &backup(work.path(), &backup_role_url(&db), &recipient, 7),
        "backup.sh",
    );

    let cluster = sqlx::PgPool::connect(&db.url_for("postgres", "postgres"))
        .await
        .expect("connect cluster database");
    let target = format!("lf_{}", db.name);
    sqlx::query(&format!("CREATE DATABASE {target}"))
        .execute(&cluster)
        .await
        .expect("create restore database");
    // A filesystem root that a volume mount has formatted carries lost+found.
    let volume = work.path().join("restored-volume");
    std::fs::create_dir_all(volume.join("lost+found")).expect("lost+found");

    let url = in_container(&db.url_for("postgres", &target));
    let output = restore_into(work.path(), &newest_set(work.path()), &url, &volume);
    assert_success(&output, "restore.sh into a volume with lost+found");
    assert_eq!(
        files_under(&volume.join(OBJECTS_DIR)),
        5,
        "five restored files"
    );
}

#[tokio::test]
async fn restore_does_not_print_the_database_url() {
    image();
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(Utc.with_ymd_and_hms(2026, 12, 25, 10, 0, 0).unwrap());
    let work = TempDir::new().expect("work dir");
    std::fs::create_dir_all(work.path().join("artifacts")).expect("artifact root");
    seed_artifacts(&db, &store_in(&work.path().join("artifacts")).await, &clock).await;
    let recipient = keygen(work.path());
    assert_success(
        &backup(work.path(), &backup_role_url(&db), &recipient, 7),
        "backup.sh",
    );

    // Nothing listens on port 1, so the connection fails and the message must not echo the URL.
    let canary = "canary-pw-7f3a9c";
    let mut url =
        url::Url::parse("postgres://olympus_migrator@127.0.0.1:1/restore_missing").expect("URL");
    url.set_password(Some(canary)).expect("password");
    let volume = work.path().join("restored-volume");
    std::fs::create_dir_all(&volume).expect("volume");
    let output = restore_into(work.path(), &newest_set(work.path()), url.as_str(), &volume);
    assert_failed(&output, "restore to an unreachable database");
    let printed = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !printed.contains(canary),
        "the password is never printed: {printed}"
    );
    assert!(
        !printed.contains(url.as_str()),
        "the URL is never printed: {printed}"
    );
}

/// The fixture cluster, reached as its superuser, with the synthetic roles of the drill created.
async fn fixture_cluster() -> sqlx::PgPool {
    let cluster = sqlx::PgPool::connect(&cluster_url("postgres"))
        .await
        .expect("connect fixture cluster");
    let token = std::env::var("OLYMPUS_TEST_FIXTURE_TOKEN")
        .expect("OLYMPUS_TEST_FIXTURE_TOKEN is required for a disposable database fixture");
    roles::ensure_fixture_roles(
        &cluster,
        &roles::RolePasswords {
            migrator: TEST_MIGRATOR_PASSWORD.into(),
            app: TEST_APP_PASSWORD.into(),
            backup: TEST_BACKUP_PASSWORD.into(),
        },
        &token,
    )
    .await
    .expect("create test roles");
    cluster
}

/// The URL of `database` on the fixture cluster, as its superuser.
fn cluster_url(database: &str) -> String {
    let mut url = url::Url::parse(&require_database_url()).expect("valid URL");
    url.set_path(database);
    url.into()
}

/// The URL of `role` on `database`, with the synthetic password of the fixture roles.
fn role_url(role: &str, password: &str, database: &str) -> String {
    let mut url = url::Url::parse(&cluster_url(database)).expect("valid URL");
    url.set_username(role).expect("set user");
    url.set_password(Some(password)).expect("set password");
    url.into()
}

/// A new database on the fixture cluster that has no schema.
async fn scratch_database(cluster: &sqlx::PgPool) -> String {
    let name = format!("olympus_test_{}", uuid::Uuid::now_v7().simple());
    sqlx::query(&format!("CREATE DATABASE \"{name}\""))
        .execute(cluster)
        .await
        .expect("create database");
    name
}

/// A new database whose `olympus` schema is provisioned and empty, as a first install has it.
async fn provisioned_database(cluster: &sqlx::PgPool) -> String {
    let name = scratch_database(cluster).await;
    let admin = sqlx::PgPool::connect(&cluster_url(&name))
        .await
        .expect("connect provisioning");
    roles::bootstrap_database(&admin, &name)
        .await
        .expect("provision the empty schema");
    admin.close().await;
    name
}

/// The version of the highest successful migration in the ledger; the ledger must exist.
async fn ledger_version(pool: &sqlx::PgPool) -> i64 {
    sqlx::query_scalar(
        "SELECT coalesce(max(version), 0)::bigint FROM olympus._sqlx_migrations WHERE success",
    )
    .fetch_one(pool)
    .await
    .expect("migration ledger")
}

/// The manifest of one set directory, as JSON.
fn manifest_of(set: &Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(set.join("manifest.json")).expect("manifest"))
        .expect("manifest JSON")
}

/// The last non-empty stdout line of `output`, parsed as the JSON event a command prints.
fn last_event(output: &Output) -> serde_json::Value {
    let line = String::from_utf8_lossy(&output.stdout)
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .expect("the command prints its event")
        .to_owned();
    serde_json::from_str(&line).expect("event JSON")
}

#[tokio::test]
async fn bootstrap_backup_restores_and_opens_first_migration_gate() {
    image();
    let cluster = fixture_cluster().await;
    let source = provisioned_database(&cluster).await;
    let work = TempDir::new().expect("work dir");
    std::fs::create_dir_all(work.path().join("artifacts").join(OBJECTS_DIR))
        .expect("artifact objects");
    let recipient = keygen(work.path());
    let backup_url = role_url("olympus_backup", TEST_BACKUP_PASSWORD, &source);

    // The first backup of the empty schema, before any migration ledger exists.
    assert_success(
        &run_backup(work.path(), &backup_url, &recipient, 7, &["--bootstrap"]),
        "backup.sh --bootstrap",
    );
    let bootstrap_set = newest_set(work.path());
    let bootstrap_manifest = manifest_of(&bootstrap_set);
    assert_eq!(
        bootstrap_manifest["schema_version_max"], 0,
        "the bootstrap set holds schema version 0"
    );

    // Restore the encrypted set into a pristine database and an empty volume.
    let target = scratch_database(&cluster).await;
    let volume = work.path().join("restored-volume");
    std::fs::create_dir_all(&volume).expect("fresh volume");
    let output = restore_into(
        work.path(),
        &bootstrap_set,
        &in_container(&cluster_url(&target)),
        &volume,
    );
    assert_success(&output, "restore.sh of the version-0 set");
    let event = last_event(&output);
    assert_eq!(event["event"], "restored");
    assert_eq!(event["rows"], 0, "zero artifact rows");
    assert_eq!(event["files"], 0, "zero restored files");
    assert!(
        volume.join(OBJECTS_DIR).is_dir(),
        "the restored objects directory exists"
    );
    assert_eq!(files_under(&volume.join(OBJECTS_DIR)), 0, "and is empty");
    let restored = sqlx::PgPool::connect(&cluster_url(&target))
        .await
        .expect("connect restored");
    let tables: i64 =
        sqlx::query_scalar("SELECT count(*) FROM pg_tables WHERE schemaname = 'olympus'")
            .fetch_one(&restored)
            .await
            .expect("restored tables");
    assert_eq!(tables, 0, "the restored schema has no tables and no ledger");

    // The ordinary migration gate accepts the verified set, then migrates the fresh source.
    let backup_root = work.path().join("backup");
    let check = Command::new("cargo")
        .current_dir(repo_root())
        .args([
            "run",
            "--quiet",
            "-p",
            "olympus-migrate",
            "--",
            "check-backup",
        ])
        .env("OLYMPUS_BACKUP_ROOT", &backup_root)
        .output()
        .expect("cargo run olympus-migrate");
    assert_success(&check, "olympus-migrate check-backup");
    let migrator_url = role_url("olympus_migrator", TEST_MIGRATOR_PASSWORD, &source);
    let up = Command::new("cargo")
        .current_dir(repo_root())
        .args(["run", "--quiet", "-p", "olympus-migrate", "--", "up"])
        .env("OLYMPUS_BACKUP_ROOT", &backup_root)
        .env("OLYMPUS_MIGRATOR_DATABASE_URL", &migrator_url)
        .output()
        .expect("cargo run olympus-migrate");
    assert_success(&up, "olympus-migrate up");
    let migrated = last_event(&up);
    assert_eq!(migrated["event"], "migrated");
    assert!(
        migrated["applied"].as_u64().is_some_and(|n| n >= 1),
        "at least one migration is applied: {migrated}"
    );
    let source_admin = sqlx::PgPool::connect(&cluster_url(&source))
        .await
        .expect("connect source");
    assert!(
        ledger_version(&source_admin).await >= 1,
        "the source ledger advanced past version 0"
    );

    // A regular backup after the migration succeeds and records a positive schema version.
    let bootstrap_name = bootstrap_set
        .file_name()
        .expect("set name")
        .to_string_lossy()
        .into_owned();
    wait_for_new_set_id(&bootstrap_name);
    assert_success(
        &backup(work.path(), &backup_url, &recipient, 7),
        "the regular backup after the migration",
    );
    let regular = manifest_of(&newest_set(work.path()));
    assert!(
        regular["schema_version_max"]
            .as_i64()
            .is_some_and(|version| version > 0),
        "the regular set records a positive schema version: {regular}"
    );
}

#[tokio::test]
async fn bootstrap_backup_rejects_nonempty_or_already_migrated_schema() {
    image();
    let cluster = fixture_cluster().await;
    let work = TempDir::new().expect("work dir");
    std::fs::create_dir_all(work.path().join("artifacts").join(OBJECTS_DIR))
        .expect("artifact objects");
    let recipient = keygen(work.path());

    // A published marker from a migrated database, which the invalid inputs must leave alone.
    let migrated = TestDb::fresh().await;
    assert_success(
        &backup(work.path(), &backup_role_url(&migrated), &recipient, 7),
        "the first backup",
    );
    let latest_before = latest(work.path());
    let sets_before = set_names(work.path());

    // A nonempty schema without a ledger: the migrator created an enum type in it. pg_dump reads
    // a type without any grant, so the dump succeeds and only the guard can refuse the run.
    let nonempty = provisioned_database(&cluster).await;
    let migrator = sqlx::PgPool::connect(&role_url(
        "olympus_migrator",
        TEST_MIGRATOR_PASSWORD,
        &nonempty,
    ))
    .await
    .expect("connect as olympus_migrator");
    sqlx::query("CREATE TYPE olympus.stray AS ENUM ('a')")
        .execute(&migrator)
        .await
        .expect("create a stray type");
    migrator.close().await;

    // A database whose olympus schema was never provisioned.
    let missing = scratch_database(&cluster).await;

    for (what, url, reason) in [
        (
            "nonempty",
            role_url("olympus_backup", TEST_BACKUP_PASSWORD, &nonempty),
            Some("found: nonempty"),
        ),
        (
            "missing",
            role_url("olympus_backup", TEST_BACKUP_PASSWORD, &missing),
            Some("found: missing"),
        ),
        ("already migrated", backup_role_url(&migrated), None),
    ] {
        let output = run_backup(work.path(), &url, &recipient, 7, &["--bootstrap"]);
        assert_failed(&output, &format!("a bootstrap backup of the {what} schema"));
        if let Some(reason) = reason {
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                stderr.contains(reason),
                "the {what} schema is refused by the guard ({reason}): {stderr}"
            );
        }
        assert_no_partial_and_same_latest(work.path(), &latest_before, &sets_before);
    }

    // An unknown argument fails before anything is published.
    let output = run_backup(
        work.path(),
        &backup_role_url(&migrated),
        &recipient,
        7,
        &["--bogus"],
    );
    assert_failed(&output, "a backup with an unknown argument");
    assert_no_partial_and_same_latest(work.path(), &latest_before, &sets_before);
}

#[tokio::test]
async fn regular_backup_requires_the_migration_ledger() {
    image();
    let cluster = fixture_cluster().await;
    let work = TempDir::new().expect("work dir");
    std::fs::create_dir_all(work.path().join("artifacts").join(OBJECTS_DIR))
        .expect("artifact objects");
    let recipient = keygen(work.path());

    // An empty olympus schema with no migration ledger.
    let ledgerless = provisioned_database(&cluster).await;
    let output = backup(
        work.path(),
        &role_url("olympus_backup", TEST_BACKUP_PASSWORD, &ledgerless),
        &recipient,
        7,
    );
    assert_failed(&output, "an ordinary backup without the migration ledger");
    assert!(
        !work.path().join("backup").join("LATEST.json").exists(),
        "no marker is published"
    );
    assert!(set_names(work.path()).is_empty(), "no set is published");
}
