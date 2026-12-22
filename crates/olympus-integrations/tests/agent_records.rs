//! Acceptance tests for stored artifacts, profile revisions, attempt pins, client records and
//! the capability catalogue of the agent runtime (AC-03, T3). Needs a disposable PostgreSQL.

// reason: test code may read the environment and the wall clock
#![allow(clippy::disallowed_methods)]

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use async_trait::async_trait;
use chrono::{DateTime, Duration as TimeDelta, Utc};
use futures::TryStreamExt;
use olympus_app::{
    agent::{
        artifacts::CatalogArtifacts,
        execute::{AttemptReport, ExecuteError, ExecutionPorts, execute_envelope},
        ports::{
            AgentClient, AttemptRecordError, AttemptRecords, AttemptSpan, CapabilityCatalogue,
            SpanSink, SpanValue, TurnSpan,
        },
    },
    artifacts::{ArtifactCatalog, open, store::ArtifactStore},
    profiles::{ProfileError, RoleProfiles},
};
use olympus_blobstore::PvcStore;
use olympus_domain::{
    agent_contract::{
        AdapterFailure, AdapterOutcome, AgentResultBody, ClientKind, ClientProbe, ConfigProblem,
        Effort, ModelSource, ProbeSource, ResolvedModel, ResultStatus, TaskEnvelope, ToolName,
        Usage, compose_prompt,
    },
    domain::actor::Actor,
    ids::{ArtifactId, AttemptId, ProjectId, RunId, StepId},
    profiles::{FailoverPolicy, NewProfile, ProfileBudget, ProfileProblem},
    redact::{Redactor, SecretRegistry, Surface},
    workflow::roles::Role,
};
use olympus_integrations::agent::{
    ClaudeCodeClient, CommandOutput, CommandRunner, CommandSpec, FsWorkspaceFiles, ReplayRunner,
};
use olympus_postgres::{
    PgArtifactCatalog,
    agent::{PgAttemptRecords, PgCapabilityCatalogue},
    profiles::PgRoleProfiles,
};
use olympus_testkit::{ManualClock, TestDb, fixtures::insert_ready_steps, new_id};
use serde_json::{Value, json};
use sqlx::Row;
use tempfile::TempDir;

const MODEL: &str = "claude-sonnet-5";
const SENTINEL: &str = "OLYMPUS_SENTINEL_a1b2c3d4e5f6";
const TOKEN: &str = "ghp_0123456789abcdefghijABCDEFGHIJ012345";
const TRANSCRIPT_TYPE: &str = "application/x-olympus-transcript";

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/agent-clients")
}

fn now() -> DateTime<Utc> {
    "2026-12-14T10:00:00Z".parse().expect("test instant")
}

fn fixture_text(case: &str) -> String {
    std::fs::read_to_string(fixtures().join("claude").join(format!("{case}.jsonl")))
        .expect("stream fixture")
}

struct World {
    db: TestDb,
    store_dir: TempDir,
    state: TempDir,
    store: Arc<PvcStore>,
    clock: Arc<ManualClock>,
    steps: Vec<StepId>,
}

/// One inserted attempt, its envelope and its workspace.
struct Attempt {
    env: TaskEnvelope,
    workdir: TempDir,
}

impl World {
    async fn new(steps: usize) -> Self {
        let db = TestDb::fresh().await;
        let store_dir = TempDir::new().expect("store dir");
        let store = PvcStore::open(store_dir.path().to_path_buf())
            .await
            .unwrap_or_else(|e| panic!("open the store: {e}"));
        let steps = insert_ready_steps(&db, steps, now()).await;
        Self {
            db,
            store_dir,
            state: TempDir::new().expect("state dir"),
            store: Arc::new(store),
            clock: Arc::new(ManualClock::new(now())),
            steps,
        }
    }

