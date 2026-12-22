//! Acceptance tests for the agent Job entrypoint (AC-03, T3): the flow on fake ports with a
//! replay client, and the built binary.

// reason: test code may read the environment and the wall clock
#![allow(clippy::disallowed_methods)]

use std::{
    collections::BTreeMap,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
};

use async_trait::async_trait;
use chrono::{DateTime, Duration, SecondsFormat, Utc};
use olympus_app::agent::{
    execute::ExecutionPorts,
    ports::{
        AgentApi, AgentClient, ArtifactSinkError, AttemptArtifacts, AttemptSpan, JobWorkspace,
        ResultRequest, SpanSink, TurnSpan, WorkspaceError,
    },
};
use olympus_domain::{
    agent_contract::{
        AdapterFailure, AdapterOutcome, AgentResultBody, ClientKind, ClientProbe, ConfigProblem,
        ModelSource, ResolvedModel, ResultStatus, TaskEnvelope, Usage,
    },
    clock::Clock,
    ids::ArtifactId,
    redact::{Redactor, SecretRegistry, Surface},
    workflow::step_result::ArtifactRef,
};
use olympus_integrations::agent::{ClaudeCodeClient, FsWorkspaceFiles, ReplayRunner};
use olympus_runner::{EntrypointSettings, JobError, JobPorts, oauth_token, run_job};
use serde_json::{Value, json};
use tempfile::TempDir;
use uuid::Uuid;

const TOKEN: &str = "fake-oauth-token-0123456789abcdef";

struct FixedClock(DateTime<Utc>);

impl Clock for FixedClock {
    fn now(&self) -> DateTime<Utc> {
        self.0
    }
}

fn now() -> DateTime<Utc> {
    "2026-12-14T10:00:00Z".parse().expect("test instant")
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/agent-clients")
}

fn envelope(name: &str) -> TaskEnvelope {
    let path = fixtures().join("envelopes").join(format!("{name}.json"));
    serde_json::from_slice(&std::fs::read(path).expect("envelope")).expect("envelope")
}

#[derive(Debug, Clone)]
struct Upload {
    name: String,
    media_type: String,
    bytes: Vec<u8>,
}

#[derive(Default)]
struct FakeApi {
    uploads: Mutex<Vec<Upload>>,
    fail_download: bool,
    fail_upload: bool,
}

#[async_trait]
impl AttemptArtifacts for FakeApi {
    async fn put(
        &self,
        name: &str,
        media_type: &str,
        bytes: Vec<u8>,
    ) -> Result<ArtifactRef, ArtifactSinkError> {
        if self.fail_upload {
            return Err(ArtifactSinkError::Adapter("upload failed".into()));
        }
        self.uploads.lock().expect("lock").push(Upload {
            name: name.into(),
            media_type: media_type.into(),
            bytes,
        });
        Ok(ArtifactRef {
            artifact_id: ArtifactId(Uuid::now_v7()),
            name: name.into(),
        })
    }
}

#[async_trait]
impl AgentApi for FakeApi {
    async fn download_input(
        &self,
        artifact: &ArtifactRef,
        dest: &Path,
    ) -> Result<(), ArtifactSinkError> {
        if self.fail_download {
            return Err(ArtifactSinkError::Adapter("download failed".into()));
        }
        std::fs::write(dest, format!("content of {}", artifact.name)).expect("write input");
        Ok(())
    }
}

/// Which workspace failure to inject.
#[derive(Clone, Copy, Default, PartialEq)]
enum Fail {
    #[default]
    Nothing,
    Head,
    Git,
}

/// Records the calls. A clone makes the directory with the file that `success` produces.
#[derive(Default)]
struct FakeWorkspace {
    fail: Fail,
    calls: Mutex<Vec<String>>,
}

impl FakeWorkspace {
    fn push(&self, call: String) {
        self.calls.lock().expect("lock").push(call);
    }
}

#[async_trait]
impl JobWorkspace for FakeWorkspace {
    async fn clone_bundle(
        &self,
        bundle: &Path,
        dir: &Path,
        sha: &str,
    ) -> Result<(), WorkspaceError> {
        match self.fail {
            Fail::Head => {
                return Err(WorkspaceError::HeadMismatch {
                    expected: sha.into(),
                    actual: "0".repeat(40),
                });
            }
            Fail::Git => return Err(WorkspaceError::Git("broken bundle".into())),
            Fail::Nothing => {}
        }
        assert!(bundle.is_file(), "the bundle was downloaded first");
        self.push(format!("clone {} {sha}", dir.display()));
        std::fs::create_dir_all(dir.join(".git/info")).expect("git dir");
        std::fs::create_dir_all(dir.join("out")).expect("out");
        std::fs::write(dir.join("out/report.md"), "# Report\n").expect("report");
        Ok(())
    }

