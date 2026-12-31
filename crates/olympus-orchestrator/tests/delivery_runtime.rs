//! Process-level acceptance checks for the delivery dispatch gate (T14).

// reason: test code spawns the product processes and reads their environment and the clock
#![allow(clippy::disallowed_methods)]

use olympus_testkit::binaries;
use std::process::Command;

fn assert_gate(binary: &std::path::Path, expected: &str) {
    let output = Command::new(binary)
        .arg("--check-delivery-gate")
        .env_clear()
        .env("OLYMPUS_ENV", "production")
        .env("OLYMPUS_ORCH_TICK_MS", "invalid")
        .env("OLYMPUS_FIXTURE_KUBE_URL", "http://127.0.0.1:1")
        .env(
            "OLYMPUS_FIXTURE_KUBE_TOKEN_FILE",
            "/nonexistent/fixture-token",
        )
        .output()
        .expect("diagnostic executable must start");
    assert!(
        output.status.success(),
        "diagnostic must exit 0: {output:?}"
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("{{\"event\":\"delivery_gate\",\"mode\":\"{expected}\"}}\n")
    );
    assert!(
        output.stderr.is_empty(),
        "diagnostic must not emit stderr: {output:?}"
    );
}

#[test]
fn production_gate_diagnostic_is_offline() {
    assert_gate(&binaries::production_orchestrator(), "production");
}

#[test]
fn separate_artifacts_report_their_delivery_gate() {
    let production = binaries::production_orchestrator();
    let fixture = binaries::fixture_orchestrator();
    assert_ne!(
        std::fs::canonicalize(&production).expect("fixture"),
        std::fs::canonicalize(&fixture).expect("fixture"),
        "production and fixture artifacts must differ"
    );
    assert_gate(&production, "production");
    assert_gate(&fixture, "fixture_only");
}

#[allow(dead_code)]
#[path = "delivery_runtime/process.rs"]
mod process;

#[path = "delivery_runtime/player.rs"]
mod player;

#[tokio::test]
async fn process_fixture_uses_isolated_synthetic_resources() {
    let fixture = process::Fixture::start().await;
    assert!(fixture.cluster.base_url().starts_with("http://127.0.0.1:"));
    assert!(fixture.github.api_url().starts_with("http://127.0.0.1:"));
    assert_eq!(
        std::fs::read_to_string(&fixture.token_file).expect("fixture"),
        "olympus-fixture-kube-token"
    );
    assert!(fixture.cluster.calls().is_empty());
    let paths = ["artifacts", "mirrors", "worktrees", "scratch"];
    for path in paths {
        assert!(fixture.dirs.path().join(path).is_dir());
    }
}

#[tokio::test]
async fn process_fixture_configures_delivery_through_admin() {
    let fixture = process::Fixture::start().await;
    let project = fixture.configure_delivery();
    assert!(uuid::Uuid::parse_str(&project).is_ok());
}

#[tokio::test]
async fn process_fixture_creates_task_over_authenticated_http() {
    let fixture = process::Fixture::start().await;
    let project = fixture.admin(&[
        "register-project",
        "--slug",
        "constant-learning",
        "--name",
        "Constant Learning",
    ])["project_id"]
        .as_str()
        .expect("fixture")
        .to_owned();
    let api = fixture.start_api().await;
    let (status, body) = api
        .request(
            "POST",
            &format!("/api/v1/projects/{project}/tasks"),
            &serde_json::json!({"title":"Synthetic delivery task"}),
        )
        .await;
    assert_eq!(status, 201, "{body}");
    assert_eq!(body["task"]["title"], "Synthetic delivery task");
}

/// The feature-free process connects to the cluster in-cluster only, so it cannot reach the fake
/// cluster. Its part here is that it refuses no agent step for credential isolation. The Job is
/// then dispatched in this process with the production ledger, runner and cluster client.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn production_dispatch_renders_only_isolated_jobs() {
    production_process_refuses_no_agent_step().await;
    production_parts_create_the_isolated_layout_only().await;
}