    async fn attempt(&self, index: usize) -> Attempt {
        let step = self.steps[index];
        let row = sqlx::query("SELECT project_id, run_id FROM olympus.step WHERE id = $1")
            .bind(step.as_uuid())
            .fetch_one(&self.db.admin)
            .await
            .expect("step row");
        let path = fixtures().join("envelopes/agent_developer.json");
        let mut env: TaskEnvelope =
            serde_json::from_slice(&std::fs::read(path).expect("envelope")).expect("envelope");
        env.project_id = ProjectId(row.get("project_id"));
        env.run_id = RunId(row.get("run_id"));
        env.step_id = step;
        env.attempt_id = AttemptId(new_id());
        sqlx::query("INSERT INTO olympus.attempt (id,project_id,run_id,step_id,attempt_no,iteration,fencing_token,worker_id,status,started_at) VALUES ($1,$2,$3,$4,1,0,1,'fixture','started',$5)")
            .bind(env.attempt_id.as_uuid())
            .bind(env.project_id.as_uuid())
            .bind(env.run_id.as_uuid())
            .bind(step.as_uuid())
            .bind(now())
            .execute(&self.db.admin)
            .await
            .expect("insert attempt fixture");
        let workdir = TempDir::new().expect("workdir");
        std::fs::create_dir_all(workdir.path().join("out")).expect("out");
        std::fs::write(workdir.path().join("out/report.md"), "# Report\n").expect("report");
        Attempt { env, workdir }
    }

    fn client(&self, runner: Arc<dyn CommandRunner>) -> Arc<ClaudeCodeClient> {
        Arc::new(ClaudeCodeClient::new(
            runner,
            "claude".into(),
            self.state.path().to_path_buf(),
            Vec::new(),
            self.clock.clone(),
        ))
    }

    fn replay(&self, case: &str) -> Arc<ClaudeCodeClient> {
        self.client(Arc::new(ReplayRunner {
            fixture_dir: fixtures(),
            case: case.into(),
        }))
    }

    fn catalog(&self) -> Arc<dyn ArtifactCatalog> {
        Arc::new(PgArtifactCatalog::new(self.db.app.clone()))
    }

    fn ports(
        &self,
        env: &TaskEnvelope,
        client: Arc<dyn AgentClient>,
        registry: Arc<SecretRegistry>,
        spans: Arc<Spans>,
    ) -> ExecutionPorts {
        let artifacts = CatalogArtifacts::new(
            self.catalog(),
            self.store.clone(),
            self.clock.clone(),
            env.project_id,
            env.run_id,
            env.step_id,
            env.attempt_id,
            Actor::Machine("agent-runner".into()),
        );
        ExecutionPorts {
            client,
            redactor: Redactor { registry },
            spans,
            artifacts: Arc::new(artifacts),
            files: Arc::new(FsWorkspaceFiles),
            clock: self.clock.clone(),
        }
    }

    async fn execute(&self, attempt: &Attempt, client: Arc<dyn AgentClient>) -> AttemptReport {
        let ports = self.ports(&attempt.env, client, Arc::default(), Arc::default());
        run(&ports, attempt).await
    }

    /// Name, media type, stored digest, id and bytes of every artifact of an attempt.
    async fn artifacts(&self, env: &TaskEnvelope) -> Vec<Stored> {
        let rows = sqlx::query("SELECT id, name, media_type, sha256 FROM olympus.artifact WHERE attempt_id = $1 ORDER BY name")
            .bind(env.attempt_id.as_uuid())
            .fetch_all(&self.db.admin)
            .await
            .expect("artifact rows");
        let store: Arc<dyn ArtifactStore> = self.store.clone();
        let mut out = Vec::new();
        for row in rows {
            let id = ArtifactId(row.get("id"));
            let (_, object) = open(self.catalog().as_ref(), store.as_ref(), env.project_id, id)
                .await
                .expect("open the artifact");
            let chunks: Vec<_> = object
                .stream
                .try_collect()
                .await
                .expect("read the artifact");
            out.push(Stored {
                id,
                name: row.get("name"),
                media_type: row.get("media_type"),
                sha256: row.get("sha256"),
                bytes: chunks.concat(),
            });
        }
        out
    }

