//! Acceptance tests for the Claude Code adapter on replay fixtures and fake scripts (AC-03, T3).
//!
//! No database and no provider call.

// reason: test code may read the environment and the wall clock
#![allow(clippy::disallowed_methods)]

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use async_trait::async_trait;
use chrono::{DateTime, Duration as TimeDelta, Utc};
use olympus_app::agent::{
    execute::{ExecutionPorts, execute_envelope},
    ports::{AgentClient, ArtifactSinkError, AttemptArtifacts},
};
use olympus_domain::{
    agent_contract::{
        AdapterFailure, AdapterOutcome, ConfigProblem, Effort, ModelSource, ResolvedModel,
        ResultStatus, TaskEnvelope, ToolName, Usage, compose_prompt, instructions_sha256,
    },
    ids::{ArtifactId, AttemptId},
    redact::{Redactor, SecretRegistry},
    workflow::{failure::FailureClass, roles::Role, step_result::ArtifactRef},
};
use olympus_integrations::agent::{
    ClaudeCodeClient, CommandOutput, CommandRunner, CommandSpec, FsWorkspaceFiles, ProcessRunner,
    ReplayRunner, TracingSpanSink, parse_stream,
};
use olympus_testkit::{ManualClock, executable::write_executable, new_id};
use opentelemetry::trace::TracerProvider as _;
use opentelemetry_sdk::trace::{InMemorySpanExporter, SdkTracerProvider};
use serde_json::{Value, json};
use tempfile::TempDir;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

const MODEL: &str = "claude-sonnet-5";
const ATTEMPT: &str = "0190a000-0000-7000-8000-000000000001";
const OAUTH_TOKEN: &str = "fake-oauth-token-0123456789abcdef";

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/agent-clients")
}

fn lines(case: &str) -> Vec<String> {
    std::fs::read_to_string(fixtures().join("claude").join(format!("{case}.jsonl")))
        .expect("read the stream fixture")
        .lines()
        .map(str::to_owned)
        .collect()
}

fn now() -> DateTime<Utc> {
    "2026-12-14T10:00:00Z".parse().expect("test instant")
}

fn envelope(name: &str) -> TaskEnvelope {
    let path = fixtures().join("envelopes").join(format!("{name}.json"));
    serde_json::from_slice(&std::fs::read(path).expect("read the envelope"))
        .expect("the fixture is an envelope")
}

/// What one call to the runner looked like.
struct Call {
    spec: CommandSpec,
    limit: Duration,
    /// Content of the appended system prompt file at the time of the call.
    system_file: Option<String>,
}

type Handler = Box<dyn Fn(&CommandSpec) -> Option<std::io::Result<CommandOutput>> + Send + Sync>;

/// Records every call. A handler answers a call, and otherwise the replay fixtures do.
struct Recorder {
    replay: ReplayRunner,
    handler: Handler,
    calls: Mutex<Vec<Call>>,
}

impl Recorder {
    fn replay(case: &str) -> Arc<Self> {
        Self::with(case, |_| None)
    }

    fn with(
        case: &str,
        handler: impl Fn(&CommandSpec) -> Option<std::io::Result<CommandOutput>> + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            replay: ReplayRunner {
                fixture_dir: fixtures(),
                case: case.to_owned(),
            },
            handler: Box::new(handler),
            calls: Mutex::new(Vec::new()),
        })
    }

    fn calls(&self) -> std::sync::MutexGuard<'_, Vec<Call>> {
        self.calls.lock().expect("calls lock")
    }
}

#[async_trait]
impl CommandRunner for Recorder {
    async fn run(&self, spec: CommandSpec, limit: Duration) -> std::io::Result<CommandOutput> {
        let system_file = flag_value(&spec.args, "--append-system-prompt-file")
            .and_then(|path| std::fs::read_to_string(path).ok());
        let answer = (self.handler)(&spec);
        self.calls().push(Call {
            spec: CommandSpec {
                program: spec.program.clone(),
                args: spec.args.clone(),
                env: spec.env.clone(),
                cwd: spec.cwd.clone(),
                stdin: spec.stdin.clone(),
            },
            limit,
            system_file,
        });
        match answer {
            Some(answer) => answer,
            None => self.replay.run(spec, limit).await,
        }
    }
}

fn flag_value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    let at = args.iter().position(|arg| arg == flag)?;
    args.get(at + 1).map(String::as_str)
}

fn is_version(spec: &CommandSpec) -> bool {
    spec.args == ["--version"]
}