async fn production_process_refuses_no_agent_step() {
    use std::time::Duration;

    let fixture = process::Fixture::start().await;
    let run = prepare_fixture_run(
        &fixture,
        &binaries::fixture_orchestrator(),
        "olympus-fixture-account",
    )
    .await;

    let mut command = fixture.orchestrator(&binaries::production_orchestrator());
    command
        .env_remove("OLYMPUS_GITHUB_API_URL")
        .env_remove("OLYMPUS_GITHUB_GIT_URL");
    let mut worker = process::Process(command.spawn().expect("start production orchestrator"));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    // The blocker is committed before the step ends, so an ended step shows whether there is one.
    loop {
        let ended: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM olympus.step WHERE run_id=$1 AND node_kind='agent' \
             AND status::text NOT IN ('pending', 'ready', 'claimed')",
        )
        .bind(run)
        .fetch_one(&fixture.db.admin)
        .await
        .expect("read the steps");
        if ended > 0 {
            break;
        }
        assert!(
            worker.0.try_wait().expect("fixture").is_none(),
            "production orchestrator exited before it executed an agent step"
        );
        assert!(
            tokio::time::Instant::now() < deadline,
            "no agent step was executed"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let refused: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM olympus.execution_history \
         WHERE run_id=$1 AND cause='credential_isolation_required'",
    )
    .bind(run)
    .fetch_one(&fixture.db.admin)
    .await
    .expect("read durable gate evidence");
    assert_eq!(
        refused, 0,
        "production must not refuse an agent step with credential_isolation_required"
    );
}

/// The names of the volumes that a container mounts.
fn mounts(container: &serde_json::Value) -> Vec<&str> {
    let mut names: Vec<&str> = container["volumeMounts"]
        .as_array()
        .expect("mounts")
        .iter()
        .map(|mount| mount["name"].as_str().expect("a volume name"))
        .collect();
    names.sort_unstable();
    names
}