    async fn count(&self, table: &str) -> i64 {
        sqlx::query_scalar(&format!("SELECT count(*) FROM olympus.{table}"))
            .fetch_one(&self.db.admin)
            .await
            .expect("count")
    }

    async fn sha256(&self, bytes: Vec<u8>) -> Vec<u8> {
        sqlx::query_scalar("SELECT sha256($1)")
            .bind(bytes)
            .fetch_one(&self.db.admin)
            .await
            .expect("digest")
    }

    async fn instruction_digest(&self, env: &TaskEnvelope) -> Vec<u8> {
        let prompt = compose_prompt(env);
        let mut bytes = prompt.system.into_bytes();
        bytes.push(0);
        bytes.extend_from_slice(prompt.user.as_bytes());
        self.sha256(bytes).await
    }

    fn profiles(&self) -> PgRoleProfiles {
        PgRoleProfiles::new(self.db.app.clone(), self.clock.clone())
    }

    fn records(&self) -> PgAttemptRecords {
        PgAttemptRecords::new(self.db.app.clone(), self.clock.clone())
    }
}

struct Stored {
    id: ArtifactId,
    name: String,
    media_type: String,
    sha256: Vec<u8>,
    bytes: Vec<u8>,
}

async fn run(ports: &ExecutionPorts, attempt: &Attempt) -> AttemptReport {
    match execute_envelope(ports, &attempt.env, attempt.workdir.path()).await {
        Ok(report) => report,
        Err(ExecuteError::Invalid(problems)) => panic!("invalid envelope: {problems:?}"),
        Err(ExecuteError::Artifacts(error)) => panic!("artifacts: {error:?}"),
    }
}

#[derive(Default)]
struct Spans {
    turns: Mutex<Vec<TurnSpan>>,
    attempts: Mutex<Vec<AttemptSpan>>,
}

impl SpanSink for Spans {
    fn turn(&self, span: TurnSpan) {
        self.turns.lock().expect("lock").push(span);
    }
    fn attempt(&self, span: AttemptSpan) {
        self.attempts.lock().expect("lock").push(span);
    }
}

fn text(value: &str) -> SpanValue {
    SpanValue::Str(value.to_owned())
}

/// An [`AgentClient`] that is not the Claude Code adapter.
struct Fixed {
    result: Result<AgentResultBody, AdapterFailure>,
    transcript: Vec<String>,
    calls: AtomicUsize,
}

impl Fixed {
    fn new(result: Result<AgentResultBody, AdapterFailure>, transcript: &[&str]) -> Arc<Self> {
        Arc::new(Self {
            result,
            transcript: transcript.iter().map(|s| (*s).to_owned()).collect(),
            calls: AtomicUsize::new(0),
        })
    }
}

#[async_trait]
impl AgentClient for Fixed {
    fn kind(&self) -> ClientKind {
        ClientKind::ClaudeCode
    }

    async fn probe(&self, _: &[String], _: &Path) -> Result<ClientProbe, AdapterFailure> {
        Err(AdapterFailure::Execution("not probed".into()))
    }

    async fn run(&self, env: &TaskEnvelope, _: &Path) -> AdapterOutcome {
        self.calls.fetch_add(1, Ordering::SeqCst);
        AdapterOutcome {
            result: self.result.clone(),
            usage: Usage::Unknown,
            turns: Vec::new(),
            client_version: "0.0.1".into(),
            resolved_model: ResolvedModel {
                name: env.model.clone(),
                source: ModelSource::Requested,
            },
            instructions_sha256: [7; 32],
            transcript: self.transcript.clone(),
            malformed_lines: 0,
            elapsed_ms: 1,
        }
    }
}

fn empty_body() -> AgentResultBody {
    AgentResultBody {
        schema_version: 1,
        status: ResultStatus::Succeeded,
        summary: "Done.".into(),
        files: Vec::new(),
        findings: Vec::new(),
        data: None,
    }
}