    async fn bundle_result(
        &self,
        request: ResultRequest<'_>,
    ) -> Result<Option<String>, WorkspaceError> {
        assert!(request.input_bundle.is_file(), "the input bundle is reused");
        self.push(format!(
            "result {} {} {}",
            request.tree.display(),
            request.start,
            request.message
        ));
        std::fs::write(request.out, b"bundle bytes").expect("bundle");
        Ok(Some("d".repeat(40)))
    }
}

struct NoSpans;

impl SpanSink for NoSpans {
    fn turn(&self, _: TurnSpan) {}
    fn attempt(&self, _: AttemptSpan) {}
}

struct Fixed {
    result: Result<AgentResultBody, AdapterFailure>,
    transcript: Vec<String>,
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
        AdapterOutcome {
            result: self.result.clone(),
            usage: Usage::Unknown,
            turns: Vec::new(),
            client_version: "0.0.1".into(),
            resolved_model: ResolvedModel {
                name: env.model.clone(),
                source: ModelSource::Requested,
            },
            instructions_sha256: [0; 32],
            transcript: self.transcript.clone(),
            malformed_lines: 0,
            elapsed_ms: 1,
        }
    }
}

struct Job {
    root: TempDir,
    settings: EntrypointSettings,
    api: Arc<FakeApi>,
    workspace: Arc<FakeWorkspace>,
    registry: Arc<SecretRegistry>,
}

impl Job {
    fn new(env: &TaskEnvelope) -> Self {
        let root = TempDir::new().expect("root");
        let dir = |name: &str| {
            let path = root.path().join(name);
            std::fs::create_dir_all(&path).expect("job dir");
            path
        };
        let settings = EntrypointSettings {
            envelope_path: root.path().join("envelope.json"),
            workdir: dir("work"),
            termination_log: root.path().join("termination-log"),
        };
        std::fs::write(
            &settings.envelope_path,
            serde_json::to_vec(env).expect("bytes"),
        )
        .expect("write envelope");
        Self {
            root,
            settings,
            api: Arc::default(),
            workspace: Arc::default(),
            registry: Arc::default(),
        }
    }

    fn replay(&self, case: &str) -> Arc<dyn AgentClient> {
        Arc::new(ClaudeCodeClient::new(
            Arc::new(ReplayRunner {
                fixture_dir: fixtures(),
                case: case.into(),
            }),
            "claude".into(),
            self.root.path().join("work"),
            Vec::new(),
            Arc::new(FixedClock(now())),
        ))
    }

    async fn run(&self, client: Arc<dyn AgentClient>) -> i32 {
        let api: Arc<FakeApi> = self.api.clone();
        let ports = JobPorts {
            execution: ExecutionPorts {
                client,
                redactor: Redactor {
                    registry: self.registry.clone(),
                },
                spans: Arc::new(NoSpans),
                artifacts: api.clone(),
                files: Arc::new(FsWorkspaceFiles),
                clock: Arc::new(FixedClock(now())),
            },
            api,
            workspace: self.workspace.clone(),
            registry: self.registry.clone(),
        };
        run_job(&self.settings, &ports).await
    }

    fn uploads(&self) -> Vec<Upload> {
        self.api.uploads.lock().expect("lock").clone()
    }

    fn calls(&self) -> Vec<String> {
        self.workspace.calls.lock().expect("lock").clone()
    }

    fn repo(&self) -> PathBuf {
        self.settings.workdir.join("repo")
    }
}

fn transcript_name(env: &TaskEnvelope) -> String {
    format!("transcript-{}.jsonl", env.attempt_id)
}

fn names(uploads: &[Upload]) -> Vec<(String, String)> {
    uploads
        .iter()
        .map(|u| (u.name.clone(), u.media_type.clone()))
        .collect()
}

fn pair(name: &str, media_type: &str) -> (String, String) {
    (name.to_owned(), media_type.to_owned())
}