async fn production_parts_create_the_isolated_layout_only() {
    use olympus_app::agent_jobs::{
        JobRunner,
        ports::{JobAdmin, JobRequest, NewGrant},
    };
    use olympus_domain::{agent_token::AgentTokenKey, domain::actor::Actor, workflow::roles::Role};
    use olympus_integrations::kubernetes::{AgentJobSettings, ClusterConnection, KubeJobCluster};
    use std::{sync::Arc, time::Duration};

    const NAMESPACE: &str = "olympus-agents";
    let fixture = process::Fixture::start().await;
    let db = &fixture.db;
    let claim = claimed_step(db).await;
    let clock = Arc::new(olympus_platform::clock::SystemClock);
    let actor = Actor::System;
    let admin = olympus_postgres::agent_jobs::PgJobAdmin::new(db.app.clone(), clock.clone());
    let grant = admin
        .issue_grant(
            &actor,
            NewGrant {
                project_id: claim.project_id,
                namespace: NAMESPACE.to_owned(),
                roles: vec![Role::Developer],
                expires_at: chrono::Utc::now() + chrono::TimeDelta::hours(1),
            },
        )
        .await
        .expect("issue a grant");
    admin
        .publish_allowlist(
            &actor,
            claim.project_id,
            Role::Developer,
            vec!["api.anthropic.com".to_owned()],
        )
        .await
        .expect("publish an allowlist");
    sqlx::query(
        "INSERT INTO olympus.provider_account (id, project_id, name, client, billing_mode, \
         concurrency_limit, secret_ref, created_at, updated_at) \
         VALUES ($1, $2, 'main', 'claude_code', 'subscription', 1, 'olympus-provider-main', \
         now(), now())",
    )
    .bind(uuid::Uuid::now_v7())
    .bind(claim.project_id.as_uuid())
    .execute(&db.admin)
    .await
    .expect("insert an account");

    let settings = AgentJobSettings {
        namespace: NAMESPACE.to_owned(),
        image: format!("fixture/agent@sha256:{}", "a".repeat(64)),
        job_ttl_seconds: 3_600,
        api_url: "http://olympus-api.olympus.svc.cluster.local:8081".to_owned(),
        api_ip: "10.43.0.50".parse().expect("IPv4"),
        proxy_ip: "10.43.0.51".parse().expect("IPv4"),
        proxy_port: 3_128,
    };
    // The constructor of the production build. Only the address is the fake cluster's.
    let connection = ClusterConnection {
        base_url: fixture.cluster.base_url().to_owned(),
        token_file: fixture.token_file.clone(),
        ca_file: None,
    };
    let cluster =
        Arc::new(KubeJobCluster::new(connection, settings).expect("a production cluster client"));
    let ledger = Arc::new(olympus_postgres::agent_jobs::PgJobLedger::new(
        db.app.clone(),
        clock.clone(),
    ));
    let key = AgentTokenKey::from_base64("KioqKioqKioqKioqKioqKioqKioqKioqKioqKioqKio=")
        .expect("a synthetic key");
    let runner = JobRunner::new(ledger, cluster, clock, key, actor);
    let envelope = developer_envelope(&claim);
    let request = JobRequest {
        claim: &claim,
        grant_id: grant,
        envelope: &envelope,
    };

    let created = async {
        while fixture.cluster.secrets().is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::select! {
        end = runner.run(&request) => panic!("the run ended before its Job was created: {end:?}"),
        created = tokio::time::timeout(Duration::from_secs(30), created) => {
            created.expect("production dispatch creates the Job and its Secret");
        }
    }

    let jobs = fixture.cluster.jobs();
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    let pod = &jobs[0]["spec"]["template"]["spec"];
    let init = pod["initContainers"].as_array().expect("init containers");
    let main = pod["containers"].as_array().expect("containers");
    let commands: Vec<(&str, &str)> = init
        .iter()
        .chain(main)
        .map(|container| {
            (
                container["name"].as_str().expect("a name"),
                container["args"][0].as_str().expect("a command"),
            )
        })
        .collect();
    // The main `agent` container only publishes: no layout runs the CLI in one `agent` container.
    assert_eq!(
        commands,
        [
            ("prepare", "prepare"),
            ("sandbox", "sandbox"),
            ("cli", "session"),
            ("agent", "publish"),
        ]
    );
    assert_eq!((init.len(), main.len()), (3, 1));
    let (sandbox, cli) = (&init[1], &init[2]);
    // The sandbox runs the agent's commands: it gets no volume that holds a secret, and no
    // variable from one.
    assert_eq!(
        mounts(sandbox),
        ["exchange", "sandbox-home", "sandbox-tmp", "workspace"]
    );
    assert!(sandbox.get("envFrom").is_none());
    for variable in sandbox["env"].as_array().expect("env") {
        assert!(variable.get("valueFrom").is_none(), "{variable}");
    }
    let volumes = pod["volumes"].as_array().expect("volumes");
    for name in mounts(sandbox) {
        let volume = volumes
            .iter()
            .find(|volume| volume["name"] == name)
            .expect("a declared volume");
        assert!(volume.get("emptyDir").is_some(), "{volume}");
    }
    // The credential container mounts no workspace, and no other container has the credential.
    assert!(!mounts(cli).contains(&"workspace"), "{cli}");
    let holders: Vec<&str> = init
        .iter()
        .chain(main)
        .filter(|container| mounts(container).contains(&"credentials"))
        .map(|container| container["name"].as_str().expect("a name"))
        .collect();
    assert_eq!(holders, ["cli"]);
}

/// Set up the task through admin and HTTP, then fetch the repository before the run starts.
async fn prepare_fixture_run(
    fixture: &process::Fixture,
    binary: &std::path::Path,
    secret_ref: &str,
) -> uuid::Uuid {
    use std::time::Duration;
    let project = fixture.configure_delivery_with_secret(secret_ref);
    let api = fixture.start_api().await;
    let (status, task) = api
        .request(
            "POST",
            &format!("/api/v1/projects/{project}/tasks"),
            &serde_json::json!({"title":"Synthetic delivery task"}),
        )
        .await;
    assert_eq!(status, 201, "{task}");
    let task_id = task["task"]["id"].as_str().expect("task id");
    let mut fetcher = process::Process(
        fixture
            .orchestrator(binary)
            .spawn()
            .expect("start fixture fetcher"),
    );
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    let revision = loop {
        let (status, body) = api
            .request(
                "GET",
                &format!("/api/v1/projects/{project}/source-revision"),
                &serde_json::Value::Null,
            )
            .await;
        if status == 200 {
            break body["source_revision"]
                .as_str()
                .expect("source revision")
                .to_owned();
        }
        assert!(
            fetcher.0.try_wait().expect("fixture").is_none(),
            "fixture fetcher exited: {body}"
        );
        assert!(
            tokio::time::Instant::now() < deadline,
            "mirror was not fetched: {status} {body}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    drop(fetcher);
    let input = serde_json::json!({"task_id":task_id, "expected_task_revision":1, "source_revision":revision,
        "role_policy":{"schema_version":1,"roles":{}}, "budget":{"schema_version":1,"max_wall_clock_ms":7200000,"max_attempts_per_step":3,"max_cost_usd_micros":null},
        "route":{"schema_version":1,"kind":"production_only","targets":["production"]}});
    let (status, body) = api
        .request("POST", &format!("/api/v1/projects/{project}/runs"), &input)
        .await;
    assert_eq!(status, 201, "{body}");
    body["run"]["id"]
        .as_str()
        .expect("run id")
        .parse()
        .expect("fixture")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fixture_dispatch_is_loopback_only() {
    use olympus_testkit::fake_cluster::Handshake;
    use std::time::Duration;
    let binary = binaries::fixture_orchestrator();

    for case in [
        "valid",
        "production",
        "non_loopback",
        "wrong_token",
        "wrong_handshake",
        "missing_handshake",
        "redirect",
        "non_fixture_secret",
        "later_redirect",
    ] {
        let fixture = process::Fixture::start().await;
        let secret_ref = if case == "non_fixture_secret" {
            "olympus-provider-fixture"
        } else {
            "olympus-fixture-account"
        };
        let run = prepare_fixture_run(&fixture, &binary, secret_ref).await;
        fixture.cluster.clear_calls();
        match case {
            "wrong_token" => std::fs::write(&fixture.token_file, "wrong-token").expect("fixture"),
            "wrong_handshake" => fixture.cluster.set_handshake(Handshake::WrongBody),
            "missing_handshake" => fixture.cluster.set_handshake(Handshake::Missing),
            "later_redirect" => fixture.cluster.redirect(
                "POST",
                "/secrets",
                &format!("{}/redirected", fixture.cluster.base_url()),
            ),
            "redirect" => fixture.cluster.set_handshake(Handshake::Redirect(format!(
                "{}/redirected",
                fixture.cluster.base_url()
            ))),
            _ => {}
        }
        let mut command = fixture.orchestrator(&binary);
        if case == "production" {
            command.env("OLYMPUS_ENV", "production");
        }
        if case == "non_loopback" {
            command.env("OLYMPUS_FIXTURE_KUBE_URL", "http://192.0.2.1:8080");
        }
        let mut worker = process::Process(command.spawn().expect("start fixture orchestrator"));
        let deadline = tokio::time::Instant::now()
            + Duration::from_secs(if case == "valid" { 60 } else { 10 });
        loop {
            let calls = fixture.cluster.calls();
            let creates = calls
                .iter()
                .filter(|call| call.method == "POST" && call.path.ends_with("/jobs"))
                .count();
            if case == "valid" && creates > 0 {
                let handshake = calls
                    .iter()
                    .position(|call| {
                        call.method == "GET"
                            && call.path == "/olympus-fixture-cluster"
                            && call.status == 200
                    })
                    .expect("valid handshake before Job");
                let job = calls
                    .iter()
                    .position(|call| call.method == "POST" && call.path.ends_with("/jobs"))
                    .expect("fixture");
                assert!(handshake < job);
                break;
            }
            if case != "valid" {
                if case != "later_redirect" {
                    assert_eq!(creates, 0, "{case}: no Job may be created");
                }
                let jobs: i64 =
                    sqlx::query_scalar("SELECT count(*) FROM olympus.agent_job WHERE run_id=$1")
                        .bind(run)
                        .fetch_one(&fixture.db.admin)
                        .await
                        .expect("fixture");
                if matches!(case, "production" | "non_loopback" | "wrong_token") {
                    assert_eq!(jobs, 0, "{case}: reject before reservation");
                }
                if worker.0.try_wait().expect("fixture").is_some()
                    || tokio::time::Instant::now() >= deadline
                {
                    break;
                }
            } else {
                assert!(
                    worker.0.try_wait().expect("fixture").is_none(),
                    "valid fixture process exited"
                );
                assert!(
                    tokio::time::Instant::now() < deadline,
                    "valid fixture did not create a Job"
                );
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let calls = fixture.cluster.calls();
        if matches!(case, "production" | "non_loopback" | "wrong_token") {
            assert!(
                calls.is_empty(),
                "{case} must reject before any cluster connection: {calls:?}"
            );
        }
        if matches!(case, "wrong_handshake" | "missing_handshake" | "redirect") {
            assert!(
                calls
                    .iter()
                    .any(|call| call.method == "GET" && call.path == "/olympus-fixture-cluster"),
                "{case}: handshake must actually be attempted: {calls:?}"
            );
        }
        if case == "non_fixture_secret" {
            let events: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.execution_history WHERE run_id=$1 AND event_name = 'workflow.step.claimed'")
                .bind(run).fetch_one(&fixture.db.admin).await.expect("read dispatch history");
            assert!(events > 0, "non-fixture Secret case must reach the run");
        }
        if case == "later_redirect" {
            let job = calls
                .iter()
                .position(|call| {
                    call.method == "POST" && call.path.ends_with("/jobs") && call.status == 201
                })
                .expect("one initial Job must be created before its Secret");
            let redirect = calls
                .iter()
                .position(|call| {
                    call.method == "POST" && call.path.ends_with("/secrets") && call.status == 302
                })
                .expect("the Secret request must actually receive a redirect");
            assert!(job < redirect, "the Job owns the attempt Secret");
            assert_eq!(
                calls
                    .iter()
                    .filter(|call| call.method == "POST"
                        && call.path.ends_with("/jobs")
                        && call.status == 201)
                    .count(),
                1,
                "the redirected response must not create another Job: {calls:?}"
            );
            assert!(
                fixture.cluster.jobs().len() <= 1,
                "only the original Job may remain; rejection may clean it up"
            );
        }
        if matches!(case, "redirect" | "later_redirect") {
            assert!(
                calls.iter().all(|call| call.path != "/redirected"),
                "redirect must not be followed"
            );
        }
    }
}

/// What the candidate build workflow reports. The real workflow posts it with a GitHub OIDC
/// token; this fixture has no OIDC issuer, so the record is written through the evidence port.
async fn record_build(fixture: &process::Fixture, run: uuid::Uuid, source_sha: &str) {
    use olympus_app::release::{NewEvidence, ProducerIdentity, ReleaseEvidence};
    use olympus_domain::release::EvidenceKind;

    let project: uuid::Uuid =
        sqlx::query_scalar("SELECT project_id FROM olympus.run WHERE id = $1")
            .bind(run)
            .fetch_one(&fixture.db.admin)
            .await
            .expect("read the run");
    let evidence = NewEvidence {
        project: olympus_domain::ids::ProjectId(project),
        run: olympus_domain::ids::RunId(run),
        target: process::TARGET.to_owned(),
        kind: EvidenceKind::Build,
        source_sha: source_sha.to_owned(),
        image_digest: format!("sha256:{}", "1".repeat(64)),
        producer: ProducerIdentity {
            repository: process::REPOSITORY.to_owned(),
            workflow: process::BUILD_WORKFLOW.to_owned(),
            git_ref: "refs/heads/main".to_owned(),
            run_id: "42".to_owned(),
            run_attempt: 1,
        },
        result: serde_json::json!({"image": process::IMAGE_REPO}),
        observed_at: chrono::Utc::now(),
    };
    olympus_postgres::release::PgReleaseEvidence::new(
        fixture.db.app.clone(),
        std::sync::Arc::new(olympus_platform::clock::SystemClock),
    )
    .record_evidence(evidence)
    .await
    .expect("record the build evidence");
}

/// The DoD: one task, the real API and fixture orchestrator processes, the fake cluster and the
/// fake GitHub, up to the approval that waits for the owner.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fixture_process_reaches_approval() {
    use std::time::Duration;

    let binary = binaries::fixture_orchestrator();
    let fixture = process::Fixture::start().await;
    let project = fixture.configure_delivery();
    let api = fixture.start_api().await;
    let api_url = format!("http://{}", api.address);
    let (status, task) = api
        .request(
            "POST",
            &format!("/api/v1/projects/{project}/tasks"),
            &serde_json::json!({"title":"Synthetic delivery task"}),
        )
        .await;
    assert_eq!(status, 201, "{task}");
    let task_id = task["task"]["id"].as_str().expect("task id");
    let log = fixture.dirs.path().join("orchestrator.log");
    let file = std::fs::File::create(&log).expect("orchestrator log");
    let mut command = fixture.orchestrator(&binary);
    command
        .stdout(file.try_clone().expect("fixture"))
        .stderr(file);
    let mut worker = process::Process(command.spawn().expect("start fixture orchestrator"));

    let revision_path = format!("/api/v1/projects/{project}/source-revision");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    let revision = loop {
        let (status, body) = api
            .request("GET", &revision_path, &serde_json::Value::Null)
            .await;
        if status == 200 {
            break body["source_revision"].as_str().expect("sha").to_owned();
        }
        assert!(tokio::time::Instant::now() < deadline, "no mirror: {body}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    let input = serde_json::json!({"task_id":task_id, "expected_task_revision":1, "source_revision":revision,
        "role_policy":{"schema_version":1,"roles":{}}, "budget":{"schema_version":1,"max_wall_clock_ms":7200000,"max_attempts_per_step":3,"max_cost_usd_micros":null},
        "route":{"schema_version":1,"kind":"production_only","targets":["production"]}});
    let (status, body) = api
        .request("POST", &format!("/api/v1/projects/{project}/runs"), &input)
        .await;
    assert_eq!(status, 201, "{body}");
    let run: uuid::Uuid = body["run"]["id"]
        .as_str()
        .expect("run id")
        .parse()
        .expect("fixture");

    let mut jobs = player::Player::default();
    let repository = process::REPOSITORY;
    let mut concluded = std::collections::BTreeSet::new();
    let mut built = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(240);
    let view = loop {
        jobs.play(&fixture.cluster, &api_url).await;
        for dispatch in fixture.github.dispatches() {
            if concluded.insert(dispatch.run_id) {
                if dispatch.git_ref == "main" {
                    record_build(&fixture, run, &dispatch.inputs["source_sha"]).await;
                    built = true;
                }
                let green = [("completed", Some("success"))];
                fixture
                    .github
                    .set_check_runs(repository, &dispatch.head_sha, &green);
                fixture
                    .github
                    .complete_run(repository, dispatch.run_id, "success");
            }
        }
        // The candidate step looks for its build again a minute later. The build is recorded, so
        // the test does not sit through that minute.
        if built {
            sqlx::query(
                "UPDATE olympus.step SET available_at = now() WHERE run_id = $1 \
                 AND node_key = 'candidate' AND status = 'ready' AND available_at > now()",
            )
            .bind(run)
            .execute(&fixture.db.admin)
            .await
            .expect("bring the next look forward");
        }
        let (status, view) = api
            .request(
                "GET",
                &format!("/api/v1/projects/{project}/runs/{run}"),
                &serde_json::Value::Null,
            )
            .await;
        assert_eq!(status, 200, "{view}");
        let waiting: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM olympus.step s LEFT JOIN olympus.approval a ON a.step_id = s.id \
             WHERE s.run_id = $1 AND s.node_key = 'approval' \
             AND s.status::text IN ('waiting', 'waiting_approval') AND a.decision IS NULL",
        )
        .bind(run)
        .fetch_one(&fixture.db.admin)
        .await
        .expect("read the approval");
        if waiting == 1 {
            break view;
        }
        let steps: Vec<(String, String)> = sqlx::query_as(
            "SELECT node_key, status::text FROM olympus.step WHERE run_id = $1 ORDER BY node_key",
        )
        .bind(run)
        .fetch_all(&fixture.db.admin)
        .await
        .expect("read the steps");
        let why: Vec<(String, Option<String>)> = sqlx::query_as(
            "SELECT kind, detail::text FROM olympus.finding WHERE run_id = $1 LIMIT 6",
        )
        .bind(run)
        .fetch_all(&fixture.db.admin)
        .await
        .unwrap_or_default();
        assert!(
            view["run"]["status"] != "failed"
                && view["run"]["status"] != "blocked"
                && worker.0.try_wait().expect("fixture").is_none()
                && tokio::time::Instant::now() < deadline,
            "approval not reached; played {:?}; steps {steps:?}; history {why:?}; view {view}; log {}",
            jobs.played,
            std::fs::read_to_string(&log).unwrap_or_default()
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    println!("run view at approval: {view}");
    println!("jobs played: {:?}", jobs.played);
    for role in ["explorer", "analyst", "developer", "qa", "checks", "oracle"] {
        assert!(jobs.played.iter().any(|played| played == role), "{role}");
    }
    assert!(view.to_string().contains("approval"), "{view}");
    assert_eq!(
        fixture.github.dispatches().len(),
        2,
        "CI and the candidate build"
    );
    assert_eq!(fixture.github.pull_requests(repository).len(), 1);
    assert!(
        fixture
            .cluster
            .calls()
            .iter()
            .any(|call| call.method == "POST" && call.path.ends_with("/jobs")),
    );
}

/// A real claimed step of a synthetic project.
async fn claimed_step(db: &olympus_testkit::TestDb) -> olympus_app::execution::Claim {
    use olympus_app::execution::WorkQueue;

    let now = chrono::Utc::now();
    olympus_testkit::fixtures::insert_ready_steps(db, 1, now).await;
    olympus_postgres::PgExecution::new(
        db.app.clone(),
        std::sync::Arc::new(olympus_platform::clock::SystemClock),
    )
    .claim_next(
        "t14-test",
        &olympus_domain::storage::claims::ClaimConfig::default(),
    )
    .await
    .expect("claim")
    .expect("a ready step")
}

/// The CI write needs a grant, and there is none until the project protects a path.
#[tokio::test]
async fn protected_path_enables_ci() {
    use olympus_app::tools::{GrantError, ToolLedger};
    use olympus_domain::{domain::actor::Actor, tools::OperationRole};

    let db = olympus_testkit::TestDb::fresh().await;
    let claim = claimed_step(&db).await;
    let ledger = olympus_postgres::tools::PgToolLedger::new(
        db.app.clone(),
        std::sync::Arc::new(olympus_platform::clock::SystemClock),
    );
    let actor = Actor::System;
    let issue = || {
        ledger.issue_grant(
            &actor,
            &claim,
            OperationRole::Integration,
            process::REPOSITORY,
            chrono::TimeDelta::hours(1),
        )
    };
    let refused = issue().await;
    assert!(
        matches!(refused, Err(GrantError::NoProtectedPaths)),
        "{refused:?}"
    );
    ledger
        .protect_path(&actor, claim.project_id, "/tools/deployment/**")
        .await
        .expect("protect a path");
    let grant = issue().await.expect("a grant");
    assert_eq!(grant.role, OperationRole::Integration);
}

/// Answers only when `PgJobLedger` has no switch of its own that closes it, because an inherent
/// method wins over a trait method of the same name.
#[allow(dead_code)]
trait NoClosedSwitch: Sized {
    fn credential_closed(self) -> Open {
        Open
    }
}
struct Open;
impl NoClosedSwitch for olympus_postgres::agent_jobs::PgJobLedger {}

/// The production process cannot reach a cluster outside one, so a ledger that it closes would not
/// show in the process tests. Without the switch, no composition can close it.
#[tokio::test]
async fn production_ledger_has_no_closed_switch() {
    let db = olympus_testkit::TestDb::fresh().await;
    let ledger = olympus_postgres::agent_jobs::PgJobLedger::new(
        db.app.clone(),
        std::sync::Arc::new(olympus_platform::clock::SystemClock),
    );
    assert_eq!(
        std::any::type_name_of_val(&ledger.credential_closed()),
        std::any::type_name::<Open>(),
        "PgJobLedger can still be closed for credential isolation"
    );
}

/// The developer envelope fixture, moved to `claim`.
fn developer_envelope(
    claim: &olympus_app::execution::Claim,
) -> olympus_domain::agent_contract::TaskEnvelope {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/agent-clients/envelopes/agent_developer.json");
    let mut envelope: olympus_domain::agent_contract::TaskEnvelope =
        serde_json::from_slice(&std::fs::read(path).expect("read the envelope"))
            .expect("the fixture is an envelope");
    envelope.project_id = claim.project_id;
    envelope.run_id = claim.run_id;
    envelope.step_id = claim.step_id;
    envelope.attempt_id = claim.attempt_id;
    envelope.node_key = claim.node_key.clone();
    envelope.iteration = claim.iteration;
    envelope.deadline = chrono::Utc::now() + chrono::TimeDelta::hours(2);
    envelope
}

/// Composition at startup: the reaper runs at once, and the worker keeps its schedule. That the
/// real ports serve a due tool call is shown by `fixture_process_reaches_approval`. The 60 s
/// repeat of the reaper lives in `main` and is not observed here.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn delivery_runtime_composes_and_schedules() {
    use olympus_app::tools::{RECONCILE_EVERY, ToolWorkerSettings};
    use std::time::Duration;

    let settings = ToolWorkerSettings::default();
    assert_eq!(settings.idle, Duration::from_millis(250));
    assert_eq!(settings.maintenance_every, Duration::from_secs(10));
    assert_eq!(settings.batch, 50);
    assert_eq!(RECONCILE_EVERY, chrono::TimeDelta::seconds(300));

    let binary = binaries::fixture_orchestrator();
    let fixture = process::Fixture::start().await;
    let mut worker = process::Process(
        fixture
            .orchestrator(&binary)
            .spawn()
            .expect("start fixture orchestrator"),
    );
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    loop {
        let reaped =
            fixture.cluster.calls().iter().any(|call| {
                call.method == "GET" && call.path.ends_with("/jobs") && call.status == 200
            });
        if reaped {
            break;
        }
        assert!(
            worker.0.try_wait().expect("fixture").is_none()
                && tokio::time::Instant::now() < deadline,
            "no reaper pass at startup: {:?}",
            fixture.cluster.calls()
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// The orchestrator fills the mirror and the API, another process given the same directory,
/// reads the head from it. Helios T11 must mount one volume into both.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn mirror_mount_expectations() {
    let binary = binaries::fixture_orchestrator();
    let fixture = process::Fixture::start().await;
    let project = fixture.configure_delivery();
    let api = fixture.start_api().await;
    let path = format!("/api/v1/projects/{project}/source-revision");
    let (status, _) = api.request("GET", &path, &serde_json::Value::Null).await;
    assert_eq!(status, 503, "nothing was fetched yet");
    let _worker = process::Process(
        fixture
            .orchestrator(&binary)
            .spawn()
            .expect("start fixture orchestrator"),
    );
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
    let revision = loop {
        let (status, body) = api.request("GET", &path, &serde_json::Value::Null).await;
        if status == 200 {
            break body["source_revision"].as_str().expect("sha").to_owned();
        }
        assert!(tokio::time::Instant::now() < deadline, "no mirror: {body}");
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    };
    assert_eq!(
        Some(revision),
        fixture.github.branch_tip(process::REPOSITORY, "main")
    );
    assert!(
        fixture
            .dirs
            .path()
            .join("mirrors/constant-learning.git")
            .is_dir()
    );
}

/// Builds nothing: it inspects the image that `OLYMPUS_T14_IMAGE` names.
#[test]
fn image_has_no_fixture_dispatch() {
    let Some(image) = std::env::var_os("OLYMPUS_T14_IMAGE") else {
        println!("SKIP image_has_no_fixture_dispatch: OLYMPUS_T14_IMAGE is not set");
        return;
    };
    let docker = |args: &[&std::ffi::OsStr]| {
        Command::new("docker")
            .args(args)
            .output()
            .expect("start docker")
    };
    if !docker(&["info".as_ref()]).status.success() {
        println!("SKIP image_has_no_fixture_dispatch: docker is unavailable");
        return;
    }
    let run = docker(&[
        "run".as_ref(),
        "--rm".as_ref(),
        "--env".as_ref(),
        "OLYMPUS_ENV=development".as_ref(),
        "--env".as_ref(),
        "OLYMPUS_FIXTURE_KUBE_URL=http://127.0.0.1:1".as_ref(),
        image.as_os_str(),
        "--check-delivery-gate".as_ref(),
    ]);
    assert!(run.status.success(), "{run:?}");
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        "{\"event\":\"delivery_gate\",\"mode\":\"production\"}\n"
    );
    let created = docker(&["create".as_ref(), image.as_os_str()]);
    assert!(created.status.success(), "{created:?}");
    let container = String::from_utf8_lossy(&created.stdout).trim().to_owned();
    let inspected = docker(&[
        "inspect".as_ref(),
        "--format".as_ref(),
        "{{index .Config.Entrypoint 0}}".as_ref(),
        container.as_ref(),
    ]);
    let entrypoint = String::from_utf8_lossy(&inspected.stdout).trim().to_owned();
    let out = tempfile::tempdir().expect("extraction directory");
    let file = out.path().join("orchestrator");
    let copied = docker(&[
        "cp".as_ref(),
        format!("{container}:{entrypoint}").as_ref(),
        file.as_os_str(),
    ]);
    docker(&["rm".as_ref(), "--force".as_ref(), container.as_ref()]);
    assert!(copied.status.success(), "{copied:?}");
    assert!(file.is_file(), "the executable is in the image");
}