#[tokio::test]
async fn artifact_refs_are_stable() {
    let world = World::new(2).await;
    let mut seen = Vec::new();
    for index in 0..2 {
        let attempt = world.attempt(index).await;
        let report = world.execute(&attempt, world.replay("success")).await;
        let stored = world.artifacts(&attempt.env).await;
        let report_file = stored
            .iter()
            .find(|a| a.name == "report.md")
            .expect("report.md");
        assert_eq!(report.files.len(), 1);
        assert_eq!(report.files[0].name, "report.md");
        assert_eq!(report.files[0].artifact_id, report_file.id);
        assert_eq!(report_file.media_type, "text/markdown");
        assert_eq!(report_file.bytes, b"# Report\n");
        seen.push((
            report_file.name.clone(),
            report_file.sha256.clone(),
            report_file.id,
        ));
    }
    assert_eq!(seen[0].0, seen[1].0);
    assert_eq!(seen[0].1, seen[1].1);
    assert_ne!(seen[0].2, seen[1].2);
}

#[tokio::test]
async fn transcript_is_stored_artifact() {
    let world = World::new(2).await;
    for (index, case) in ["success", "auth_expired"].into_iter().enumerate() {
        let attempt = world.attempt(index).await;
        let report = world.execute(&attempt, world.replay(case)).await;
        assert_eq!(report.outcome.result.is_ok(), case == "success", "{case}");
        let name = format!("transcript-{}.jsonl", attempt.env.attempt_id);
        let stored = world.artifacts(&attempt.env).await;
        let transcripts: Vec<&Stored> = stored.iter().filter(|a| a.name == name).collect();
        assert_eq!(transcripts.len(), 1, "{case}");
        assert_eq!(transcripts[0].media_type, TRANSCRIPT_TYPE);
        assert_eq!(report.transcript.name, name);
        assert_eq!(report.transcript.artifact_id, transcripts[0].id);
        assert_eq!(
            String::from_utf8(transcripts[0].bytes.clone()).expect("utf-8"),
            fixture_text(case),
            "{case}: one line per stream line"
        );
    }
}

#[tokio::test]
async fn produced_file_escape_is_invalid_output() {
    let world = World::new(3).await;
    let outside = TempDir::new().expect("outside");
    std::fs::write(outside.path().join("target"), "outside").expect("target");
    for (index, case) in ["symlink", "missing", "too large"].into_iter().enumerate() {
        let attempt = world.attempt(index).await;
        let path = attempt.workdir.path().join("out/report.md");
        std::fs::remove_file(&path).expect("remove");
        match case {
            "symlink" => {
                std::os::unix::fs::symlink(outside.path().join("target"), &path).expect("symlink")
            }
            "too large" => std::fs::write(&path, vec![b'a'; 10_485_761]).expect("large"),
            _ => {}
        }
        let report = world.execute(&attempt, world.replay("success")).await;
        assert!(
            matches!(report.outcome.result, Err(AdapterFailure::InvalidOutput(_))),
            "{case}: {:?}",
            report.outcome.result
        );
        assert!(report.files.is_empty(), "{case}");
        let names: Vec<String> = world
            .artifacts(&attempt.env)
            .await
            .into_iter()
            .map(|a| a.name)
            .collect();
        assert_eq!(
            names,
            [format!("transcript-{}.jsonl", attempt.env.attempt_id)],
            "{case}"
        );
    }
}

