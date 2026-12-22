//! Acceptance tests for context packs, analyst briefs and attempt input pins (AC-01, T1).
//!
//! Each test runs against a disposable PostgreSQL (`OLYMPUS_TEST_DATABASE_URL`) and an artifact
//! store in a temporary directory. Repository facts come from an in-memory reader built from the
//! `repo-files` fixture, with the line rule of the contract.

// reason: test code may read the environment and the wall clock
#![allow(clippy::disallowed_methods)]

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use futures::StreamExt;
use olympus_app::{
    execution::Claim,
    workflow::{
        analyst_brief::{BriefSubmission, BriefSubmitError, SubmitBrief},
        attempt_pin::{AttemptInputPin, AttemptInputs, CurrentBriefError, PinError},
        context_pack::{ContextPackSubmission, SubmitContextPack, SubmitError},
        ledger::{AnalystBriefRow, ContextPackRow},
        repo::{RepoError, RepoReader},
    },
};
use olympus_domain::{
    domain::actor::Actor,
    ids::{ArtifactId, AttemptId, ProjectId, RunId},
    workflow::{
        analyst_brief::{BriefDoc, BriefError},
        attempt_pin::PinRejection,
        context_pack::{ContextPackDoc, PackError, PathFact},
        roles::Role,
    },
};
use olympus_postgres::{
    PgArtifactCatalog,
    storage::claims::{ClaimConfig, claim_next},
    workflow::{attempt_pin::PgAttemptInputs, context_pack::PgBriefLedger},
};
use olympus_testkit::{
    ManualClock, PvcStore, TestDb, artifact_service, fixtures::insert_ready_steps, new_id,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

/// Finding of the project that the context packs of these tests may cite.
const FINDING_ID: &str = "0196a5c0-0000-7000-8000-00000000f001";

fn source() -> String {
    "a".repeat(40)
}

fn actor() -> Actor {
    Actor::Machine("analyst-test".to_owned())
}

/// In-memory repository facts, built from the `repo-files` fixture.
struct FakeRepo {
    commits: BTreeSet<String>,
    files: BTreeMap<String, u32>,
    dirs: BTreeSet<String>,
    asked: Mutex<Vec<String>>,
}

impl FakeRepo {
    fn from_repo_files() -> Self {
        let mut repo = Self {
            commits: BTreeSet::from([source()]),
            files: BTreeMap::new(),
            dirs: BTreeSet::new(),
            asked: Mutex::new(Vec::new()),
        };
        let root = PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/analyst-brief/repo-files"
        ));
        scan(&root, &root, &mut repo);
        repo
    }

    fn shared() -> Arc<Self> {
        Arc::new(Self::from_repo_files())
    }

    fn with_commit(mut self, rev: &str) -> Self {
        self.commits.insert(rev.to_owned());
        self
    }

    fn with_lines(mut self, path: &str, lines: u32) -> Self {
        self.files.insert(path.to_owned(), lines);
        self
    }

    /// Paths that the reader was asked about, in call order.
    fn asked(&self) -> Vec<String> {
        self.asked.lock().expect("asked lock").clone()
    }
}

fn scan(root: &Path, dir: &Path, repo: &mut FakeRepo) {
    for entry in std::fs::read_dir(dir).expect("read the fixture directory") {
        let path = entry.expect("fixture entry").path();
        let rel = path
            .strip_prefix(root)
            .expect("path under the root")
            .to_string_lossy()
            .replace('\\', "/");
        if path.is_dir() {
            repo.dirs.insert(rel);
            scan(root, &path, repo);
        } else {
            let bytes = std::fs::read(&path).expect("read a fixture file");
            repo.files.insert(rel, line_count(&bytes));
        }
    }
}

/// Newlines, plus one when the last line has no newline; an empty file has no lines.
fn line_count(bytes: &[u8]) -> u32 {
    if bytes.is_empty() {
        return 0;
    }
    let newlines = bytes.iter().filter(|byte| **byte == b'\n').count();
    let lines = if bytes.last() == Some(&b'\n') {
        newlines
    } else {
        newlines + 1
    };
    u32::try_from(lines).expect("fixture line count fits")
}

#[async_trait]
impl RepoReader for FakeRepo {
    async fn has_commit(&self, rev: &str) -> Result<bool, RepoError> {
        Ok(self.commits.contains(rev))
    }

    async fn path_fact(&self, _rev: &str, path: &str) -> Result<PathFact, RepoError> {
        self.asked.lock().expect("asked lock").push(path.to_owned());
        Ok(match self.files.get(path) {
            Some(lines) => PathFact::File { lines: *lines },
            None if self.dirs.contains(path) => PathFact::NotAFile,
            None => PathFact::Absent,
        })
    }
}

/// A fresh database with one running run of eight ready agent steps and one prior finding.
struct World {
    db: TestDb,
    clock: Arc<ManualClock>,
    store: Arc<PvcStore>,
    _store_dir: tempfile::TempDir,
    project: ProjectId,
    run: RunId,
    task: Uuid,
}

impl World {
    async fn start() -> Self {
        let db = TestDb::fresh().await;
        let now = DateTime::from_timestamp_micros(Utc::now().timestamp_micros())
            .expect("current time fits PostgreSQL precision");
        let clock = Arc::new(ManualClock::new(now));
        let steps = insert_ready_steps(&db, 8, now).await;
        let (project, run, task): (Uuid, Uuid, Uuid) = sqlx::query_as(
            "SELECT s.project_id, s.run_id, r.task_id FROM olympus.step s JOIN olympus.run r ON r.id = s.run_id WHERE s.id = $1",
        )
        .bind(steps[0].as_uuid())
        .fetch_one(&db.admin)
        .await
        .expect("read the fixture run");
        sqlx::query(
            "INSERT INTO olympus.finding (id, project_id, run_id, kind, severity, summary, detail, created_at) VALUES ($1, $2, $3, 'prior_fixture', 'blocking', 'prior finding fixture', '{}', $4)",
        )
        .bind(Uuid::parse_str(FINDING_ID).expect("fixture finding id"))
        .bind(project)
        .bind(run)
        .bind(now)
        .execute(&db.admin)
        .await
        .expect("insert the prior finding");
        let store_dir = tempfile::tempdir().expect("temporary artifact directory");
        let store = PvcStore::open(store_dir.path().to_path_buf())
            .await
            .expect("open the artifact store");
        Self {
            db,
            clock,
            store: Arc::new(store),
            _store_dir: store_dir,
            project: ProjectId::from_uuid(project),
            run: RunId::from_uuid(run),
            task,
        }
    }