#[tokio::test]
async fn job_success_uploads_bundle_result_and_transcript() {
    for resume in [None, Some("c".repeat(40))] {
        let mut env = envelope("agent_developer");
        env.resume_sha = resume.clone();
        env.inputs = vec![ArtifactRef {
            artifact_id: ArtifactId(Uuid::now_v7()),
            name: "brief.md".into(),
        }];
        let job = Job::new(&env);
        assert_eq!(job.run(job.replay("success")).await, 0);

        let uploads = job.uploads();
        assert_eq!(
            names(&uploads),
            [
                pair(&transcript_name(&env), "application/x-olympus-transcript"),
                pair("report.md", "text/markdown"),
                pair("result.bundle", "application/x-git-bundle"),
                pair(
                    "agent-result.json",
                    "application/vnd.olympus.agent-result+json"
                ),
            ]
        );
        assert_eq!(uploads[2].bytes, b"bundle bytes");
        let result: Value = serde_json::from_slice(&uploads[3].bytes).expect("result JSON");
        assert_eq!(result["status"], json!("succeeded"));
        assert_eq!(result["summary"], json!("Added the greeting and a test."));
        assert_eq!(result["files"][0]["name"], json!("report.md"));
        assert_eq!(result["findings"][0]["kind"], json!("test_gap"));

        let start = resume.unwrap_or_else(|| env.source_revision.clone());
        let repo = job.repo().display().to_string();
        assert_eq!(
            job.calls(),
            [
                format!("clone {repo} {start}"),
                format!("result {repo} {start} olympus: implement iteration 0"),
            ]
        );
        assert_eq!(
            std::fs::read_to_string(job.repo().join(".olympus/inputs/brief.md")).expect("input"),
            "content of brief.md"
        );
        let exclude =
            std::fs::read_to_string(job.repo().join(".git/info/exclude")).expect("exclude");
        assert!(exclude.lines().any(|l| l == ".olympus/"), "{exclude:?}");
    }

    // A tool-less step has an empty directory and no bundle.
    let env = envelope("llm");
    let job = Job::new(&env);
    assert_eq!(job.run(job.replay("llm_valid")).await, 0);
    assert!(job.repo().is_dir());
    assert!(job.calls().is_empty(), "{:?}", job.calls());
    assert_eq!(
        names(&job.uploads()),
        [
            pair(&transcript_name(&env), "application/x-olympus-transcript"),
            pair(
                "agent-result.json",
                "application/vnd.olympus.agent-result+json"
            ),
        ]
    );

    // A reported failure of the work is not a failure of the Job.
    let job = Job::new(&envelope("llm"));
    let failed = Fixed {
        result: Ok(AgentResultBody {
            schema_version: 1,
            status: ResultStatus::Failed,
            summary: "Could not do it.".into(),
            files: Vec::new(),
            findings: Vec::new(),
            data: None,
        }),
        transcript: Vec::new(),
    };
    assert_eq!(job.run(Arc::new(failed)).await, 0);
}

fn termination(path: &Path) -> BTreeMap<String, Value> {
    let bytes = std::fs::read(path).expect("termination log");
    assert!(bytes.len() <= 4096);
    serde_json::from_slice(&bytes).expect("termination JSON")
}

fn assert_termination(path: &Path, label: &str, reset_at: Option<DateTime<Utc>>) {
    let log = termination(path);
    assert_eq!(
        log.keys().collect::<Vec<_>>(),
        ["failure", "reset_at"],
        "{label}"
    );
    assert_eq!(log["failure"], json!(label));
    match reset_at {
        None => assert_eq!(log["reset_at"], Value::Null, "{label}"),
        Some(at) => {
            let text = log["reset_at"].as_str().expect("a reset time");
            let parsed = DateTime::parse_from_rfc3339(text).expect("RFC 3339");
            assert_eq!(parsed, at, "{label}");
        }
    }
}