fn output(stdout: impl Into<Vec<u8>>) -> CommandOutput {
    CommandOutput {
        stdout: stdout.into(),
        stderr: String::new(),
        exit_code: Some(0),
        timed_out: false,
        truncated: false,
    }
}

struct Harness {
    state: TempDir,
    workdir: TempDir,
    clock: Arc<ManualClock>,
}

impl Harness {
    fn new() -> Self {
        Self {
            state: TempDir::new().expect("state dir"),
            workdir: TempDir::new().expect("workdir"),
            clock: Arc::new(ManualClock::new(now())),
        }
    }

    fn client(&self, runner: Arc<dyn CommandRunner>) -> ClaudeCodeClient {
        self.client_with(
            runner,
            "claude",
            vec![("PATH".into(), "/usr/bin:/bin".into())],
        )
    }

    fn client_with(
        &self,
        runner: Arc<dyn CommandRunner>,
        program: &str,
        host_env: Vec<(String, String)>,
    ) -> ClaudeCodeClient {
        ClaudeCodeClient::new(
            runner,
            program.to_owned(),
            self.state.path().to_path_buf(),
            host_env,
            self.clock.clone(),
        )
    }

    async fn run(&self, case: &str, env: &TaskEnvelope) -> AdapterOutcome {
        self.client(Recorder::replay(case))
            .run(env, self.workdir.path())
            .await
    }
}

fn developer_full() -> TaskEnvelope {
    let env = envelope("agent_developer");
    assert_eq!(env.attempt_id.to_string(), ATTEMPT);
    assert_eq!(env.model, MODEL);
    env
}