    /// A fixture document with the placeholders substituted for this run.
    fn fixture(&self, name: &str, pack: Option<Uuid>) -> Value {
        let path = format!(
            "{}/../../tests/fixtures/analyst-brief/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("cannot read {path}: {error}"));
        let text = text
            .replace("{{SOURCE_REVISION}}", &source())
            .replace("{{TASK_ID}}", &self.task.to_string())
            .replace(
                "{{PACK_ID}}",
                &pack.map(|id| id.to_string()).unwrap_or_default(),
            );
        serde_json::from_str(&text).expect("the fixture is JSON")
    }

    fn pack_service(&self, repo: Arc<FakeRepo>) -> ContextPackSubmission {
        ContextPackSubmission::new(
            Arc::new(PgBriefLedger::new(self.db.app.clone(), self.clock.clone())),
            Arc::new(PgArtifactCatalog::new(self.db.app.clone())),
            self.store.clone(),
            repo,
            self.clock.clone(),
        )
    }

    fn brief_service(&self) -> BriefSubmission {
        BriefSubmission::new(
            Arc::new(PgBriefLedger::new(self.db.app.clone(), self.clock.clone())),
            Arc::new(PgArtifactCatalog::new(self.db.app.clone())),
            self.store.clone(),
            self.clock.clone(),
        )
    }

    fn pins(&self) -> PgAttemptInputs {
        PgAttemptInputs::new(self.db.app.clone(), self.clock.clone())
    }

    async fn claim(&self, worker: &str) -> Claim {
        claim_next(
            &self.db.app,
            self.clock.as_ref(),
            worker,
            &ClaimConfig::default(),
        )
        .await
        .ok()
        .flatten()
        .expect("a ready step is claimed")
    }

    async fn submit_pack(
        &self,
        repo: Arc<FakeRepo>,
        doc: ContextPackDoc,
    ) -> Result<ContextPackRow, SubmitError> {
        let service = self.pack_service(repo);
        service
            .execute(
                &actor(),
                SubmitContextPack {
                    project_id: self.project,
                    run_id: self.run,
                    explorer_attempt_id: None,
                    doc,
                },
            )
            .await
    }

    async fn submit_brief(
        &self,
        expected: Option<i32>,
        reason: &str,
        doc: BriefDoc,
    ) -> Result<AnalystBriefRow, BriefSubmitError> {
        let service = self.brief_service();
        service
            .execute(
                &actor(),
                SubmitBrief {
                    project_id: self.project,
                    run_id: self.run,
                    analyst_attempt_id: None,
                    expected_current_revision: expected,
                    reason: reason.to_owned(),
                    doc,
                },
            )
            .await
    }

    /// Submits a pack that must be rejected, and checks that exactly one finding is recorded.
    async fn reject_pack(&self, repo: Arc<FakeRepo>, doc: ContextPackDoc) -> Vec<PackError> {
        let before = self.findings("context_pack_rejected").await;
        let errors = match self.submit_pack(repo, doc).await {
            Err(SubmitError::Rejected(errors)) => errors,
            Err(_) => panic!("the pack must be rejected with pack errors"),
            Ok(_) => panic!("the pack must be rejected"),
        };
        assert_eq!(
            self.findings("context_pack_rejected").await,
            before + 1,
            "one finding is recorded for the rejected pack"
        );
        errors
    }

    /// Submits a brief that must be rejected, and checks that exactly one finding is recorded.
    async fn reject_brief(
        &self,
        expected: Option<i32>,
        reason: &str,
        doc: BriefDoc,
    ) -> Vec<BriefError> {
        let before = self.findings("brief_rejected").await;
        let errors = match self.submit_brief(expected, reason, doc).await {
            Err(BriefSubmitError::Rejected(errors)) => errors,
            Err(_) => panic!("the brief must be rejected with brief errors"),
            Ok(_) => panic!("the brief must be rejected"),
        };
        assert_eq!(
            self.findings("brief_rejected").await,
            before + 1,
            "one finding is recorded for the rejected brief"
        );
        errors
    }

    /// Accepts the complete context pack of the fixture for this run.
    async fn accept_pack(&self) -> ContextPackRow {
        let doc = pack_doc(self.fixture("pack_valid.json", None));
        accepted(
            self.submit_pack(FakeRepo::shared(), doc).await,
            "the complete context pack",
        )
    }

    /// Accepts revision 1 of the fixture brief against `pack`.
    async fn accept_brief(&self, pack: &ContextPackRow) -> AnalystBriefRow {
        let doc = brief_doc(self.fixture("brief_valid.json", Some(pack.id)));
        accepted(
            self.submit_brief(None, "initial", doc).await,
            "the initial brief",
        )
    }

    /// Pins the current brief and pack to the claimed attempt for `role`.
    async fn pin(&self, claim: &Claim, role: Role, source_revision: &str) -> AttemptInputPin {
        let pins = self.pins();
        accepted(
            pins.pin_attempt_inputs(claim, role, source_revision).await,
            "the attempt pins its inputs",
        )
    }

    /// Reads the stored artifact bytes of this run through the artifact service.
    async fn artifact_bytes(&self, artifact: ArtifactId) -> Vec<u8> {
        let (_view, mut object) =
            artifact_service::open(&self.db.app, &*self.store, self.project, artifact)
                .await
                .expect("the stored artifact opens");
        let mut bytes = Vec::new();
        while let Some(chunk) = object.stream.next().await {
            bytes.extend_from_slice(&chunk.expect("artifact chunk"));
        }
        bytes
    }

    async fn artifact_json(&self, artifact: ArtifactId) -> Value {
        serde_json::from_slice(&self.artifact_bytes(artifact).await).expect("the artifact is JSON")
    }

    /// Counts rows of this run; `sql` takes the run id as `$1`.
    async fn count(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sql)
            .bind(self.run.as_uuid())
            .fetch_one(&self.db.admin)
            .await
            .expect("count rows")
    }