#[tokio::test]
async fn execute_envelope_accepts_any_agent_client() {
    let world = World::new(1).await;
    let attempt = world.attempt(0).await;
    let client = Fixed::new(Ok(empty_body()), &["{\"type\":\"other\"}"]);
    let report = world.execute(&attempt, client.clone()).await;
    assert_eq!(report.outcome.result, Ok(empty_body()));
    let stored = world.artifacts(&attempt.env).await;
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].bytes, b"{\"type\":\"other\"}\n");

    let mut invalid = attempt.env.clone();
    invalid.schema_version = 2;
    let ports = world.ports(&invalid, client.clone(), Arc::default(), Arc::default());
    let result = execute_envelope(&ports, &invalid, attempt.workdir.path()).await;
    assert!(
        matches!(result, Err(ExecuteError::Invalid(ref p)) if p == &[ConfigProblem::SchemaVersion(2)])
    );
    assert_eq!(
        client.calls.load(Ordering::SeqCst),
        1,
        "the client did not run again"
    );
    assert_eq!(world.count("artifact").await, 1);
}

#[tokio::test]
async fn one_span_per_turn() {
    let world = World::new(2).await;
    for (index, case) in ["success", "success_missing_usage"].into_iter().enumerate() {
        let attempt = world.attempt(index).await;
        let env = &attempt.env;
        let spans = Arc::new(Spans::default());
        let ports = world.ports(env, world.replay(case), Arc::default(), spans.clone());
        run(&ports, &attempt).await;

        let usage = [(1000, 120), (1100, 180), (900, 200)];
        let turns = spans.turns.lock().expect("lock");
        assert_eq!(turns.len(), 3, "{case}");
        for (turn, span) in turns.iter().enumerate() {
            assert_eq!(span.name, format!("chat {MODEL}"), "{case}");
            let mut expected: BTreeMap<&str, SpanValue> = BTreeMap::from([
                ("gen_ai.operation.name", text("chat")),
                ("gen_ai.system", text("anthropic")),
                ("gen_ai.request.model", text(MODEL)),
                ("gen_ai.response.model", text(MODEL)),
                ("olympus.attempt_id", text(&env.attempt_id.to_string())),
                ("olympus.run_id", text(&env.run_id.to_string())),
                ("olympus.role", text("developer")),
                ("olympus.turn.index", SpanValue::Int(turn as i64)),
            ]);
            if case == "success" {
                expected.insert("gen_ai.usage.input_tokens", SpanValue::Int(usage[turn].0));
                expected.insert("gen_ai.usage.output_tokens", SpanValue::Int(usage[turn].1));
            }
            assert_eq!(span.attributes, expected, "{case} turn {turn}");
        }
        let attempts = spans.attempts.lock().expect("lock");
        assert_eq!(attempts.len(), 1, "{case}");
        assert_eq!(attempts[0].name, "olympus.attempt");
        assert_eq!(
            attempts[0].attributes,
            BTreeMap::from([
                ("olympus.attempt_id", text(&env.attempt_id.to_string())),
                ("olympus.run_id", text(&env.run_id.to_string())),
                ("olympus.client_version", text("2.1.355")),
                ("olympus.profile_revision", SpanValue::Int(1)),
                ("olympus.outcome", text("succeeded")),
            ]),
            "{case}"
        );
    }
}

fn profile(project: ProjectId) -> NewProfile {
    NewProfile {
        project_id: project,
        role: Role::Developer,
        profile_key: "developer_default".into(),
        client: ClientKind::ClaudeCode,
        model: MODEL.into(),
        effort: Some(Effort::Medium),
        instructions: "Work carefully.".into(),
        tools: vec![ToolName::Read, ToolName::Edit, ToolName::Test],
        budget: ProfileBudget {
            max_turns: 30,
            max_tokens: None,
            max_wall_ms: 600_000,
            max_run_tokens: Some(100_000),
        },
        failover: FailoverPolicy::default(),
    }
}

fn owner() -> Actor {
    Actor::Machine("profile-publisher".into())
}

