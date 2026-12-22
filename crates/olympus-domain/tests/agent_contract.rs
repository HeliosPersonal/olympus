//! Acceptance tests for the agent task envelope, result and profile contract (AC-03, T3).

use std::path::Path;

use chrono::{DateTime, Duration, Utc};
use olympus_domain::{
    agent_contract::{
        AdapterFailure, AgentsMd, ClientKind, ConfigProblem, Effort, OutputError, ResultStatus,
        StepMode, TaskEnvelope, ToolName, compose_prompt, envelope_sha256, instructions_sha256,
        parse_result, validate_envelope,
    },
    ids::ProjectId,
    profiles::{FailoverPolicy, NewProfile, ProfileBudget, ProfileProblem, validate_profile},
    workflow::{failure::FailureClass, roles::Role},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const SENTENCE: &str =
    "Reply with exactly one JSON object that matches this JSON Schema and nothing else.";

fn now() -> DateTime<Utc> {
    "2026-12-14T10:00:00Z".parse().expect("test instant")
}

fn fixture(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/agent-clients/envelopes")
        .join(name);
    serde_json::from_slice(&std::fs::read(path).expect("read the envelope fixture"))
        .expect("the fixture is JSON")
}

fn schema(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/agent_contract/schemas")
        .join(name);
    serde_json::from_slice(&std::fs::read(&path).expect("read the embedded schema"))
        .expect("the schema is JSON")
}

fn envelope(name: &str) -> TaskEnvelope {
    serde_json::from_value(fixture(name)).expect("the fixture is an envelope")
}

fn developer() -> TaskEnvelope {
    envelope("agent_developer.json")
}

fn llm() -> TaskEnvelope {
    envelope("llm.json")
}

fn sorted(problems: &[ConfigProblem]) -> Vec<String> {
    let mut out: Vec<String> = problems.iter().map(|p| format!("{p:?}")).collect();
    out.sort();
    out
}

type Mutation = Box<dyn Fn(&mut TaskEnvelope)>;

fn row(
    label: &'static str,
    base: fn() -> TaskEnvelope,
    change: impl Fn(&mut TaskEnvelope) + 'static,
    expected: Vec<ConfigProblem>,
) -> (
    &'static str,
    fn() -> TaskEnvelope,
    Mutation,
    Vec<ConfigProblem>,
) {
    (label, base, Box::new(change), expected)
}

#[test]
fn envelope_validation_table() {
    use ConfigProblem::{Invalid, MissingField, SchemaVersion};
    let ok: Vec<ConfigProblem> = Vec::new();
    let rows = vec![
        row("developer fixture", developer, |_| {}, ok.clone()),
        row("llm fixture", llm, |_| {}, ok.clone()),
        row(
            "schema 2",
            developer,
            |e| e.schema_version = 2,
            vec![SchemaVersion(2)],
        ),
        row(
            "short source",
            developer,
            |e| e.source_revision = "a".repeat(39),
            vec![Invalid("source_revision")],
        ),
        row(
            "uppercase source",
            developer,
            |e| e.source_revision = "A".repeat(40),
            vec![Invalid("source_revision")],
        ),
        row(
            "resume ok",
            developer,
            |e| e.resume_sha = Some("c".repeat(40)),
            ok.clone(),
        ),
        row(
            "resume bad",
            developer,
            |e| e.resume_sha = Some("xyz".into()),
            vec![Invalid("resume_sha")],
        ),
        row(
            "instructions empty",
            developer,
            |e| e.instructions.clear(),
            vec![Invalid("instructions")],
        ),
        row(
            "instructions at cap",
            developer,
            |e| e.instructions = "x".repeat(200_000),
            ok.clone(),
        ),
        row(
            "instructions over cap",
            developer,
            |e| e.instructions = "x".repeat(200_001),
            vec![Invalid("instructions")],
        ),
        row(
            "deadline now",
            developer,
            |e| e.deadline = now(),
            vec![Invalid("deadline")],
        ),
        row(
            "deadline next second",
            developer,
            |e| e.deadline = now() + Duration::seconds(1),
            ok.clone(),
        ),
        row(
            "turns 0",
            developer,
            |e| e.budget.max_turns = 0,
            vec![Invalid("max_turns")],
        ),
        row("turns 1", developer, |e| e.budget.max_turns = 1, ok.clone()),
        row(
            "turns 200",
            developer,
            |e| e.budget.max_turns = 200,
            ok.clone(),
        ),
        row(
            "turns 201",
            developer,
            |e| e.budget.max_turns = 201,
            vec![Invalid("max_turns")],
        ),
        row(
            "wall low",
            developer,
            |e| e.budget.max_wall_ms = 59_999,
            vec![Invalid("max_wall_ms")],
        ),
        row(
            "wall min",
            developer,
            |e| e.budget.max_wall_ms = 60_000,
            ok.clone(),
        ),
        row(
            "wall max",
            developer,
            |e| e.budget.max_wall_ms = 7_200_000,
            ok.clone(),
        ),
        row(
            "wall high",
            developer,
            |e| e.budget.max_wall_ms = 7_200_001,
            vec![Invalid("max_wall_ms")],
        ),
        row(
            "model empty",
            developer,
            |e| e.model.clear(),
            vec![Invalid("model")],
        ),
        row(
            "model 100",
            developer,
            |e| e.model = "m".repeat(100),
            ok.clone(),
        ),
        row(
            "model 101",
            developer,
            |e| e.model = "m".repeat(101),
            vec![Invalid("model")],
        ),
        row(
            "model dash",
            developer,
            |e| e.model = "-x".into(),
            vec![Invalid("model")],
        ),
        row("no agents", developer, |e| e.agents_md = None, ok.clone()),
        row(
            "agents sha",
            developer,
            |e| {
                e.agents_md = Some(AgentsMd {
                    blob_sha: "b".repeat(39),
                    content: "x".into(),
                });
            },
            vec![Invalid("agents_md")],
        ),
        row(
            "agents size",
            developer,
            |e| {
                e.agents_md = Some(AgentsMd {
                    blob_sha: "b".repeat(40),
                    content: "x".repeat(200_001),
                });
            },
            vec![Invalid("agents_md")],
        ),
        row(
            "no tools",
            developer,
            |e| e.permitted_tools.clear(),
            vec![MissingField("permitted_tools")],
        ),
        row(
            "repeated tool",
            developer,
            |e| e.permitted_tools = vec![ToolName::Read, ToolName::Read],
            vec![Invalid("permitted_tools")],
        ),
        row(
            "analyst edit",
            developer,
            |e| {
                e.role = Role::Analyst;
                e.permitted_tools = vec![ToolName::Edit];
            },
            vec![Invalid("permitted_tools")],
        ),
        row(
            "explorer test",
            developer,
            |e| {
                e.role = Role::Explorer;
                e.permitted_tools = vec![ToolName::Test];
            },
            vec![Invalid("permitted_tools")],
        ),
        row(
            "test without commands",
            developer,
            |e| e.test_commands.clear(),
            vec![MissingField("test_commands")],
        ),
        row(
            "empty command",
            developer,
            |e| e.test_commands = vec![String::new()],
            vec![Invalid("test_commands")],
        ),
        row(
            "command 500",
            developer,
            |e| e.test_commands = vec!["c".repeat(500)],
            ok.clone(),
        ),
        row(
            "command 501",
            developer,
            |e| e.test_commands = vec!["c".repeat(501)],
            vec![Invalid("test_commands")],
        ),
        row(
            "star",
            developer,
            |e| e.test_commands = vec!["cargo *".into()],
            vec![Invalid("test_commands")],
        ),
        row(
            "open paren",
            developer,
            |e| e.test_commands = vec!["a (b".into()],
            vec![Invalid("test_commands")],
        ),
        row(
            "close paren",
            developer,
            |e| e.test_commands = vec!["a b)".into()],
            vec![Invalid("test_commands")],
        ),
        row(
            "line feed",
            developer,
            |e| e.test_commands = vec!["a\nb".into()],
            vec![Invalid("test_commands")],
        ),
        row(
            "carriage return",
            developer,
            |e| e.test_commands = vec!["a\rb".into()],
            vec![Invalid("test_commands")],
        ),
        row(
            "20 commands",
            developer,
            |e| e.test_commands = vec!["t".into(); 20],
            ok.clone(),
        ),
        row(
            "21 commands",
            developer,
            |e| e.test_commands = vec!["t".into(); 21],
            vec![Invalid("test_commands")],
        ),
        row(
            "developer without bundle",
            developer,
            |e| e.workspace_bundle = None,
            vec![MissingField("workspace_bundle")],
        ),
        row(
            "qa without bundle",
            developer,
            |e| {
                e.role = Role::Qa;
                e.workspace_bundle = None;
            },
            vec![MissingField("workspace_bundle")],
        ),
        row(
            "agent output schema",
            developer,
            |e| e.output_schema = Some(json!({"type":"object"})),
            vec![Invalid("output_schema")],
        ),
        row(
            "developer without brief",
            developer,
            |e| e.brief_id = None,
            vec![MissingField("brief_id")],
        ),
        row(
            "developer without pack",
            developer,
            |e| e.context_pack_id = None,
            vec![MissingField("context_pack_id")],
        ),
        row(
            "oracle without brief",
            developer,
            |e| {
                e.role = Role::Oracle;
                e.permitted_tools = vec![ToolName::Read];
                e.brief_id = None;
            },
            vec![MissingField("brief_id")],
        ),
        row(
            "explorer needs neither",
            developer,
            |e| {
                e.role = Role::Explorer;
                e.permitted_tools = vec![ToolName::Read, ToolName::Search];
                e.brief_id = None;
                e.context_pack_id = None;
                e.workspace_bundle = None;
            },
            ok.clone(),
        ),
        row(
            "two broken rules",
            developer,
            |e| {
                e.model.clear();
                e.deadline = now();
            },
            vec![Invalid("model"), Invalid("deadline")],
        ),
        row(
            "llm tool",
            llm,
            |e| e.permitted_tools = vec![ToolName::Read],
            vec![Invalid("permitted_tools")],
        ),
        row(
            "llm bundle",
            llm,
            |e| e.workspace_bundle = developer().workspace_bundle,
            vec![Invalid("workspace_bundle")],
        ),
        row(
            "llm without schema",
            llm,
            |e| e.output_schema = None,
            vec![MissingField("output_schema")],
        ),
        row(
            "llm scalar schema",
            llm,
            |e| e.output_schema = Some(json!(5)),
            vec![Invalid("output_schema")],
        ),
        row(
            "llm broken schema",
            llm,
            |e| e.output_schema = Some(json!({"type": 12})),
            vec![Invalid("output_schema")],
        ),
    ];
    for (label, base, change, expected) in rows {
        let mut env = base();
        change(&mut env);
        let actual = validate_envelope(&env, now()).err().unwrap_or_default();
        assert_eq!(sorted(&actual), sorted(&expected), "row {label}");
    }
}

/// Every object of a fixture that the schema and serde must treat as closed.
const CLOSED: [&str; 5] = ["", "/budget", "/profile", "/agents_md", "/workspace_bundle"];

#[test]
fn envelope_schema_matches_rust_type() {
    let validator = jsonschema::validator_for(&schema("task_envelope.v1.json"))
        .expect("the envelope schema compiles");
    for name in ["agent_developer.json", "llm.json"] {
        let raw = fixture(name);
        assert!(validator.is_valid(&raw), "{name} matches the schema");
        let env = envelope(name);
        assert_eq!(
            serde_json::to_value(&env).expect("serialize"),
            raw,
            "{name} round-trips"
        );
        let digest: [u8; 32] = Sha256::digest(serde_json::to_vec(&env).expect("bytes")).into();
        assert_eq!(envelope_sha256(&env), digest, "{name} envelope digest");

        for pointer in CLOSED {
            let Some(object) = raw.pointer(pointer).and_then(Value::as_object) else {
                continue;
            };
            for key in object.keys() {
                let mut missing = raw.clone();
                missing
                    .pointer_mut(pointer)
                    .and_then(Value::as_object_mut)
                    .expect("object")
                    .remove(key);
                assert!(
                    !validator.is_valid(&missing),
                    "{name}: {pointer}/{key} is required"
                );
            }
            let mut unknown = raw.clone();
            unknown
                .pointer_mut(pointer)
                .and_then(Value::as_object_mut)
                .expect("object")
                .insert("surprise".into(), json!(1));
            assert!(
                !validator.is_valid(&unknown),
                "{name}: unknown field at {pointer:?}"
            );
            // `ArtifactRef` is an existing type and is closed by the schema only.
            if pointer != "/workspace_bundle" {
                assert!(
                    serde_json::from_value::<TaskEnvelope>(unknown).is_err(),
                    "{name}: serde rejects an unknown field at {pointer:?}"
                );
            }
        }
    }
    let env = developer();
    assert_eq!(env.client, ClientKind::ClaudeCode);
    assert_eq!(env.mode, StepMode::Agent);
    assert_eq!(env.effort, Some(Effort::Medium));
    assert_eq!(
        env.permitted_tools,
        [ToolName::Read, ToolName::Edit, ToolName::Test]
    );
}

fn body() -> Value {
    json!({
        "schema_version": 1,
        "status": "succeeded",
        "summary": "Done.",
        "files": [{"name": "report.md", "path": "out/report.md", "media_type": "text/markdown"}],
        "findings": [{"kind": "k", "severity": "warning", "summary": "s", "detail": {}}]
    })
}

fn with(change: impl FnOnce(&mut Value)) -> String {
    let mut value = body();
    change(&mut value);
    value.to_string()
}

#[test]
fn result_parsing_table() {
    let env = developer();
    let fenced = format!("  \n```json\n{}\n```\n ", body());
    for message in [fenced, body().to_string()] {
        let parsed = parse_result(&env, &message).expect("a valid result parses");
        assert_eq!(parsed.status, ResultStatus::Succeeded);
        assert_eq!(parsed.summary, "Done.");
        let mut expected = body();
        expected["findings"][0]["responsible"] = Value::Null;
        expected["data"] = Value::Null;
        assert_eq!(serde_json::to_value(&parsed).expect("serialize"), expected);
    }
    let rejected = [
        ("unknown field", with(|v| v["extra"] = json!(1))),
        (
            "missing status",
            with(|v| {
                v.as_object_mut().expect("object").remove("status");
            }),
        ),
        ("schema version", with(|v| v["schema_version"] = json!(2))),
        (
            "absolute path",
            with(|v| v["files"][0]["path"] = json!("/etc/passwd")),
        ),
        (
            "parent path",
            with(|v| v["files"][0]["path"] = json!("../secret")),
        ),
        (
            "nested parent path",
            with(|v| v["files"][0]["path"] = json!("a/../b")),
        ),
        (
            "51 files",
            with(|v| {
                let file = v["files"][0].clone();
                v["files"] = Value::Array(vec![file; 51]);
            }),
        ),
        ("empty summary", with(|v| v["summary"] = json!(""))),
        ("no JSON", "I finished the task.".to_owned()),
    ];
    for (label, message) in rejected {
        assert!(parse_result(&env, &message).is_err(), "row {label}");
    }

    let llm = llm();
    let data = json!({"verdict": "pass", "reason": "ok"});
    let parsed = parse_result(&llm, &data.to_string()).expect("an llm reply parses");
    assert_eq!(parsed.data, Some(data));
    assert_eq!(parsed.status, ResultStatus::Succeeded);
    assert_eq!(parsed.summary, "llm step");
    assert!(parsed.files.is_empty() && parsed.findings.is_empty());
    assert!(parse_result(&llm, r#"{"verdict":"maybe"}"#).is_err());
}

#[test]
fn result_limits_table() {
    let env = developer();
    let files = |n: usize| {
        with(|v| {
            let file = v["files"][0].clone();
            v["files"] = Value::Array(vec![file; n]);
        })
    };
    let findings = |n: usize| {
        with(|v| {
            let finding = v["findings"][0].clone();
            v["findings"] = Value::Array(vec![finding; n]);
        })
    };
    let finding_summary = |n: usize| with(|v| v["findings"][0]["summary"] = json!("s".repeat(n)));
    let summary = |n: usize| with(|v| v["summary"] = json!("s".repeat(n)));
    for (label, message, accepted) in [
        ("50 files", files(50), true),
        ("51 files", files(51), false),
        ("50 findings", findings(50), true),
        ("51 findings", findings(51), false),
        ("finding summary 500", finding_summary(500), true),
        ("finding summary 501", finding_summary(501), false),
        ("summary 2000", summary(2000), true),
        ("summary 2001", summary(2001), false),
        (
            "file name with slash",
            with(|v| v["files"][0]["name"] = json!("a/b")),
            false,
        ),
        (
            "media type case",
            with(|v| v["files"][0]["media_type"] = json!("Text/plain")),
            false,
        ),
    ] {
        assert_eq!(
            parse_result(&env, &message).is_ok(),
            accepted,
            "row {label}"
        );
    }
}

#[test]
fn output_error_is_at_most_300_characters() {
    let message = with(|v| v[&"f".repeat(1000)] = json!(1));
    let OutputError(text) =
        parse_result(&developer(), &message).expect_err("an unknown field is rejected");
    assert!(
        text.chars().count() <= 300,
        "{} characters",
        text.chars().count()
    );
}

#[test]
fn failure_class_mapping() {
    use AdapterFailure as F;
    for (failure, class, label) in [
        (
            F::Configuration(ConfigProblem::SchemaVersion(2)),
            FailureClass::Permanent,
            "configuration",
        ),
        (
            F::Execution("x".into()),
            FailureClass::Transient,
            "execution",
        ),
        (
            F::InvalidOutput("x".into()),
            FailureClass::Permanent,
            "invalid_output",
        ),
        (F::AuthExpired, FailureClass::AuthExpired, "auth_expired"),
        (
            F::QuotaExhausted { reset_at: None },
            FailureClass::QuotaExhausted,
            "quota_exhausted",
        ),
        (F::Timeout, FailureClass::Transient, "timeout"),
        (F::TurnLimit, FailureClass::Permanent, "turn_limit"),
    ] {
        assert_eq!(failure.failure_class(), class, "{label}");
        assert_eq!(failure.label(), label);
    }
}

#[test]
fn prompt_carries_agents_md_and_result_format() {
    let check = |env: &TaskEnvelope, expected_schema: Value| {
        let prompt = compose_prompt(env);
        let preamble = match &env.agents_md {
            Some(agents) => format!("{}\n\n{SENTENCE}\n", agents.content),
            None => format!("{SENTENCE}\n"),
        };
        let rest = prompt
            .system
            .strip_prefix(&preamble)
            .unwrap_or_else(|| panic!("unexpected system prompt start: {:?}", prompt.system));
        assert_eq!(
            serde_json::from_str::<Value>(rest).expect("the schema follows the sentence"),
            expected_schema
        );
        assert_eq!(prompt.user, env.instructions);
        let mut bytes = prompt.system.clone().into_bytes();
        bytes.push(0);
        bytes.extend_from_slice(prompt.user.as_bytes());
        let digest: [u8; 32] = Sha256::digest(&bytes).into();
        assert_eq!(instructions_sha256(&prompt), digest);
    };
    let env = developer();
    check(&env, schema("agent_result.v1.json"));
    let mut without = developer();
    without.agents_md = None;
    check(&without, schema("agent_result.v1.json"));
    let llm = llm();
    check(&llm, llm.output_schema.clone().expect("llm schema"));
}

fn profile() -> NewProfile {
    NewProfile {
        project_id: ProjectId(uuid::Uuid::now_v7()),
        role: Role::Developer,
        profile_key: "developer_default".into(),
        client: ClientKind::ClaudeCode,
        model: "claude-sonnet-5".into(),
        effort: Some(Effort::Medium),
        instructions: "Work carefully.".into(),
        tools: vec![ToolName::Read, ToolName::Edit, ToolName::Test],
        budget: ProfileBudget {
            max_turns: 30,
            max_tokens: None,
            max_wall_ms: 600_000,
            max_run_tokens: None,
        },
        failover: FailoverPolicy::default(),
    }
}

#[test]
fn profile_validation_table() {
    use ProfileProblem::{
        InvalidBudget, InvalidInstructions, InvalidKey, InvalidModel, InvalidTools,
    };
    let failover = FailoverPolicy::default();
    assert!(!failover.allow_account_failover && !failover.allow_runtime_failover);

    let check =
        |label: &str, change: &dyn Fn(&mut NewProfile), expected: Option<ProfileProblem>| {
            let mut new = profile();
            change(&mut new);
            let actual = validate_profile(&new).err().unwrap_or_default();
            match expected {
                None => assert!(actual.is_empty(), "row {label}: {actual:?}"),
                Some(InvalidBudget(_)) => assert!(
                    matches!(actual.as_slice(), [InvalidBudget(_)]),
                    "row {label}: {actual:?}"
                ),
                Some(problem) => assert_eq!(actual, vec![problem], "row {label}"),
            }
        };
    let budget = || Some(InvalidBudget(""));
    check("valid", &|_| {}, None);
    check("key 63", &|p| p.profile_key = "a".repeat(63), None);
    check(
        "key 64",
        &|p| p.profile_key = "a".repeat(64),
        Some(InvalidKey),
    );
    check(
        "key digit first",
        &|p| p.profile_key = "1a".into(),
        Some(InvalidKey),
    );
    check(
        "key upper",
        &|p| p.profile_key = "Dev".into(),
        Some(InvalidKey),
    );
    check("key empty", &|p| p.profile_key.clear(), Some(InvalidKey));
    check("model empty", &|p| p.model.clear(), Some(InvalidModel));
    check("model dash", &|p| p.model = "-m".into(), Some(InvalidModel));
    check(
        "model 101",
        &|p| p.model = "m".repeat(101),
        Some(InvalidModel),
    );
    check(
        "instructions empty",
        &|p| p.instructions.clear(),
        Some(InvalidInstructions),
    );
    check(
        "instructions cap",
        &|p| p.instructions = "é".repeat(32_768),
        None,
    );
    check(
        "instructions over",
        &|p| p.instructions = "x".repeat(32_769),
        Some(InvalidInstructions),
    );
    check("turns 0", &|p| p.budget.max_turns = 0, budget());
    check("turns 201", &|p| p.budget.max_turns = 201, budget());
    check("wall low", &|p| p.budget.max_wall_ms = 59_999, budget());
    check("wall high", &|p| p.budget.max_wall_ms = 7_200_001, budget());
    check("tokens 0", &|p| p.budget.max_tokens = Some(0), budget());
    check("tokens 1", &|p| p.budget.max_tokens = Some(1), None);
    check(
        "run tokens 0",
        &|p| p.budget.max_run_tokens = Some(0),
        budget(),
    );
    check(
        "repeated tool",
        &|p| p.tools = vec![ToolName::Read, ToolName::Read],
        Some(InvalidTools),
    );
    check(
        "analyst edit",
        &|p| {
            p.role = Role::Analyst;
            p.tools = vec![ToolName::Edit];
        },
        Some(InvalidTools),
    );
    check(
        "oracle test",
        &|p| {
            p.role = Role::Oracle;
            p.tools = vec![ToolName::Test];
        },
        Some(InvalidTools),
    );
    check("qa test", &|p| p.role = Role::Qa, None);
    check("llm profile", &|p| p.tools.clear(), None);
}
