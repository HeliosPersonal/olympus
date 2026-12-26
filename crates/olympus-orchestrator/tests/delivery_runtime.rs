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