    async fn findings(&self, kind: &str) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM olympus.finding WHERE run_id = $1 AND kind = $2")
            .bind(self.run.as_uuid())
            .bind(kind)
            .fetch_one(&self.db.admin)
            .await
            .expect("count findings")
    }

    /// Workflow history events of this run, in commit order.
    async fn history(&self) -> Vec<String> {
        sqlx::query_scalar(
            "SELECT event_name FROM olympus.execution_history WHERE run_id = $1 AND event_name LIKE 'workflow.%' ORDER BY seq",
        )
        .bind(self.run.as_uuid())
        .fetch_all(&self.db.admin)
        .await
        .expect("read the workflow history")
    }

    async fn pin_row(&self, attempt: AttemptId) -> (Uuid, Uuid, DateTime<Utc>) {
        sqlx::query_as(
            "SELECT brief_id, context_pack_id, pinned_at FROM olympus.attempt_input_pin WHERE attempt_id = $1",
        )
        .bind(attempt.as_uuid())
        .fetch_one(&self.db.admin)
        .await
        .expect("read the attempt pin")
    }
}

fn accepted<T, E>(result: Result<T, E>, what: &str) -> T {
    match result {
        Ok(value) => value,
        Err(_) => panic!("{what} must be accepted"),
    }
}

fn pack_doc(value: Value) -> ContextPackDoc {
    serde_json::from_value(value).expect("the pack document has the contract shape")
}

fn brief_doc(value: Value) -> BriefDoc {
    serde_json::from_value(value).expect("the brief document has the contract shape")
}

/// The brief fixture with criterion AC-1 reworded for requirement revision `n`.
fn revised_brief(w: &World, pack: Uuid, n: u32) -> BriefDoc {
    let mut value = w.fixture("brief_valid.json", Some(pack));
    value["criteria"][0]["text"] = json!(format!(
        "The analyst brief keeps requirement revision {n} immutable."
    ));
    brief_doc(value)
}