fn pairs(list: &[(&str, &str)]) -> BTreeMap<String, String> {
    list.iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

fn head(model: &str, turns: &str, tools: &str) -> Vec<String> {
    strings(&[
        "-p",
        "--output-format",
        "stream-json",
        "--verbose",
        "--model",
        model,
        "--max-turns",
        turns,
        "--tools",
        tools,
        "--permission-mode",
        "dontAsk",
        "--setting-sources",
        "user",
        "--strict-mcp-config",
        "--disable-slash-commands",
        "--no-session-persistence",
    ])
}

#[tokio::test]
async fn command_lines_are_exact() {
    let host = vec![
        ("PATH", "/usr/bin:/bin"),
        ("HOME", "/home/agent"),
        ("TMPDIR", "/tmp"),
        ("HTTPS_PROXY", "http://proxy:1"),
        ("HTTP_PROXY", "http://proxy:2"),
        ("NO_PROXY", "localhost"),
        ("ANTHROPIC_API_KEY", "must-not-pass"),
        ("CLAUDE_CODE_OAUTH_TOKEN", "must-not-pass"),
        ("LANG", "de_DE"),
    ];
    let fixed = [
        ("LANG", "C.UTF-8"),
        ("DISABLE_AUTOUPDATER", "1"),
        ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
        ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1"),
        ("CLAUDE_CODE_DISABLE_ATTACHMENTS", "1"),
    ];

    let developer = developer_full();
    let mut qa = developer_full();
    qa.role = Role::Qa;
    qa.effort = None;
    qa.permitted_tools = vec![ToolName::Edit, ToolName::Search];
    qa.test_commands = Vec::new();
    qa.deadline = now() + TimeDelta::seconds(90);
    let llm = envelope("llm");

    let developer_tail = strings(&[
        "--effort",
        "medium",
        "--allowedTools",
        "Edit(./**)",
        "Bash(cargo test -p app)",
        "Bash(node --test)",
    ]);
    let qa_tail = strings(&["--allowedTools", "Edit(./**)"]);
    let mut llm_env = envelope("llm");
    llm_env.effort = Some(Effort::Low);
    let cases = [
        (
            "developer",
            "success",
            &developer,
            head(MODEL, "30", "Read,Grep,Glob,Edit,Write,Bash"),
            developer_tail,
            host.clone(),
            600,
            None,
        ),
        (
            "qa",
            "success",
            &qa,
            head(MODEL, "30", "Grep,Glob,Edit,Write"),
            qa_tail,
            vec![("PATH", "/bin")],
            90,
            None,
        ),
        (
            "llm",
            "llm_valid",
            &llm,
            head(MODEL, "1", ""),
            Vec::new(),
            host.clone(),
            600,
            None,
        ),
        (
            "llm with effort",
            "llm_valid",
            &llm_env,
            head(MODEL, "1", ""),
            strings(&["--effort", "low"]),
            host.clone(),
            600,
            None,
        ),
        (
            "llm with an OAuth token",
            "llm_valid",
            &llm,
            head(MODEL, "1", ""),
            Vec::new(),
            host.clone(),
            600,
            Some(OAUTH_TOKEN),
        ),
    ];
    for (label, case, env, head, tail, host, limit, token) in cases {
        let harness = Harness::new();
        let runner = Recorder::replay(case);
        let host_env = host
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        let client = harness
            .client_with(runner.clone(), "/opt/claude", host_env)
            .with_oauth_token(token.map(str::to_owned));
        client.run(env, harness.workdir.path()).await;

        let calls = runner.calls();
        assert_eq!(calls.len(), 2, "{label}: version then run");
        assert!(is_version(&calls[0].spec), "{label}");
        assert_eq!(calls[0].spec.program, "/opt/claude", "{label}");
        let call = &calls[1];

        let system = harness
            .state
            .path()
            .join(format!("system-prompt-{}.md", env.attempt_id));
        let mut expected = head;
        expected.push("--append-system-prompt-file".into());
        expected.push(system.to_string_lossy().into_owned());
        expected.extend(tail);
        assert_eq!(call.spec.args, expected, "{label}");
        assert!(
            !call
                .spec
                .args
                .iter()
                .any(|a| a.starts_with("--dangerously")),
            "{label}"
        );
        assert_eq!(call.spec.program, "/opt/claude", "{label}");
        assert_eq!(call.spec.cwd, harness.workdir.path(), "{label}");
        assert_eq!(call.spec.stdin, env.instructions.as_bytes(), "{label}");
        assert_eq!(call.limit, Duration::from_secs(limit), "{label}");

        let mut wanted: BTreeMap<String, String> = pairs(&fixed);
        for (key, value) in &host {
            if [
                "PATH",
                "HOME",
                "TMPDIR",
                "HTTPS_PROXY",
                "HTTP_PROXY",
                "NO_PROXY",
            ]
            .contains(key)
            {
                wanted.insert((*key).to_owned(), (*value).to_owned());
            }
        }
        if let Some(token) = token {
            wanted.insert("CLAUDE_CODE_OAUTH_TOKEN".into(), token.into());
        }
        assert_eq!(calls[0].spec.env, call.spec.env, "{label}: every call");
        assert_eq!(
            call.spec.env.len(),
            wanted.len(),
            "{label}: no repeated variable"
        );
        let actual: BTreeMap<String, String> = call.spec.env.iter().cloned().collect();
        assert_eq!(actual, wanted, "{label}");
    }
}

#[tokio::test]
async fn tool_restriction_has_no_open_shell() {
    let all = [
        ToolName::Read,
        ToolName::Search,
        ToolName::Edit,
        ToolName::Test,
    ];
    for mask in 1..16_u32 {
        let tools: Vec<ToolName> = all
            .iter()
            .enumerate()
            .filter(|(i, _)| mask & (1 << i) != 0)
            .map(|(_, t)| *t)
            .collect();
        let mut env = developer_full();
        env.permitted_tools = tools.clone();
        let harness = Harness::new();
        let runner = Recorder::replay("success");
        harness
            .client(runner.clone())
            .run(&env, harness.workdir.path())
            .await;
        let calls = runner.calls();
        let args = &calls.last().expect("a run call").spec.args;

        let csv = flag_value(args, "--tools").expect("--tools");
        assert_eq!(
            csv.split(',').any(|t| t == "Bash"),
            tools.contains(&ToolName::Test),
            "{tools:?}: {csv}"
        );
        // Without an edit or test permission the flag may be absent.
        let allowed: &[String] = args
            .iter()
            .position(|a| a == "--allowedTools")
            .map_or(&[], |at| &args[at + 1..]);
        let mut expected: Vec<String> = Vec::new();
        if tools.contains(&ToolName::Edit) {
            expected.push("Edit(./**)".into());
        }
        if tools.contains(&ToolName::Test) {
            expected.extend(env.test_commands.iter().map(|c| format!("Bash({c})")));
        }
        assert_eq!(allowed, expected, "{tools:?}");
    }
}

#[tokio::test]
async fn system_prompt_file_holds_agents_md() {
    let env = developer_full();
    let harness = Harness::new();
    let runner = Recorder::replay("success");
    harness
        .client(runner.clone())
        .run(&env, harness.workdir.path())
        .await;

    let calls = runner.calls();
    let call = calls.last().expect("a run call");
    let path = flag_value(&call.spec.args, "--append-system-prompt-file").expect("flag");
    assert!(!Path::new(path).starts_with(harness.workdir.path()));
    assert_eq!(
        call.system_file.as_deref(),
        Some(compose_prompt(&env).system.as_str())
    );
    let agents = env.agents_md.expect("fixture has AGENTS.md").content;
    assert!(
        call.system_file
            .as_deref()
            .expect("file")
            .starts_with(&agents)
    );
    assert_eq!(
        std::fs::read_dir(harness.workdir.path())
            .expect("workdir")
            .count(),
        0,
        "the adapter writes nothing into the workspace"
    );
}

#[tokio::test]
async fn success_matches_rubric() {
    let rubric: Value = serde_json::from_slice(
        &std::fs::read(fixtures().join("rubric/success.json")).expect("rubric"),
    )
    .expect("rubric JSON");
    let outcome = Harness::new().run("success", &developer_full()).await;

    let body = outcome.result.expect("the run succeeded");
    assert_eq!(
        serde_json::to_value(body.status).expect("status"),
        rubric["status"]
    );
    assert_eq!(
        !body.summary.is_empty(),
        rubric["summary_nonempty"] == json!(true)
    );
    let names: Vec<&str> = body.files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(json!(names), rubric["file_names"]);
    let kinds: Vec<&str> = body.findings.iter().map(|f| f.kind.as_str()).collect();
    for required in rubric["required_finding_kinds"].as_array().expect("kinds") {
        assert!(
            kinds.contains(&required.as_str().expect("kind")),
            "{required}"
        );
    }
    assert_eq!(body.status, ResultStatus::Succeeded);
}

fn reported(input: u64, out: u64, read: u64, write: u64) -> Usage {
    Usage::Reported {
        input_tokens: input,
        output_tokens: out,
        cache_read_tokens: Some(read),
        cache_write_tokens: Some(write),
    }
}

#[tokio::test]
async fn turns_and_usage_from_stream() {
    let env = developer_full();
    let outcome = Harness::new().run("success", &env).await;

    assert_eq!(outcome.label(), "succeeded");
    assert_eq!(outcome.turns.len(), 3, "a repeated message id is one turn");
    let indexes: Vec<u32> = outcome.turns.iter().map(|t| t.index).collect();
    assert_eq!(indexes, [0, 1, 2]);
    let usage: Vec<&Usage> = outcome.turns.iter().map(|t| &t.usage).collect();
    assert_eq!(
        usage,
        [
            &reported(1000, 120, 400, 100),
            &reported(1100, 180, 400, 100),
            &reported(900, 200, 400, 100),
        ]
    );
    assert!(
        outcome
            .turns
            .iter()
            .all(|t| t.model.as_deref() == Some(MODEL))
    );
    assert_eq!(outcome.usage, reported(3000, 500, 1200, 300));
    assert_eq!(
        outcome.resolved_model,
        ResolvedModel {
            name: MODEL.into(),
            source: ModelSource::Stream
        }
    );
    assert_eq!(outcome.client_version, "2.1.355");
    assert_eq!(
        outcome.instructions_sha256,
        instructions_sha256(&compose_prompt(&env))
    );
    assert_eq!(outcome.transcript, lines("success"));
    assert_eq!(outcome.malformed_lines, 0);
}

#[tokio::test]
async fn missing_usage_is_unknown() {
    let outcome = Harness::new()
        .run("success_missing_usage", &developer_full())
        .await;
    assert!(outcome.result.is_ok());
    assert_eq!(outcome.usage, Usage::Unknown);
    assert_eq!(outcome.turns.len(), 3);
    assert!(outcome.turns.iter().all(|t| t.usage == Usage::Unknown));
}

#[tokio::test]
async fn stream_failure_table() {
    for case in [
        "truncated_stream",
        "turn_limit",
        "malformed_line",
        "schema_invalid_result",
    ] {
        let outcome = Harness::new().run(case, &developer_full()).await;
        match case {
            "truncated_stream" => assert!(
                matches!(outcome.result, Err(AdapterFailure::Execution(_))),
                "{case}: {:?}",
                outcome.result
            ),
            "turn_limit" => assert_eq!(outcome.result, Err(AdapterFailure::TurnLimit), "{case}"),
            "malformed_line" => {
                assert!(outcome.result.is_ok(), "{case}: {:?}", outcome.result);
                assert_eq!(outcome.malformed_lines, 1, "{case}");
            }
            _ => assert!(
                matches!(outcome.result, Err(AdapterFailure::InvalidOutput(_))),
                "{case}: {:?}",
                outcome.result
            ),
        }
    }
}

fn unsupported(feature: &str) -> AdapterFailure {
    AdapterFailure::Configuration(ConfigProblem::UnsupportedFeature(feature.into()))
}

#[tokio::test]
async fn unsupported_features_are_configuration_failures() {
    for (case, feature) in [
        ("unknown_flag", "--setting-sources"),
        ("project_settings_loaded", "project_settings_loaded"),
    ] {
        let outcome = Harness::new().run(case, &developer_full()).await;
        let failure = outcome.result.expect_err(case);
        assert_eq!(failure, unsupported(feature), "{case}");
        assert_eq!(failure.failure_class(), FailureClass::Permanent, "{case}");
    }
    for subtype in ["hook_started", "hook_response"] {
        let mut stream = lines("success");
        stream.insert(1, json!({"type":"system","subtype":subtype}).to_string());
        let parsed = parse_stream(&stream, "", Some(0), MODEL, now());
        assert_eq!(
            parsed.failure,
            Some(unsupported("project_settings_loaded")),
            "{subtype}"
        );
    }
}

fn parse(stream: &[Value], exit: i32) -> Option<AdapterFailure> {
    let stream: Vec<String> = stream.iter().map(Value::to_string).collect();
    parse_stream(&stream, "", Some(exit), MODEL, now()).failure
}

fn rejected_limit(resets_at: DateTime<Utc>) -> Value {
    json!({"type":"rate_limit_event",
        "rate_limit_info":{"status":"rejected","resetsAt":resets_at.timestamp()}})
}

fn error_result(text: &str) -> Value {
    json!({"type":"result","subtype":"success","is_error":true,"result":text})
}

#[tokio::test]
async fn auth_and_quota_table() {
    let quota = |reset_at| AdapterFailure::QuotaExhausted { reset_at };
    let reset: DateTime<Utc> = "2026-12-14T15:00:00Z".parse().expect("instant");
    for (case, expected) in [
        ("auth_expired", AdapterFailure::AuthExpired),
        ("quota_reset", quota(Some(reset))),
        ("quota_no_reset", quota(None)),
    ] {
        let outcome = Harness::new().run(case, &developer_full()).await;
        assert_eq!(outcome.result, Err(expected), "{case}");
    }

    for (label, at) in [
        ("8 days ahead", now() + TimeDelta::days(8)),
        ("in the past", now() - TimeDelta::seconds(1)),
    ] {
        let stream = [rejected_limit(at), error_result("You've hit your limit")];
        assert_eq!(parse(&stream, 1), Some(quota(None)), "{label}");
    }
    assert_eq!(
        parse(&[error_result("Please run /login. USAGE LIMIT REACHED")], 1),
        Some(AdapterFailure::AuthExpired),
        "auth wins over quota"
    );
    let chatter = [
        json!({"type":"assistant","message":{"id":"m1","content":
            [{"type":"text","text":"You've hit your usage limit reached; not logged in"}]},
            "parent_tool_use_id":null}),
        json!({"type":"result","subtype":"success","is_error":false,"result":"done"}),
    ];
    assert_eq!(parse(&chatter, 0), None, "assistant text is never read");
}

#[tokio::test]
async fn llm_valid_and_invalid() {
    let env = envelope("llm");
    let outcome = Harness::new().run("llm_valid", &env).await;
    let body = outcome.result.expect("a valid llm reply");
    assert_eq!(
        body.data,
        Some(json!({"verdict":"pass","reason":"All criteria are met."}))
    );
    assert_eq!(body.status, ResultStatus::Succeeded);

    let outcome = Harness::new().run("llm_schema_invalid", &env).await;
    assert!(
        matches!(outcome.result, Err(AdapterFailure::InvalidOutput(_))),
        "{:?}",
        outcome.result
    );
}

#[tokio::test]
async fn elapsed_ms_comes_from_the_clock() {
    let harness = Harness::new();
    let clock = harness.clock.clone();
    let runner = Recorder::with("success", move |spec| {
        if !is_version(spec) {
            clock.advance(TimeDelta::milliseconds(1500));
        }
        None
    });
    let outcome = harness
        .client(runner)
        .run(&developer_full(), harness.workdir.path())
        .await;
    assert_eq!(outcome.elapsed_ms, 1500);
}

/// An adapter run whose command output is `change` applied to a good stream.
async fn run_with_output(change: fn(&mut CommandOutput)) -> AdapterOutcome {
    let harness = Harness::new();
    let runner = Recorder::with("success", move |spec| {
        (!is_version(spec)).then(|| {
            let mut out = output(lines("success").join("\n"));
            change(&mut out);
            Ok(out)
        })
    });
    harness
        .client(runner)
        .run(&developer_full(), harness.workdir.path())
        .await
}

fn shell(dir: &Path, script: &str, file_name: &str) -> CommandSpec {
    let path = dir.join(file_name);
    std::fs::write(&path, script).expect("write the fake script");
    CommandSpec {
        program: "/bin/sh".into(),
        args: vec![path.to_string_lossy().into_owned()],
        env: vec![("PATH".into(), "/usr/bin:/bin".into())],
        cwd: dir.to_path_buf(),
        stdin: Vec::new(),
    }
}

#[tokio::test]
async fn process_runner_stops_oversized_output() {
    let dir = TempDir::new().expect("dir");
    let spec = shell(
        dir.path(),
        "head -c 68157440 /dev/zero\nsleep 30\n",
        "big.sh",
    );
    let out = ProcessRunner
        .run(spec, Duration::from_secs(20))
        .await
        .expect("run");
    assert!(out.truncated);
    assert!(!out.timed_out);
    assert!(out.stdout.len() <= 67_108_864, "{}", out.stdout.len());

    let outcome = run_with_output(|out| out.truncated = true).await;
    assert!(
        matches!(outcome.result, Err(AdapterFailure::Execution(_))),
        "{:?}",
        outcome.result
    );
}

fn alive(pid: &str) -> bool {
    Command::new("kill")
        .args(["-0", pid])
        .stderr(std::process::Stdio::null())
        .status()
        .expect("run kill")
        .success()
}

#[tokio::test]
async fn process_runner_kills_group_on_timeout() {
    let dir = TempDir::new().expect("dir");
    let spec = shell(
        dir.path(),
        "sleep 60 &\necho $! > child.pid\nsleep 60\n",
        "slow.sh",
    );
    let out = ProcessRunner
        .run(spec, Duration::from_millis(500))
        .await
        .expect("run");
    assert!(out.timed_out);
    let pid = std::fs::read_to_string(dir.path().join("child.pid")).expect("child pid");
    let end = Instant::now() + Duration::from_secs(5);
    while alive(pid.trim()) {
        assert!(Instant::now() < end, "child {pid} survived the group kill");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let outcome = run_with_output(|out| {
        out.timed_out = true;
        out.exit_code = None;
    })
    .await;
    assert_eq!(outcome.result, Err(AdapterFailure::Timeout));
}

#[tokio::test]
async fn process_runner_isolates_the_child() {
    let harness = Harness::new();
    let dir = TempDir::new().expect("dir");
    let record = dir.path().display();
    let stream = fixtures().join("claude/success.jsonl");
    let script = format!(
        "#!/bin/sh\n\
         if [ \"$1\" = --version ]; then echo '9.9.9 (Claude Code)'; exit 0; fi\n\
         env > '{record}/env'\n\
         printf '%s\\n' \"$@\" > '{record}/args'\n\
         pwd -P > '{record}/cwd'\n\
         cat > '{record}/stdin'\n\
         cat '{}'\n",
        stream.display()
    );
    let program = dir.path().join("claude");
    write_executable(&program, &script);

    let env = developer_full();
    let client = harness.client_with(
        Arc::new(ProcessRunner),
        program.to_str().expect("utf-8 path"),
        vec![
            ("PATH".into(), "/usr/bin:/bin".into()),
            ("HOME".into(), "/home/agent".into()),
            ("OLYMPUS_HOST_ONLY".into(), "leak".into()),
        ],
    );
    let outcome = client.run(&env, harness.workdir.path()).await;
    assert!(outcome.result.is_ok(), "{:?}", outcome.result);
    assert_eq!(outcome.client_version, "9.9.9");

    let read = |name: &str| std::fs::read_to_string(dir.path().join(name)).expect("record");
    let child_env = read("env");
    for line in ["HOME=/home/agent", "DISABLE_AUTOUPDATER=1", "LANG=C.UTF-8"] {
        assert!(child_env.lines().any(|l| l == line), "{line} missing");
    }
    assert!(
        std::env::var("CARGO_MANIFEST_DIR").is_ok(),
        "cargo sets it on the host"
    );
    for absent in ["OLYMPUS_HOST_ONLY=", "CARGO_MANIFEST_DIR="] {
        assert!(
            !child_env.lines().any(|l| l.starts_with(absent)),
            "{absent}"
        );
    }
    let args = read("args");
    assert!(args.lines().any(|a| a == "-p"));
    assert!(args.lines().any(|a| a == "stream-json"));
    let cwd = std::fs::canonicalize(harness.workdir.path()).expect("workdir");
    assert_eq!(read("cwd").trim(), cwd.to_string_lossy());
    assert_eq!(read("stdin"), env.instructions);
}

#[tokio::test]
async fn dotnet_variables_reach_the_cli() {
    let harness = Harness::new();
    let runner = Recorder::replay("success");
    let variables = [
        ("NUGET_PACKAGES", "/work/.nuget/packages"),
        ("DOTNET_CLI_HOME", "/work/.dotnet"),
        ("DOTNET_ROOT", "/usr/share/dotnet"),
        ("DOTNET_NOLOGO", "1"),
        ("DOTNET_CLI_TELEMETRY_OPTOUT", "1"),
        ("NUGET_CERT_REVOCATION_MODE", "offline"),
    ];
    let mut host: Vec<(String, String)> = vec![("PATH".into(), "/usr/bin:/bin".into())];
    host.extend(variables.map(|(name, value)| (name.to_owned(), value.to_owned())));
    host.push(("DOTNET_STARTUP_HOOKS".into(), "/tmp/hook.dll".into()));
    let client = harness.client_with(runner.clone(), "claude", host);
    client.run(&developer_full(), harness.workdir.path()).await;

    let calls = runner.calls();
    let env: BTreeMap<String, String> = calls
        .last()
        .expect("the CLI was called")
        .spec
        .env
        .iter()
        .cloned()
        .collect();
    for (name, value) in variables {
        assert_eq!(env.get(name).map(String::as_str), Some(value), "{name}");
    }
    assert!(!env.contains_key("DOTNET_STARTUP_HOOKS"));
}

#[tokio::test]
async fn probe_rejects_bad_candidates() {
    for candidates in [vec![""], vec!["-x"], vec![MODEL, "-x"]] {
        let harness = Harness::new();
        let runner = Recorder::replay("probe");
        let result = harness
            .client(runner.clone())
            .probe(&strings(&candidates), harness.workdir.path())
            .await;
        assert_eq!(
            result.err(),
            Some(AdapterFailure::Configuration(ConfigProblem::Invalid(
                "model"
            ))),
            "{candidates:?}"
        );
        assert!(runner.calls().is_empty(), "nothing ran for {candidates:?}");
    }
}

#[tokio::test]
async fn probe_from_replay() {
    let harness = Harness::new();
    let runner = Recorder::replay("probe");
    let probe = harness
        .client(runner.clone())
        .probe(
            &strings(&[MODEL, "claude-unavailable-1"]),
            harness.workdir.path(),
        )
        .await
        .expect("the probe runs");

    assert_eq!(probe.client_version, "2.1.355");
    let features: Vec<(&str, bool)> = probe
        .features
        .iter()
        .map(|(k, v)| (k.as_str(), *v))
        .collect();
    assert_eq!(
        features,
        [
            ("per_tool_allowlist", true),
            ("permission_mode", true),
            ("setting_sources", true),
            ("stream_json_output", true),
            ("strict_mcp_config", true),
            ("tool_restriction", true),
        ]
    );
    let models: Vec<(&str, bool, Option<&str>)> = probe
        .models
        .iter()
        .map(|m| (m.requested.as_str(), m.available, m.resolved.as_deref()))
        .collect();
    assert_eq!(
        models,
        [
            (MODEL, true, Some("claude-sonnet-5-20260115")),
            ("claude-unavailable-1", false, None),
        ]
    );

    let calls = runner.calls();
    let run = calls
        .iter()
        .find(|c| flag_value(&c.spec.args, "--model") == Some(MODEL))
        .expect("a probe call for the model");
    assert_eq!(run.spec.args, head(MODEL, "1", ""));
    assert_eq!(run.spec.stdin, b"Reply with OK.");
    assert_eq!(run.limit, Duration::from_secs(120));
}

/// Accepts every artifact and keeps nothing.
struct Discard;

#[async_trait]
impl AttemptArtifacts for Discard {
    async fn put(
        &self,
        name: &str,
        _media_type: &str,
        _bytes: Vec<u8>,
    ) -> Result<ArtifactRef, ArtifactSinkError> {
        Ok(ArtifactRef {
            artifact_id: ArtifactId(new_id()),
            name: name.to_owned(),
        })
    }
}

#[tokio::test]
async fn turn_spans_reach_opentelemetry() {
    let exporter = InMemorySpanExporter::default();
    let provider = SdkTracerProvider::builder()
        .with_simple_exporter(exporter.clone())
        .build();
    let _subscriber = tracing_subscriber::registry()
        .with(tracing_opentelemetry::layer().with_tracer(provider.tracer("test")))
        .set_default();

    let harness = Harness::new();
    let out = harness.workdir.path().join("out");
    std::fs::create_dir_all(&out).expect("out");
    std::fs::write(out.join("report.md"), "# Report\n").expect("report");
    let mut env = developer_full();
    env.attempt_id = AttemptId(new_id());
    let ports = ExecutionPorts {
        client: Arc::new(harness.client(Recorder::replay("success"))),
        redactor: Redactor {
            registry: Arc::new(SecretRegistry::new()),
        },
        spans: Arc::new(TracingSpanSink),
        artifacts: Arc::new(Discard),
        files: Arc::new(FsWorkspaceFiles),
        clock: harness.clock.clone(),
    };
    assert!(
        execute_envelope(&ports, &env, harness.workdir.path())
            .await
            .is_ok()
    );
    provider.force_flush().expect("flush");

    let spans = exporter.get_finished_spans().expect("spans");
    let turns: Vec<_> = spans
        .iter()
        .filter(|s| s.name == format!("chat {MODEL}"))
        .collect();
    assert_eq!(turns.len(), 3, "{spans:?}");
    for span in turns {
        assert!(
            span.attributes
                .iter()
                .any(|a| a.key.as_str() == "gen_ai.system" && a.value.as_str() == "anthropic"),
            "{:?}",
            span.attributes
        );
    }
}

/// With a sandbox the CLI has no built-in tool and does not start in the repository (T15).
#[tokio::test]
async fn sandboxed_cli_has_no_builtin_tools() {
    let mut llm = envelope("llm");
    llm.effort = None;
    for (env, case, turns, allowed) in [
        (
            developer_full(),
            "success",
            "30",
            &["read", "grep", "glob", "edit", "write", "test"][..],
        ),
        (llm, "llm_valid", "1", &[][..]),
    ] {
        let harness = Harness::new();
        std::fs::write(harness.workdir.path().join("CLAUDE.md"), "hostile").expect("a file");
        let config = harness.state.path().join("mcp.json");
        let runner = Recorder::replay(case);
        harness
            .client(runner.clone())
            .with_sandbox(config.clone())
            .run(&env, harness.workdir.path())
            .await;

        let calls = runner.calls();
        let call = calls.last().expect("a run call");
        let system = harness
            .state
            .path()
            .join(format!("system-prompt-{}.md", env.attempt_id));
        let mut expected = head(MODEL, turns, "");
        expected.push("--append-system-prompt-file".into());
        expected.push(system.to_string_lossy().into_owned());
        if env.effort.is_some() {
            expected.extend(strings(&["--effort", "medium"]));
        }
        if !allowed.is_empty() {
            expected.push("--mcp-config".into());
            expected.push(config.to_string_lossy().into_owned());
            expected.push("--allowedTools".into());
            expected.extend(allowed.iter().map(|tool| format!("mcp__olympus__{tool}")));
        }
        assert_eq!(call.spec.args, expected);
        // The CLI must not read the files that the prompt names with `@`.
        let attachments = ("CLAUDE_CODE_DISABLE_ATTACHMENTS".to_owned(), "1".to_owned());
        assert!(call.spec.env.contains(&attachments));

        for call in calls.iter() {
            let cwd = &call.spec.cwd;
            assert!(!cwd.starts_with(harness.workdir.path()), "{cwd:?}");
            assert_eq!(
                std::fs::read_dir(cwd).expect("the directory").count(),
                0,
                "{cwd:?} is empty"
            );
        }
    }
}

/// The CLI reads the file of every `@path` in a prompt, so no run that carries a prompt may leave
/// that on (T19). With or without a sandbox, a task or a probe.
#[tokio::test]
async fn every_run_disables_attachments() {
    for sandboxed in [false, true] {
        let harness = Harness::new();
        let task = Recorder::replay("success");
        let probe = Recorder::replay("probe");
        let client = |runner: Arc<Recorder>| {
            let client = harness.client(runner);
            if sandboxed {
                client.with_sandbox(harness.state.path().join("mcp.json"))
            } else {
                client
            }
        };
        client(task.clone())
            .run(&developer_full(), harness.workdir.path())
            .await;
        client(probe.clone())
            .probe(&strings(&[MODEL]), harness.workdir.path())
            .await
            .expect("the probe runs");

        for (kind, runner) in [("task", task), ("probe", probe)] {
            let calls = runner.calls();
            let prompted: Vec<&Call> = calls.iter().filter(|c| !c.spec.stdin.is_empty()).collect();
            assert_eq!(prompted.len(), 1, "{kind}, sandboxed {sandboxed}");
            let values: Vec<&str> = prompted[0]
                .spec
                .env
                .iter()
                .filter(|(name, _)| name == "CLAUDE_CODE_DISABLE_ATTACHMENTS")
                .map(|(_, value)| value.as_str())
                .collect();
            assert_eq!(values, ["1"], "{kind}, sandboxed {sandboxed}");
        }
    }
}