#[tokio::test]
async fn job_exit_codes_and_termination_message() {
    for (error, code) in [
        (JobError::Download("x".into()), 1),
        (JobError::Git("x".into()), 1),
        (JobError::Upload("x".into()), 1),
        (JobError::Io("x".into()), 1),
        (JobError::EnvelopeUnreadable("x".into()), 13),
        (JobError::EnvelopeInvalid(Vec::<ConfigProblem>::new()), 13),
        (JobError::NoAgentApi, 13),
        (JobError::Credential, 13),
        (
            JobError::HeadMismatch {
                expected: "a".into(),
                actual: "b".into(),
            },
            13,
        ),
    ] {
        assert_eq!(error.exit_code(), code);
    }

    let reset = now() + Duration::hours(5);
    for (failure, code, label, reset_at) in [
        (AdapterFailure::Execution("x".into()), 1, "execution", None),
        (AdapterFailure::AuthExpired, 10, "auth_expired", None),
        (
            AdapterFailure::QuotaExhausted {
                reset_at: Some(reset),
            },
            11,
            "quota_exhausted",
            Some(reset),
        ),
        (
            AdapterFailure::QuotaExhausted { reset_at: None },
            11,
            "quota_exhausted",
            None,
        ),
        (
            AdapterFailure::InvalidOutput("x".repeat(10_000)),
            12,
            "invalid_output",
            None,
        ),
        (
            AdapterFailure::Configuration(ConfigProblem::UnsupportedFeature("x".into())),
            13,
            "configuration",
            None,
        ),
        (AdapterFailure::Timeout, 14, "timeout", None),
        (AdapterFailure::TurnLimit, 15, "turn_limit", None),
    ] {
        let env = envelope("agent_developer");
        let job = Job::new(&env);
        let client = Fixed {
            result: Err(failure),
            transcript: vec!["{}".into()],
        };
        assert_eq!(job.run(Arc::new(client)).await, code, "{label}");
        assert_termination(&job.settings.termination_log, label, reset_at);
        assert_eq!(
            names(&job.uploads()),
            [pair(
                &transcript_name(&env),
                "application/x-olympus-transcript"
            )],
            "{label}: only the transcript of a failed attempt"
        );
        assert!(
            !job.calls().iter().any(|c| c.starts_with("result")),
            "{label}"
        );
    }

    let check = |job: Job, code: i32, label: &'static str| async move {
        assert_eq!(job.run(job.replay("success")).await, code, "{label}");
        let failure = if code == 1 {
            "execution"
        } else {
            "configuration"
        };
        assert_termination(&job.settings.termination_log, failure, None);
    };
    let env = envelope("agent_developer");

    let job = Job::new(&env);
    std::fs::remove_file(&job.settings.envelope_path).expect("remove");
    check(job, 13, "no envelope").await;

    let job = Job::new(&env);
    let mut bytes = serde_json::to_vec(&env).expect("bytes");
    bytes.resize(2 * 1024 * 1024 + 1, b' ');
    std::fs::write(&job.settings.envelope_path, bytes).expect("large");
    check(job, 13, "envelope over 2 MiB").await;

    let mut invalid = env.clone();
    invalid.deadline = now();
    check(Job::new(&invalid), 13, "invalid envelope").await;

    let mut job = Job::new(&env);
    job.api = Arc::new(FakeApi {
        fail_download: true,
        ..FakeApi::default()
    });
    check(job, 1, "download").await;

    let mut job = Job::new(&env);
    job.api = Arc::new(FakeApi {
        fail_upload: true,
        ..FakeApi::default()
    });
    check(job, 1, "upload").await;

    for (fail, code, label) in [(Fail::Head, 13, "head mismatch"), (Fail::Git, 1, "git")] {
        let mut job = Job::new(&env);
        job.workspace = Arc::new(FakeWorkspace {
            fail,
            ..FakeWorkspace::default()
        });
        check(job, code, label).await;
    }
}

/// Files as a Kubernetes Secret volume shows them: links to a dated directory.
fn mount(files: &[(&str, &str)]) -> TempDir {
    let dir = TempDir::new().expect("mount");
    let data = dir.path().join("..2026_12_14");
    std::fs::create_dir(&data).expect("data directory");
    symlink("..2026_12_14", dir.path().join("..data")).expect("data link");
    for (name, content) in files {
        std::fs::write(data.join(name), content).expect("a value");
        symlink(format!("..data/{name}"), dir.path().join(name)).expect("a file link");
    }
    dir
}