#[tokio::test]
async fn publish_profile_revision_increments() {
    let world = World::new(1).await;
    let project = world.attempt(0).await.env.project_id;
    let profiles = world.profiles();
    assert!(
        profiles
            .latest(project, "developer_default")
            .await
            .unwrap_or_else(|_| panic!("latest"))
            .is_none()
    );
    let publish = |new| async {
        profiles
            .publish(&owner(), new)
            .await
            .unwrap_or_else(|_| panic!("publish"))
    };
    let first = publish(profile(project)).await;
    let mut changed = profile(project);
    changed.instructions = "Work very carefully.".into();
    let second = publish(changed).await;
    assert_eq!((first.revision, second.revision), (1, 2));
    assert_ne!(first.id, second.id);
    assert_eq!(second.published_by, owner().as_history_string());
    assert_eq!(second.published_at, now());

    let latest = profiles
        .latest(project, "developer_default")
        .await
        .unwrap_or_else(|_| panic!("latest"))
        .expect("a revision");
    assert_eq!((latest.id, latest.revision), (second.id, 2));
    assert_eq!(latest.profile.instructions, "Work very carefully.");
    assert_eq!(
        latest.profile.tools,
        [ToolName::Read, ToolName::Edit, ToolName::Test]
    );
    assert_eq!(latest.profile.budget.max_run_tokens, Some(100_000));

    let events: Vec<Value> = sqlx::query_scalar("SELECT payload FROM olympus.audit_event WHERE event_name = 'agent.profile.published' AND project_id = $1 ORDER BY seq")
        .bind(project.as_uuid())
        .fetch_all(&world.db.admin)
        .await
        .expect("audit events");
    let expected: Vec<Value> = [1, 2]
        .into_iter()
        .map(|revision| {
            json!({"schema_version":1,"profile_key":"developer_default",
                "revision":revision,"role":"developer"})
        })
        .collect();
    assert_eq!(events, expected);

    let mut invalid = profile(project);
    invalid.model = "-x".into();
    let result = profiles.publish(&owner(), invalid).await;
    assert!(
        matches!(result, Err(ProfileError::Invalid(ref p)) if p == &[ProfileProblem::InvalidModel])
    );
    assert_eq!(world.count("role_profile_revision").await, 2);
}

#[tokio::test]
async fn attempt_pin_records_profile_and_agents_sha() {
    let world = World::new(2).await;
    let mut attempt = world.attempt(0).await;
    let published = world
        .profiles()
        .publish(&owner(), profile(attempt.env.project_id))
        .await
        .unwrap_or_else(|_| panic!("publish"));
    attempt.env.profile.profile_id = published.id;
    attempt.env.profile.revision = published.revision;
    let env = attempt.env;
    let records = world.records();
    records.pin(&env).await.expect("pin");

    let row = sqlx::query("SELECT * FROM olympus.attempt_pin WHERE attempt_id = $1")
        .bind(env.attempt_id.as_uuid())
        .fetch_one(&world.db.admin)
        .await
        .expect("pin row");
    assert_eq!(ProjectId(row.get("project_id")), env.project_id);
    assert_eq!(RunId(row.get("run_id")), env.run_id);
    assert_eq!(AttemptId(row.get("attempt_id")), env.attempt_id);
    assert_eq!(row.get::<uuid::Uuid, _>("profile_id"), published.id);
    assert_eq!(row.get::<i32, _>("profile_revision"), 1);
    assert_eq!(
        row.get::<Option<String>, _>("agents_md_blob_sha"),
        env.agents_md.as_ref().map(|a| a.blob_sha.clone())
    );
    assert_eq!(
        row.get::<Vec<u8>, _>("instructions_sha256"),
        world.instruction_digest(&env).await
    );
    assert_eq!(
        row.get::<Vec<u8>, _>("envelope_sha256"),
        world
            .sha256(serde_json::to_vec(&env).expect("envelope bytes"))
            .await
    );
    assert_eq!(row.get::<DateTime<Utc>, _>("pinned_at"), now());

    records.pin(&env).await.expect("a repeat is accepted");
    let mut changed = env.clone();
    changed.instructions.push_str("more");
    assert!(matches!(
        records.pin(&changed).await,
        Err(AttemptRecordError::Conflict)
    ));

    let mut unknown = world.attempt(1).await.env;
    unknown.project_id = env.project_id;
    unknown.run_id = env.run_id;
    unknown.profile.profile_id = published.id;
    unknown.profile.revision = 99;
    assert!(matches!(
        records.pin(&unknown).await,
        Err(AttemptRecordError::UnknownProfile)
    ));
    assert_eq!(world.count("attempt_pin").await, 1);
}