#[tokio::test]
async fn pack_accepts_complete_pack() {
    let w = World::start().await;
    let doc = pack_doc(w.fixture("pack_valid.json", None));
    assert!(!doc.files.is_empty() && !doc.conventions.is_empty());
    assert!(!doc.test_commands.is_empty() && !doc.decisions.is_empty());
    assert!(!doc.prior_findings.is_empty() && !doc.similar_tasks.is_empty());
    let (files, conventions, commands) = (
        doc.files.len(),
        doc.conventions.len(),
        doc.test_commands.len(),
    );
    let expected = serde_json::to_value(&doc).expect("the pack serializes");

    let row = accepted(
        w.submit_pack(FakeRepo::shared(), doc).await,
        "the complete context pack",
    );

    assert_eq!(row.revision, 1);
    assert_eq!(row.source_revision, source());
    assert_eq!(
        w.artifact_json(row.artifact_id).await,
        expected,
        "the stored artifact is the submitted document"
    );
    let summary: Value =
        sqlx::query_scalar("SELECT summary FROM olympus.context_pack WHERE id = $1")
            .bind(row.id)
            .fetch_one(&w.db.admin)
            .await
            .expect("read the pack summary");
    assert_eq!(
        summary,
        json!({"files": files, "conventions": conventions, "test_commands": commands})
    );
    assert_eq!(w.history().await, ["workflow.context_pack.accepted"]);
    let payload: Value = sqlx::query_scalar(
        "SELECT payload FROM olympus.execution_history WHERE run_id = $1 AND event_name = 'workflow.context_pack.accepted'",
    )
    .bind(w.run.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .expect("read the pack history payload");
    assert_eq!(
        payload,
        json!({
            "schema_version": 1,
            "context_pack_id": row.id.to_string(),
            "revision": 1,
            "source_revision": source(),
            "files": files
        })
    );
}

#[tokio::test]
async fn pack_rejects_missing_path() {
    let w = World::start().await;
    let doc = pack_doc(w.fixture("pack_missing_path.json", None));

    let errors = w.reject_pack(FakeRepo::shared(), doc).await;

    assert!(
        errors
            .iter()
            .any(|e| matches!(e, PackError::MissingPath(path) if path == "src/missing.rs")),
        "the missing path is named"
    );
    assert_eq!(
        w.count("SELECT count(*) FROM olympus.context_pack WHERE run_id = $1")
            .await,
        0,
        "no pack is stored"
    );
}

#[tokio::test]
async fn pack_rejects_range_past_eof() {
    let w = World::start().await;
    let doc = pack_doc(w.fixture("pack_range_past_eof.json", None));

    let errors = w.reject_pack(FakeRepo::shared(), doc).await;

    assert!(
        errors.iter().any(|e| matches!(
            e,
            PackError::RangeOutsideFile { path, end: 41, line_count: 40 } if path == "src/lib.rs"
        )),
        "a range past the 40-line file is rejected"
    );
    assert_eq!(
        w.count("SELECT count(*) FROM olympus.context_pack WHERE run_id = $1")
            .await,
        0,
        "no pack is stored"
    );
}

#[tokio::test]
async fn pack_rejects_empty_file_range() {
    let w = World::start().await;
    let mut value = w.fixture("pack_valid.json", None);
    value["files"][0] = json!({
        "path": "src/empty.rs",
        "start_line": 1,
        "end_line": 1,
        "why": "An empty file cannot hold a line range."
    });

    let errors = w.reject_pack(FakeRepo::shared(), pack_doc(value)).await;

    assert!(
        errors.iter().any(|e| matches!(
            e,
            PackError::RangeOutsideFile { path, end: 1, line_count: 0 } if path == "src/empty.rs"
        )),
        "a line range on a file with no lines is rejected"
    );
    assert_eq!(
        w.count("SELECT count(*) FROM olympus.context_pack WHERE run_id = $1")
            .await,
        0,
        "no pack is stored"
    );
}

#[tokio::test]
async fn pack_rejects_unsafe_path() {
    let w = World::start().await;
    let repo = FakeRepo::shared();
    let unsafe_paths = ["../x", "/etc/passwd", "a\\b"];
    for path in unsafe_paths {
        let mut value = w.fixture("pack_unsafe_path.json", None);
        value["files"][0]["path"] = json!(path);

        let errors = w.reject_pack(repo.clone(), pack_doc(value)).await;

        assert!(
            errors
                .iter()
                .any(|e| matches!(e, PackError::UnsafePath(named) if named == path)),
            "{path} is rejected as unsafe"
        );
    }
    assert!(
        repo.asked()
            .iter()
            .all(|asked| !unsafe_paths.contains(&asked.as_str())),
        "the reader is never asked about an unsafe path"
    );
    assert_eq!(
        w.count("SELECT count(*) FROM olympus.context_pack WHERE run_id = $1")
            .await,
        0,
        "no pack is stored"
    );
}

#[tokio::test]
async fn pack_rejects_wrong_source_revision() {
    let w = World::start().await;
    let mut value = w.fixture("pack_valid.json", None);
    value["source_revision"] = json!("b".repeat(40));

    let errors = w.reject_pack(FakeRepo::shared(), pack_doc(value)).await;

    assert!(
        errors
            .iter()
            .any(|e| matches!(e, PackError::SourceRevisionMismatch { .. })),
        "a pack for another source revision is rejected"
    );
    assert_eq!(
        w.count("SELECT count(*) FROM olympus.context_pack WHERE run_id = $1")
            .await,
        0,
        "no pack is stored"
    );
}

#[tokio::test]
async fn pack_rejects_unknown_prior_finding_and_task() {
    let w = World::start().await;
    let (finding, task) = (new_id(), new_id());
    let mut value = w.fixture("pack_valid.json", None);
    value["prior_findings"] = json!([finding.to_string()]);
    value["similar_tasks"] = json!([task.to_string()]);

    let errors = w.reject_pack(FakeRepo::shared(), pack_doc(value)).await;

    assert!(
        errors
            .iter()
            .any(|e| matches!(e, PackError::UnknownFinding(id) if *id == finding)),
        "a finding that the project does not have is rejected"
    );
    assert!(
        errors
            .iter()
            .any(|e| matches!(e, PackError::UnknownTask(id) if *id == task)),
        "a task that the project does not have is rejected"
    );
    assert_eq!(
        w.count("SELECT count(*) FROM olympus.context_pack WHERE run_id = $1")
            .await,
        0,
        "no pack is stored"
    );
}

#[tokio::test]
async fn pack_rejects_empty_files_or_commands() {
    let w = World::start().await;
    let mut no_files = w.fixture("pack_valid.json", None);
    no_files["files"] = json!([]);

    let errors = w.reject_pack(FakeRepo::shared(), pack_doc(no_files)).await;
    assert!(
        errors
            .iter()
            .any(|e| matches!(e, PackError::Empty("files"))),
        "a pack with no files is rejected"
    );

    let no_commands = w.fixture("pack_empty_commands.json", None);
    let errors = w
        .reject_pack(FakeRepo::shared(), pack_doc(no_commands))
        .await;
    assert!(
        errors
            .iter()
            .any(|e| matches!(e, PackError::Empty("test_commands"))),
        "a pack with no test commands is rejected"
    );
    assert_eq!(
        w.count("SELECT count(*) FROM olympus.context_pack WHERE run_id = $1")
            .await,
        0,
        "no pack is stored"
    );
}

#[tokio::test]
async fn pack_rejects_oversize_span() {
    let w = World::start().await;
    let repo = Arc::new(FakeRepo::from_repo_files().with_lines("src/lib.rs", 2001));
    let mut value = w.fixture("pack_valid.json", None);
    value["files"][0]["end_line"] = json!(2001);

    let errors = w.reject_pack(repo, pack_doc(value)).await;

    assert!(
        errors
            .iter()
            .any(|e| matches!(e, PackError::TooLarge("span"))),
        "a range of 2001 lines is over the span limit"
    );
    assert_eq!(
        w.count("SELECT count(*) FROM olympus.context_pack WHERE run_id = $1")
            .await,
        0,
        "no pack is stored"
    );
}

#[tokio::test]
async fn brief_persists_artifact_and_revision_1() {
    let w = World::start().await;
    let pack = w.accept_pack().await;
    let doc = brief_doc(w.fixture("brief_valid.json", Some(pack.id)));
    assert!(!doc.interfaces.is_empty());
    let expected = serde_json::to_value(&doc).expect("the brief serializes");
    let (criteria, cases) = (doc.criteria.len(), doc.cases.len());

    let row = accepted(
        w.submit_brief(None, "initial", doc).await,
        "the initial brief",
    );

    assert_eq!(row.revision, 1);
    assert_eq!(row.supersedes_id, None);
    assert_eq!(row.context_pack_id, pack.id);
    assert_eq!(
        w.artifact_json(row.artifact_id).await,
        expected,
        "the stored artifact is the submitted brief"
    );
    let bytes = w.artifact_bytes(row.artifact_id).await;
    assert_eq!(
        row.content_sha256.as_slice(),
        Sha256::digest(&bytes).as_slice(),
        "the brief row pins the artifact checksum"
    );
    let (name, media_type): (String, String) =
        sqlx::query_as("SELECT name, media_type FROM olympus.artifact WHERE id = $1")
            .bind(row.artifact_id.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .expect("read the brief artifact");
    assert_eq!(name, "analyst-brief-r1.json");
    assert_eq!(media_type, "application/json");
    let counts: (i32, i32) = sqlx::query_as(
        "SELECT criteria_count, case_count FROM olympus.analyst_brief WHERE id = $1",
    )
    .bind(row.id)
    .fetch_one(&w.db.admin)
    .await
    .expect("read the brief counts");
    assert_eq!(counts, (criteria as i32, cases as i32));
    assert_eq!(
        w.history().await,
        ["workflow.context_pack.accepted", "workflow.brief.accepted"]
    );
}

#[tokio::test]
async fn brief_revisions_are_distinct() {
    let w = World::start().await;
    let pack = w.accept_pack().await;
    let first = accepted(
        w.submit_brief(
            None,
            "initial",
            brief_doc(w.fixture("brief_valid.json", Some(pack.id))),
        )
        .await,
        "revision 1",
    );
    let second = accepted(
        w.submit_brief(
            Some(1),
            "criteria changed for the request",
            revised_brief(&w, pack.id, 2),
        )
        .await,
        "revision 2",
    );
    let third = accepted(
        w.submit_brief(
            Some(2),
            "the request changed again",
            revised_brief(&w, pack.id, 3),
        )
        .await,
        "revision 3",
    );

    assert_eq!((first.revision, second.revision, third.revision), (1, 2, 3));
    assert_eq!(first.supersedes_id, None);
    assert_eq!(second.supersedes_id, Some(first.id));
    assert_eq!(third.supersedes_id, Some(second.id));
    let digests: BTreeSet<[u8; 32]> = [
        first.content_sha256,
        second.content_sha256,
        third.content_sha256,
    ]
    .into_iter()
    .collect();
    assert_eq!(digests.len(), 3, "each revision has its own checksum");
}

/// A brief fixture name with the predicate that its rejection must satisfy.
type BriefCase = (&'static str, fn(&BriefError) -> bool);

#[tokio::test]
async fn brief_rejections() {
    let w = World::start().await;
    let pack = w.accept_pack().await;
    let cases: [BriefCase; 7] = [
        ("brief_no_criteria.json", |e: &BriefError| {
            matches!(e, BriefError::NoCriteria)
        }),
        ("brief_short_criterion.json", |e: &BriefError| {
            matches!(e, BriefError::CriterionLength { len: 19, .. })
        }),
        ("brief_placeholder.json", |e: &BriefError| {
            matches!(e, BriefError::Placeholder { .. })
        }),
        ("brief_case_without_criterion.json", |e: &BriefError| {
            matches!(e, BriefError::CaseWithoutCriterion(_))
        }),
        ("brief_unknown_criterion.json", |e: &BriefError| {
            matches!(e, BriefError::UnknownCriterion { .. })
        }),
        ("brief_uncovered_criterion.json", |e: &BriefError| {
            matches!(e, BriefError::UncoveredCriterion(_))
        }),
        ("brief_no_interfaces.json", |e: &BriefError| {
            matches!(e, BriefError::NoInterfaces)
        }),
    ];
    for (name, expected) in cases {
        let errors = w
            .reject_brief(None, "initial", brief_doc(w.fixture(name, Some(pack.id))))
            .await;
        assert!(errors.iter().any(expected), "{name} is rejected");
        assert_eq!(
            w.count("SELECT count(*) FROM olympus.analyst_brief WHERE run_id = $1")
                .await,
            0,
            "{name}: no brief is stored"
        );
    }

    let mut stale = w.fixture("brief_valid.json", Some(pack.id));
    stale["task_revision"] = json!(0);
    let errors = w.reject_brief(None, "initial", brief_doc(stale)).await;
    assert!(
        errors
            .iter()
            .any(|e| matches!(e, BriefError::StaleTaskRevision { .. })),
        "a task revision lower than the run's is rejected"
    );
    assert_eq!(
        w.count("SELECT count(*) FROM olympus.analyst_brief WHERE run_id = $1")
            .await,
        0,
        "the stale brief is not stored"
    );

    let mut foreign = w.fixture("brief_valid.json", Some(pack.id));
    foreign["context_pack_id"] = json!(new_id().to_string());
    let errors = w.reject_brief(None, "initial", brief_doc(foreign)).await;
    assert!(
        errors
            .iter()
            .any(|e| matches!(e, BriefError::ContextPackMismatch)),
        "a brief that cites another pack is rejected"
    );
    assert_eq!(
        w.count("SELECT count(*) FROM olympus.analyst_brief WHERE run_id = $1")
            .await,
        0,
        "the mismatched brief is not stored"
    );
}

#[tokio::test]
async fn developer_and_qa_pin_same_revision() {
    let w = World::start().await;
    let pack = w.accept_pack().await;
    let brief = w.accept_brief(&pack).await;
    let developer = w.claim("developer-worker").await;
    let qa = w.claim("qa-worker").await;
    let pins = w.pins();

    let revision = source();
    let (developer_pin, qa_pin) = tokio::join!(
        pins.pin_attempt_inputs(&developer, Role::Developer, &revision),
        pins.pin_attempt_inputs(&qa, Role::Qa, &revision),
    );
    let developer_pin = accepted(developer_pin, "the developer pins its inputs");
    let qa_pin = accepted(qa_pin, "the QA attempt pins its inputs");

    assert_eq!(developer_pin.brief_id, brief.id);
    assert_eq!(qa_pin.brief_id, brief.id);
    assert_eq!(developer_pin.context_pack_id, pack.id);
    assert_eq!(qa_pin.context_pack_id, pack.id);
    assert_eq!(
        w.count("SELECT count(*) FROM olympus.attempt_input_pin WHERE run_id = $1")
            .await,
        2
    );
}

#[tokio::test]
async fn pin_is_idempotent() {
    let w = World::start().await;
    let pack = w.accept_pack().await;
    let brief = w.accept_brief(&pack).await;
    let claim = w.claim("developer-worker").await;

    let first = w.pin(&claim, Role::Developer, &source()).await;
    let second = w.pin(&claim, Role::Developer, &source()).await;

    assert_eq!(first.brief_id, brief.id);
    assert_eq!(second.brief_id, first.brief_id);
    assert_eq!(second.context_pack_id, first.context_pack_id);
    assert_eq!(
        w.count("SELECT count(*) FROM olympus.attempt_input_pin WHERE run_id = $1")
            .await,
        1,
        "a repeated pin stores one row"
    );
    assert_eq!(
        w.history()
            .await
            .iter()
            .filter(|event| event.as_str() == "workflow.attempt.inputs_pinned")
            .count(),
        1,
        "the pin is recorded once"
    );
}

#[tokio::test]
async fn oracle_pins_same_revision() {
    let w = World::start().await;
    let pack = w.accept_pack().await;
    let brief = w.accept_brief(&pack).await;
    let claim = w.claim("oracle-worker").await;

    let pin = w.pin(&claim, Role::Oracle, &source()).await;

    assert_eq!(pin.brief_id, brief.id);
    assert_eq!(pin.context_pack_id, pack.id);
}

#[tokio::test]
async fn pin_rejects_roles_without_pin() {
    let w = World::start().await;
    let pack = w.accept_pack().await;
    let _brief = w.accept_brief(&pack).await;
    let claim = w.claim("explorer-worker").await;
    let pins = w.pins();

    let explorer = pins
        .pin_attempt_inputs(&claim, Role::Explorer, &source())
        .await;
    assert!(
        matches!(
            explorer,
            Err(PinError::Rejected(PinRejection::RoleNotPinned(
                Role::Explorer
            )))
        ),
        "the explorer is not pinned"
    );
    let analyst = pins
        .pin_attempt_inputs(&claim, Role::Analyst, &source())
        .await;
    assert!(
        matches!(
            analyst,
            Err(PinError::Rejected(PinRejection::RoleNotPinned(
                Role::Analyst
            )))
        ),
        "the analyst is not pinned"
    );
    assert_eq!(
        w.count("SELECT count(*) FROM olympus.attempt_input_pin WHERE run_id = $1")
            .await,
        0,
        "no pin is stored for these roles"
    );
}

#[tokio::test]
async fn requirement_change_creates_revision_2() {
    let w = World::start().await;
    let pack = w.accept_pack().await;
    let first = w.accept_brief(&pack).await;

    let short = w
        .reject_brief(Some(1), "too short", revised_brief(&w, pack.id, 2))
        .await;
    assert!(
        short
            .iter()
            .any(|e| matches!(e, BriefError::InvalidReason { len: 9 })),
        "a reason of 9 characters is rejected"
    );

    let reason = "the requirement changed to add audit logging";
    let second = accepted(
        w.submit_brief(Some(1), reason, revised_brief(&w, pack.id, 2))
            .await,
        "revision 2",
    );
    assert_eq!(second.revision, 2);
    assert_eq!(second.supersedes_id, Some(first.id));
    assert_eq!(
        w.history().await,
        [
            "workflow.context_pack.accepted",
            "workflow.brief.accepted",
            "workflow.brief.rejected",
            "workflow.brief.revised",
        ]
    );
    let payload: Value = sqlx::query_scalar(
        "SELECT payload FROM olympus.execution_history WHERE run_id = $1 AND event_name = 'workflow.brief.revised'",
    )
    .bind(w.run.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .expect("read the revision history payload");
    assert_eq!(
        payload,
        json!({
            "schema_version": 1,
            "brief_id": second.id.to_string(),
            "revision": 2,
            "supersedes_id": first.id.to_string(),
            "reason": reason
        })
    );
}

#[tokio::test]
async fn stale_expected_revision_rejected() {
    let w = World::start().await;
    let pack = w.accept_pack().await;
    let _first = w.accept_brief(&pack).await;

    let errors = w
        .reject_brief(
            None,
            "late duplicate submission",
            revised_brief(&w, pack.id, 2),
        )
        .await;

    assert!(
        errors
            .iter()
            .any(|e| matches!(e, BriefError::StaleRevision { current: 1 })),
        "a submission without the current revision is stale"
    );
    assert_eq!(
        w.count("SELECT count(*) FROM olympus.analyst_brief WHERE run_id = $1")
            .await,
        1,
        "only revision 1 is stored"
    );
}

#[tokio::test]
async fn concurrent_revisions_one_wins() {
    let w = World::start().await;
    let pack = w.accept_pack().await;
    let _first = w.accept_brief(&pack).await;

    let (left, right) = tokio::join!(
        w.submit_brief(
            Some(1),
            "first concurrent requirement change",
            revised_brief(&w, pack.id, 2),
        ),
        w.submit_brief(
            Some(1),
            "second concurrent requirement change",
            revised_brief(&w, pack.id, 3),
        ),
    );

    let mut winners = 0;
    for outcome in [left, right] {
        match outcome {
            Ok(row) => {
                assert_eq!(row.revision, 2, "the winner takes revision 2");
                winners += 1;
            }
            Err(BriefSubmitError::Rejected(errors)) => assert!(
                errors
                    .iter()
                    .any(|e| matches!(e, BriefError::StaleRevision { current: 2 })),
                "the loser is stale at revision 2"
            ),
            Err(_) => panic!("the loser must be rejected as a stale revision"),
        }
    }
    assert_eq!(winners, 1, "exactly one submitter wins");
    assert_eq!(
        w.count("SELECT count(*) FROM olympus.analyst_brief WHERE run_id = $1")
            .await,
        2,
        "revision 1 and the winner are stored"
    );
    assert_eq!(
        w.findings("brief_rejected").await,
        1,
        "the loser's rejection is recorded"
    );
}

#[tokio::test]
async fn stale_verification_denied() {
    let w = World::start().await;
    let pack = w.accept_pack().await;
    let first = w.accept_brief(&pack).await;
    let pins = w.pins();
    assert!(
        pins.require_current(w.run, first.id).await.is_ok(),
        "revision 1 is current before a change"
    );

    let second = accepted(
        w.submit_brief(
            Some(1),
            "the requirement changed to add audit logging",
            revised_brief(&w, pack.id, 2),
        )
        .await,
        "revision 2",
    );

    match pins.require_current(w.run, first.id).await {
        Err(CurrentBriefError::Brief(BriefError::Superseded {
            current_revision, ..
        })) => assert_eq!(current_revision, 2),
        Err(_) => panic!("revision 1 must be denied as superseded"),
        Ok(()) => panic!("revision 1 must not stay current after revision 2"),
    }
    assert!(
        pins.require_current(w.run, second.id).await.is_ok(),
        "revision 2 is current"
    );
}

#[tokio::test]
async fn attempts_after_revision_pin_new_revision() {
    let w = World::start().await;
    let pack = w.accept_pack().await;
    let first = w.accept_brief(&pack).await;
    let early = w.claim("developer-early").await;
    let early_pin = w.pin(&early, Role::Developer, &source()).await;
    assert_eq!(early_pin.brief_id, first.id);
    let before = w.pin_row(early.attempt_id).await;

    let second = accepted(
        w.submit_brief(
            Some(1),
            "the requirement changed to add audit logging",
            revised_brief(&w, pack.id, 2),
        )
        .await,
        "revision 2",
    );
    let late = w.claim("developer-late").await;
    let late_pin = w.pin(&late, Role::Developer, &source()).await;

    assert_eq!(
        late_pin.brief_id, second.id,
        "a new attempt pins revision 2"
    );
    assert_eq!(
        w.pin_row(early.attempt_id).await,
        before,
        "the earlier pin is unchanged"
    );
}

#[tokio::test]
async fn rework_reuses_pack_same_source() {
    let w = World::start().await;
    let pack = w.accept_pack().await;
    let _brief = w.accept_brief(&pack).await;
    let first = w.claim("developer-1").await;
    let first_pin = w.pin(&first, Role::Developer, &source()).await;
    let rework = w.claim("developer-rework").await;

    let rework_pin = w.pin(&rework, Role::Developer, &source()).await;

    assert_eq!(first_pin.context_pack_id, pack.id);
    assert_eq!(
        rework_pin.context_pack_id, first_pin.context_pack_id,
        "the rework attempt reuses the context pack"
    );
}

#[tokio::test]
async fn source_change_requires_new_pack() {
    let w = World::start().await;
    let first_pack = w.accept_pack().await;
    let brief = w.accept_brief(&first_pack).await;
    let pins = w.pins();
    let old = source();
    let new = "b".repeat(40);
    sqlx::query("UPDATE olympus.run SET source_revision = $1 WHERE id = $2")
        .bind(&new)
        .bind(w.run.as_uuid())
        .execute(&w.db.admin)
        .await
        .expect("move the run to the new source revision");

    let claim = w.claim("developer-1").await;
    match pins.pin_attempt_inputs(&claim, Role::Developer, &new).await {
        Err(PinError::Rejected(PinRejection::NoContextPack { source_revision })) => {
            assert_eq!(source_revision, new, "no pack exists for the new revision");
        }
        _ => panic!("pinning the new revision without a pack must be rejected"),
    }

    let repo = Arc::new(FakeRepo::from_repo_files().with_commit(&new));
    let mut value = w.fixture("pack_valid.json", None);
    value["source_revision"] = json!(new);
    let second_pack = accepted(
        w.submit_pack(repo, pack_doc(value)).await,
        "the pack for the new source revision",
    );
    assert_eq!(second_pack.revision, 2, "the new source gets revision 2");

    let claim = w.claim("developer-2").await;
    match pins.pin_attempt_inputs(&claim, Role::Developer, &new).await {
        Err(PinError::Rejected(PinRejection::ContextPackStale {
            pack_source,
            source_revision,
        })) => {
            assert_eq!(pack_source, old, "the brief still cites the old pack");
            assert_eq!(source_revision, new);
        }
        _ => panic!("a brief tied to the old pack must not pin the new source"),
    }
    assert_eq!(brief.context_pack_id, first_pack.id);
}

#[tokio::test]
async fn append_only_tables_deny_update_delete() {
    let w = World::start().await;
    let pack = w.accept_pack().await;
    let _brief = w.accept_brief(&pack).await;
    let claim = w.claim("developer-1").await;
    w.pin(&claim, Role::Developer, &source()).await;

    for table in ["context_pack", "analyst_brief", "attempt_input_pin"] {
        for sql in [
            format!("UPDATE olympus.{table} SET project_id = project_id"),
            format!("DELETE FROM olympus.{table}"),
        ] {
            let error = sqlx::query(&sql)
                .execute(&w.db.app)
                .await
                .expect_err("the app role must not change an append-only row");
            let code = error
                .as_database_error()
                .and_then(|database| database.code())
                .map(|code| code.to_string());
            assert!(
                matches!(code.as_deref(), Some("55000" | "42501")),
                "{sql}: SQLSTATE {code:?}"
            );
        }
        assert_eq!(
            w.count(&format!(
                "SELECT count(*) FROM olympus.{table} WHERE run_id = $1"
            ))
            .await,
            1,
            "{table} keeps its row"
        );
    }
}

/// A pack mutation, the rejection it must cause, and a label for failures.
type PackCase = (&'static str, fn(&mut Value), fn(&PackError) -> bool);

/// A brief mutation, the rejection it must cause, and a label for failures.
type BriefMutation = (&'static str, fn(&mut Value), fn(&BriefError) -> bool);

#[tokio::test]
async fn pack_rejects_invalid_references() {
    let w = World::start().await;
    let cases: [PackCase; 5] = [
        (
            "convention source_path that does not exist",
            |v: &mut Value| v["conventions"][0]["source_path"] = json!("docs/none.md"),
            |e: &PackError| matches!(e, PackError::MissingPath(p) if p == "docs/none.md"),
        ),
        (
            "convention line past the end of its file",
            |v: &mut Value| v["conventions"][0]["line"] = json!(13),
            |e: &PackError| matches!(e, PackError::RangeOutsideFile { path, line_count: 12, .. } if path == "AGENTS.md"),
        ),
        (
            "range whose start is after its end",
            |v: &mut Value| {
                v["files"][0]["start_line"] = json!(5);
                v["files"][0]["end_line"] = json!(3);
            },
            |e: &PackError| {
                matches!(
                    e,
                    PackError::InvalidRange {
                        start: 5,
                        end: 3,
                        ..
                    }
                )
            },
        ),
        (
            "decision that is not an ARCH reference",
            |v: &mut Value| v["decisions"][0] = json!("ARCH-8"),
            |e: &PackError| matches!(e, PackError::BadDecisionRef(d) if d == "ARCH-8"),
        ),
        (
            "file entry that names a directory",
            |v: &mut Value| v["files"][0]["path"] = json!("src"),
            |e: &PackError| matches!(e, PackError::NotARegularFile(p) if p == "src"),
        ),
    ];
    for (name, mutate, expected) in cases {
        let mut value = w.fixture("pack_valid.json", None);
        mutate(&mut value);
        let errors = w.reject_pack(FakeRepo::shared(), pack_doc(value)).await;
        assert!(errors.iter().any(expected), "{name} is rejected");
    }
    assert_eq!(
        w.count("SELECT count(*) FROM olympus.context_pack WHERE run_id = $1")
            .await,
        0,
        "no pack is stored"
    );
}

#[tokio::test]
async fn brief_rejects_invalid_fields() {
    let w = World::start().await;
    let pack = w.accept_pack().await;
    let cases: [BriefMutation; 6] = [
        (
            "case description that is empty",
            |v: &mut Value| v["cases"][0]["description"] = json!(""),
            |e: &BriefError| matches!(e, BriefError::CaseLength(_)),
        ),
        (
            "malformed criterion id",
            |v: &mut Value| v["criteria"][0]["id"] = json!("AC-0"),
            |e: &BriefError| matches!(e, BriefError::InvalidId(_)),
        ),
        (
            "criterion id used twice",
            |v: &mut Value| {
                let first = v["criteria"][0].clone();
                v["criteria"]
                    .as_array_mut()
                    .expect("criteria is an array")
                    .push(first);
            },
            |e: &BriefError| matches!(e, BriefError::DuplicateId(_)),
        ),
        (
            "brief for another task",
            |v: &mut Value| v["task_id"] = json!(new_id().to_string()),
            |e: &BriefError| matches!(e, BriefError::TaskMismatch),
        ),
        (
            "interface with an unknown kind",
            |v: &mut Value| v["interfaces"][0]["kind"] = json!("bogus"),
            |e: &BriefError| matches!(e, BriefError::InvalidInterface(0)),
        ),
        (
            "brief without cases",
            |v: &mut Value| v["cases"] = json!([]),
            |e: &BriefError| matches!(e, BriefError::NoCases),
        ),
    ];
    for (name, mutate, expected) in cases {
        let mut value = w.fixture("brief_valid.json", Some(pack.id));
        mutate(&mut value);
        let errors = w.reject_brief(None, "initial", brief_doc(value)).await;
        assert!(errors.iter().any(expected), "{name} is rejected");
    }
    assert_eq!(
        w.count("SELECT count(*) FROM olympus.analyst_brief WHERE run_id = $1")
            .await,
        0,
        "no brief is stored"
    );
}

#[tokio::test]
async fn rejection_messages_are_bounded() {
    let w = World::start().await;
    let huge = format!("{}../escape", "x/".repeat(1200));
    let files: Vec<Value> = (0..60)
        .map(|index| {
            json!({
                "path": format!("{huge}{index}"),
                "start_line": 1,
                "end_line": 1,
                "why": "an echoed path"
            })
        })
        .collect();
    let mut value = w.fixture("pack_valid.json", None);
    value["files"] = json!(files);

    let errors = w.reject_pack(FakeRepo::shared(), pack_doc(value)).await;
    assert_eq!(errors.len(), 60, "every unsafe path is reported in memory");

    let (summary, detail): (String, Value) = sqlx::query_as(
        "SELECT summary, detail FROM olympus.finding WHERE run_id = $1 AND kind = 'context_pack_rejected'",
    )
    .bind(w.run.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .expect("read the rejection finding");
    assert!(
        summary.chars().count() <= 500,
        "the summary is at most 500 characters, got {}",
        summary.chars().count()
    );
    assert_eq!(
        detail["errors"]
            .as_array()
            .expect("errors is an array")
            .len(),
        20,
        "the detail keeps at most 20 errors"
    );
}

#[tokio::test]
async fn reason_with_control_character_is_rejected() {
    let w = World::start().await;
    let pack = w.accept_pack().await;
    let _first = w.accept_brief(&pack).await;
    let artifacts_before = w
        .count("SELECT count(*) FROM olympus.artifact WHERE run_id = $1")
        .await;

    for reason in [
        "requirement\u{0}changed here",
        "requirement\u{7}changed here",
    ] {
        let errors = w
            .reject_brief(Some(1), reason, revised_brief(&w, pack.id, 2))
            .await;
        assert!(
            !errors.is_empty(),
            "a control character in the reason is rejected"
        );
        assert_eq!(
            w.count("SELECT count(*) FROM olympus.artifact WHERE run_id = $1")
                .await,
            artifacts_before,
            "the rejected reason leaves no artifact behind"
        );
    }
    assert_eq!(
        w.count("SELECT count(*) FROM olympus.analyst_brief WHERE run_id = $1")
            .await,
        1,
        "only revision 1 is stored"
    );
}
