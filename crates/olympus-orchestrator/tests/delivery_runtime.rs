//! Process-level acceptance checks for the delivery dispatch gate (T14).

use std::path::PathBuf;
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
fn production_gate_diagnostic_is_offline_and_closed() {
    let binary = std::env::var_os("OLYMPUS_T14_PRODUCTION_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_olympus-orchestrator")));
    assert_gate(&binary, "production_closed");
}

#[test]
fn separate_artifacts_report_their_delivery_gate() {
    let production = PathBuf::from(
        std::env::var_os("OLYMPUS_T14_PRODUCTION_BIN").expect("production binary path required"),
    );
    let fixture = PathBuf::from(
        std::env::var_os("OLYMPUS_T14_FIXTURE_BIN").expect("fixture binary path required"),
    );
    assert!(
        production.is_absolute() && production.is_file(),
        "production executable must exist at an absolute path"
    );
    assert!(
        fixture.is_absolute() && fixture.is_file(),
        "fixture executable must exist at an absolute path"
    );
    assert_ne!(
        std::fs::canonicalize(&production).unwrap(),
        std::fs::canonicalize(&fixture).unwrap(),
        "production and fixture artifacts must differ"
    );
    assert_gate(&production, "production_closed");
    assert_gate(&fixture, "fixture_only");
}

#[allow(dead_code)]
#[path = "delivery_runtime/process.rs"]
mod process;

#[tokio::test]
async fn process_fixture_uses_isolated_synthetic_resources() {
    let fixture = process::Fixture::start().await;
    assert!(fixture.cluster.base_url().starts_with("http://127.0.0.1:"));
    assert!(fixture.github.api_url().starts_with("http://127.0.0.1:"));
    assert_eq!(
        std::fs::read_to_string(&fixture.token_file).unwrap(),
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
        .unwrap()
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn production_agent_dispatch_is_closed() {
    use std::time::Duration;

    let production = PathBuf::from(
        std::env::var_os("OLYMPUS_T14_PRODUCTION_BIN").expect("production binary path required"),
    );
    let fixture_binary = PathBuf::from(
        std::env::var_os("OLYMPUS_T14_FIXTURE_BIN").expect("fixture binary path required"),
    );
    assert!(production.is_absolute() && production.is_file());
    assert!(fixture_binary.is_absolute() && fixture_binary.is_file());
    assert_ne!(
        std::fs::canonicalize(&production).unwrap(),
        std::fs::canonicalize(&fixture_binary).unwrap()
    );

    let fixture = process::Fixture::start().await;
    let project = fixture.configure_delivery();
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

    // Fetch the synthetic repository with the fixture build before creating a run.
    let mut fetcher = process::Process(
        fixture
            .orchestrator(&fixture_binary)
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
            fetcher.0.try_wait().unwrap().is_none(),
            "fixture fetcher exited: {body}"
        );
        assert!(
            tokio::time::Instant::now() < deadline,
            "mirror was not fetched: {status} {body}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert_eq!(revision.len(), 40);
    drop(fetcher);
    fixture.cluster.clear_calls();

    let input = serde_json::json!({"task_id":task_id, "expected_task_revision":1, "source_revision":revision,
        "role_policy":{"schema_version":1,"roles":{}}, "budget":{"schema_version":1,"max_wall_clock_ms":7200000,"max_attempts_per_step":3,"max_cost_usd_micros":null},
        "route":{"schema_version":1,"kind":"production_only","targets":["production"]}});
    let (status, body) = api
        .request("POST", &format!("/api/v1/projects/{project}/runs"), &input)
        .await;
    assert_eq!(status, 201, "{body}");
    let run: uuid::Uuid = body["run"]["id"].as_str().expect("run id").parse().unwrap();

    let mut command = fixture.orchestrator(&production);
    command
        .env_remove("OLYMPUS_GITHUB_API_URL")
        .env_remove("OLYMPUS_GITHUB_GIT_URL");
    let mut worker = process::Process(command.spawn().expect("start production orchestrator"));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        let blocked: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.execution_history WHERE run_id=$1 AND cause='credential_isolation_required'")
            .bind(run).fetch_one(&fixture.db.admin).await.expect("read durable gate evidence");
        if blocked > 0 {
            break;
        }
        assert!(
            worker.0.try_wait().unwrap().is_none(),
            "production orchestrator exited before recording blocker"
        );
        assert!(
            tokio::time::Instant::now() < deadline,
            "credential isolation blocker not recorded"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let jobs: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.agent_job WHERE run_id=$1")
        .bind(run)
        .fetch_one(&fixture.db.admin)
        .await
        .expect("read reservations");
    assert_eq!(jobs, 0, "production must refuse before reservation");
    assert!(
        fixture
            .cluster
            .calls()
            .iter()
            .all(|call| !(call.method == "POST" && call.path.ends_with("/jobs"))),
        "production must not create cluster Jobs"
    );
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
            fetcher.0.try_wait().unwrap().is_none(),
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
    body["run"]["id"].as_str().expect("run id").parse().unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fixture_dispatch_is_loopback_only() {
    use olympus_testkit::fake_cluster::Handshake;
    use std::time::Duration;
    let binary = PathBuf::from(
        std::env::var_os("OLYMPUS_T14_FIXTURE_BIN").expect("fixture binary path required"),
    );
    assert!(binary.is_absolute() && binary.is_file());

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
            "wrong_token" => std::fs::write(&fixture.token_file, "wrong-token").unwrap(),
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
                    .unwrap();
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
                        .unwrap();
                if matches!(case, "production" | "non_loopback" | "wrong_token") {
                    assert_eq!(jobs, 0, "{case}: reject before reservation");
                }
                if worker.0.try_wait().unwrap().is_some() || tokio::time::Instant::now() >= deadline
                {
                    break;
                }
            } else {
                assert!(
                    worker.0.try_wait().unwrap().is_none(),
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
            let events: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.execution_history WHERE run_id=$1 AND event_name LIKE 'workflow.step.%'")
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