/// Replays `success` with the model removed from the `init` event.
struct NoInitModel(ReplayRunner);

#[async_trait]
impl CommandRunner for NoInitModel {
    async fn run(&self, spec: CommandSpec, limit: Duration) -> std::io::Result<CommandOutput> {
        let mut output = self.0.run(spec, limit).await?;
        let text = String::from_utf8(output.stdout).expect("utf-8 stream");
        output.stdout = text
            .lines()
            .map(|line| match serde_json::from_str::<Value>(line) {
                Ok(mut value) if value["subtype"] == "init" => {
                    value.as_object_mut().expect("object").remove("model");
                    value.to_string()
                }
                _ => line.to_owned(),
            })
            .collect::<Vec<_>>()
            .join("\n")
            .into_bytes();
        Ok(output)
    }
}

#[tokio::test]
async fn client_record_is_stored() {
    let world = World::new(2).await;
    let records = world.records();
    let without_model = world.client(Arc::new(NoInitModel(ReplayRunner {
        fixture_dir: fixtures(),
        case: "success".into(),
    })));
    for (index, client, source) in [
        (0, world.replay("success"), "stream"),
        (1, without_model, "requested"),
    ] {
        let attempt = world.attempt(index).await;
        let env = &attempt.env;
        let outcome = client.run(env, attempt.workdir.path()).await;
        for _ in 0..2 {
            records
                .record_client(
                    env.project_id,
                    env.attempt_id,
                    ClientKind::ClaudeCode,
                    &outcome,
                )
                .await
                .expect("record");
        }
        let rows = sqlx::query("SELECT * FROM olympus.attempt_client_record WHERE attempt_id = $1")
            .bind(env.attempt_id.as_uuid())
            .fetch_all(&world.db.admin)
            .await
            .expect("rows");
        assert_eq!(rows.len(), 1, "a second call adds nothing");
        let row = &rows[0];
        let version =
            std::fs::read_to_string(fixtures().join("claude/version.txt")).expect("version");
        assert_eq!(
            Some(row.get::<String, _>("client_version").as_str()),
            version.split_whitespace().next()
        );
        assert_eq!(row.get::<String, _>("client"), "claude_code");
        assert_eq!(row.get::<String, _>("resolved_model"), MODEL);
        assert_eq!(row.get::<String, _>("resolved_model_source"), source);
        assert_eq!(
            row.get::<Vec<u8>, _>("instructions_sha256"),
            world.instruction_digest(env).await
        );
        assert_eq!(row.get::<i32, _>("turn_count"), 3);
        assert_eq!(row.get::<String, _>("outcome"), "succeeded");
        assert_eq!(row.get::<DateTime<Utc>, _>("recorded_at"), now());
    }
}

#[tokio::test]
async fn catalogue_from_probe_replay() {
    let world = World::new(1).await;
    let workdir = TempDir::new().expect("workdir");
    let catalogue = PgCapabilityCatalogue::new(world.db.app.clone(), world.clock.clone());
    let current = || async {
        catalogue
            .current(ClientKind::ClaudeCode)
            .await
            .unwrap_or_else(|_| panic!("current"))
    };
    assert!(current().await.is_none());

    let candidates = [MODEL.to_owned(), "claude-unavailable-1".to_owned()];
    let probe = world
        .replay("probe")
        .probe(&candidates, workdir.path())
        .await
        .expect("probe");
    let mut later = probe.clone();
    later.client_version = "2.2.0".into();
    for stored in [&probe, &later] {
        catalogue
            .store(ClientKind::ClaudeCode, stored, ProbeSource::Replay)
            .await
            .unwrap_or_else(|_| panic!("store"));
        let entry = current().await.expect("an entry");
        assert_eq!(&entry.probe, stored);
        assert_eq!(entry.source, ProbeSource::Replay);
        assert_eq!(entry.client, ClientKind::ClaudeCode);
        assert_eq!(entry.probed_at, world.clock_now());
        world.clock.advance(TimeDelta::seconds(5));
    }
}