#[tokio::test]
async fn job_reads_only_the_oauth_token() {
    let job = Job::new(&envelope("llm"));
    let mounted = mount(&[
        ("oauth-token", &format!("{TOKEN}\n")),
        ("notes.json", r#"{"scopes":["user:inference"]}"#),
    ]);
    let read = oauth_token(mounted.path(), &job.registry).await;
    assert_eq!(read.expect("a token").as_deref(), Some(TOKEN));
    assert_eq!(job.registry.len(), 1, "nothing but the token is registered");
    assert!(job.registry.found_in(TOKEN.as_bytes()));
    let redactor = Redactor {
        registry: job.registry.clone(),
    };
    assert_eq!(
        redactor.redact(Surface::Transcript, TOKEN),
        "[REDACTED:credential]"
    );

    let client = Fixed {
        result: Ok(AgentResultBody {
            schema_version: 1,
            status: ResultStatus::Succeeded,
            summary: format!("The token is {TOKEN}"),
            files: Vec::new(),
            findings: Vec::new(),
            data: None,
        }),
        transcript: vec![format!("{{\"text\":\"{TOKEN}\"}}")],
    };
    assert_eq!(job.run(Arc::new(client)).await, 0);
    assert_eq!(job.registry.len(), 1, "the Job registers nothing itself");
    let uploads = job.uploads();
    assert_eq!(uploads.len(), 2);
    for upload in uploads {
        assert!(
            !String::from_utf8_lossy(&upload.bytes).contains(TOKEN),
            "{} holds the token",
            upload.name
        );
    }

    let registry = SecretRegistry::new();
    let none = oauth_token(mount(&[]).path(), &registry).await;
    assert_eq!(none.expect("no file is not an error"), None);
    assert_eq!(registry.len(), 0);

    let longest = "a".repeat(4_096);
    let read = oauth_token(mount(&[("oauth-token", &longest)]).path(), &registry).await;
    assert_eq!(read.expect("4096 bytes"), Some(longest));

    let registry = SecretRegistry::new();
    let read = oauth_token(mount(&[("oauth-token", "fake-8by")]).path(), &registry).await;
    assert_eq!(read.expect("8 bytes").as_deref(), Some("fake-8by"));
    assert!(registry.found_in(b"fake-8by"), "redacted from 8 bytes on");

    let long = "a".repeat(4_097);
    for (label, content) in [
        ("empty", ""),
        ("blank", " \n"),
        ("4097 bytes", long.as_str()),
        ("two lines", "fake-first-line\nfake-second-line\n"),
        ("a space", "fake-first fake-second"),
        // The registry would not redact it.
        ("7 bytes", "fake-7b\n"),
        ("not ASCII", "fake-t\u{f6}ken"),
    ] {
        let registry = SecretRegistry::new();
        let read = oauth_token(mount(&[("oauth-token", content)]).path(), &registry).await;
        let error = read.expect_err(label);
        assert!(matches!(error, JobError::Credential), "{label}: {error:?}");
        assert_eq!(error.exit_code(), 13, "{label}");
        let told = format!("{error} {error:?}");
        assert!(!told.contains("fake-") && !told.contains("aaaa"), "{told}");
        assert_eq!(registry.len(), 0, "{label}");
    }
}

#[test]
fn binary_runs_a_replayed_llm_envelope() {
    let root = TempDir::new().expect("root");
    let path = |name: &str| root.path().join(name);
    for dir in ["work", "credentials", "home", "api"] {
        std::fs::create_dir_all(path(dir)).expect("dir");
    }
    let mut env = envelope("llm");
    env.deadline = Utc::now() + Duration::hours(1);
    let mut raw = serde_json::to_value(&env).expect("value");
    raw["deadline"] = json!(env.deadline.to_rfc3339_opts(SecondsFormat::Secs, true));
    std::fs::write(path("envelope.json"), raw.to_string()).expect("envelope");

    let run = |api: bool| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_olympus-runner"));
        command
            .arg("run")
            .arg("--envelope")
            .arg(path("envelope.json"))
            .arg("--workdir")
            .arg(path("work"))
            .arg("--credentials")
            .arg(path("credentials"))
            .arg("--home")
            .arg(path("home"))
            .arg("--termination-log")
            .arg(path("termination-log"))
            .arg("--replay")
            .arg(fixtures())
            .args(["--case", "llm_valid"]);
        if api {
            command.arg("--api-dir").arg(path("api"));
        }
        command.output().expect("run olympus-runner")
    };

    let output = run(true);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result: Value = serde_json::from_slice(
        &std::fs::read(path("api/outputs/agent-result.json")).expect("agent-result.json"),
    )
    .expect("JSON");
    assert_eq!(
        result["data"],
        json!({"verdict":"pass","reason":"All criteria are met."})
    );

    let output = run(false);
    assert_eq!(output.status.code(), Some(13));
    assert_termination(&path("termination-log"), "configuration", None);
}