impl World {
    fn clock_now(&self) -> DateTime<Utc> {
        olympus_domain::clock::Clock::now(self.clock.as_ref())
    }
}

fn assert_clean(what: &str, bytes: &[u8]) {
    for secret in [SENTINEL, TOKEN] {
        assert!(
            !bytes.windows(secret.len()).any(|w| w == secret.as_bytes()),
            "{what} holds a secret"
        );
    }
}

fn files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read dir") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            files_under(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn assert_spans_clean(spans: &Spans) {
    let turns = spans.turns.lock().expect("lock");
    let attempts = spans.attempts.lock().expect("lock");
    assert!(!turns.is_empty() && !attempts.is_empty());
    for span in turns.iter() {
        assert_clean(
            "a turn span",
            format!("{} {:?}", span.name, span.attributes).as_bytes(),
        );
    }
    for span in attempts.iter() {
        assert_clean(
            "the attempt span",
            format!("{} {:?}", span.name, span.attributes).as_bytes(),
        );
    }
}

#[tokio::test]
async fn sentinel_secret_absent_everywhere() {
    let world = World::new(2).await;
    let attempt = world.attempt(0).await;
    let raw = fixture_text("secret_sentinel");
    assert!(
        raw.contains(SENTINEL) && raw.contains(TOKEN),
        "the fixture plants both"
    );
    std::fs::write(
        attempt.workdir.path().join("out/notes.txt"),
        format!("{SENTINEL}\n{TOKEN}\n"),
    )
    .expect("repository file");
    let registry = Arc::new(SecretRegistry::new());
    registry.register("sentinel", SENTINEL);
    let spans = Arc::new(Spans::default());
    let ports = world.ports(
        &attempt.env,
        world.replay("secret_sentinel"),
        registry.clone(),
        spans.clone(),
    );
    let report = run(&ports, &attempt).await;
    assert!(report.outcome.result.is_ok(), "{:?}", report.outcome.result);

    let stored = world.artifacts(&attempt.env).await;
    assert_eq!(stored.len(), 2, "the transcript and the produced file");
    for artifact in &stored {
        assert_clean(&artifact.name, &artifact.bytes);
    }
    let transcript = stored
        .iter()
        .find(|a| a.media_type == TRANSCRIPT_TYPE)
        .expect("transcript");
    let transcript = String::from_utf8_lossy(&transcript.bytes).into_owned();
    assert!(transcript.contains("[REDACTED:sentinel]"));
    assert!(transcript.contains("[REDACTED:github_token]"));
    let mut files = Vec::new();
    files_under(world.store_dir.path(), &mut files);
    for file in files {
        assert_clean("a store file", &std::fs::read(file).expect("read"));
    }
    assert_clean("the outcome", format!("{:?}", report.outcome).as_bytes());
    assert_spans_clean(&spans);
    let redactor = Redactor {
        registry: registry.clone(),
    };
    for surface in [Surface::PullRequestBody, Surface::OutboxMessage] {
        assert_clean(
            "a published surface",
            redactor.redact(surface, &raw).as_bytes(),
        );
    }

    // A failure message is redacted as well.
    let failed = world.attempt(1).await;
    let message = format!("boom {SENTINEL} {TOKEN}");
    let client = Fixed::new(Err(AdapterFailure::Execution(message)), &[]);
    let ports = world.ports(&failed.env, client, registry, Arc::default());
    let report = run(&ports, &failed).await;
    assert_clean("a failure", format!("{:?}", report.outcome).as_bytes());
}
