//! agent-delivery T11, AC-11: the orchestrator composes the release dispatcher into its deploy
//! step and refuses to start in release mode without the App configuration. No database server
//! and no live call: the pool connects on first use.

use std::{
    io::Read,
    process::{Command, ExitStatus, Stdio},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use async_trait::async_trait;
use chrono::DateTime;
use olympus_app::{
    execution::Claim,
    reads::ReadError,
    release::dispatch::{DeployOperation, DeployOperations, DispatchRequest},
};
use olympus_domain::{
    domain::status::NodeKind,
    ids::{AttemptId, ProjectId, RunId, StepId},
    workflow::{
        operations::OperationState,
        step_result::{FailureClass, StepResult},
    },
};
use olympus_orchestrator::{
    dispatch::{StepExecutor, StepReceiptBody},
    release::{Release, ReleaseConfigError},
    wiring,
};
use olympus_testkit::{github::app_keys, new_id};
use serde_json::{Value, json};

const DEADLINE: Duration = Duration::from_secs(5);

const MODE: &str = "OLYMPUS_RELEASE_DISPATCH";
const APP_ID: &str = "OLYMPUS_GITHUB_APP_ID";
const INSTALLATION_ID: &str = "OLYMPUS_GITHUB_APP_INSTALLATION_ID";
const REPOSITORIES: &str = "OLYMPUS_GITHUB_REPOSITORIES";
const PRIVATE_KEY: &str = "OLYMPUS_GITHUB_APP_PRIVATE_KEY";
const DATABASE_URL: &str = "OLYMPUS_DATABASE_URL";

/// A full release configuration without the optional URLs, which accept `https` only.
fn settings() -> Vec<(&'static str, String)> {
    vec![
        // Release settings are checked here; the live required set has its own test.
        ("OLYMPUS_ENV", "development".to_owned()),
        (MODE, "github".to_owned()),
        (APP_ID, "12345".to_owned()),
        (INSTALLATION_ID, "678".to_owned()),
        (
            REPOSITORIES,
            "HeliosPersonal/infrastructure-helios".to_owned(),
        ),
        (PRIVATE_KEY, app_keys()[0].private_pem.clone()),
        // Nothing listens there, and nothing connects before the first use.
        (
            DATABASE_URL,
            "postgres://olympus@127.0.0.1:1/olympus".to_owned(),
        ),
    ]
}

/// The answer of the operations port.
#[derive(Clone, Copy)]
enum Load {
    Release,
    Other,
    Broken,
}

struct Operations(Load);

#[async_trait]
impl DeployOperations for Operations {
    async fn load(&self, _step: StepId) -> Result<Option<DeployOperation>, ReadError> {
        match self.0 {
            Load::Release => Ok(Some(DeployOperation {
                id: new_id(),
                state: OperationState::Reserved,
                request: DispatchRequest {
                    target: "constant-learning-production".to_owned(),
                    image_digest: format!("sha256:{}", "1".repeat(64)),
                    source_sha: "a".repeat(40),
                    approval_id: new_id(),
                },
                claimable: true,
            })),
            Load::Other => Ok(None),
            Load::Broken => Err(ReadError::new(std::io::Error::other("injected"))),
        }
    }

    async fn mark_uncertain(&self, _id: uuid::Uuid) -> Result<bool, ReadError> {
        unreachable!("the router only loads")
    }

    async fn claim_resend(&self, _id: uuid::Uuid) -> Result<bool, ReadError> {
        unreachable!("the router only loads")
    }

    async fn mark_dispatched(&self, _id: uuid::Uuid) -> Result<(), ReadError> {
        unreachable!("the router only loads")
    }

    async fn mark_failed(&self, _id: uuid::Uuid, _reason: &str) -> Result<(), ReadError> {
        unreachable!("the router only loads")
    }
}

#[derive(Default)]
struct Counting(AtomicUsize);

impl Counting {
    fn count(&self) -> usize {
        self.0.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl StepExecutor for Counting {
    async fn execute(&self, _claim: &Claim) -> StepReceiptBody {
        self.0.fetch_add(1, Ordering::SeqCst);
        StepReceiptBody {
            result: StepResult::Succeeded,
            artifacts: Vec::new(),
            detail: json!({}),
        }
    }
}

fn claim() -> Claim {
    Claim {
        step_id: StepId(new_id()),
        run_id: RunId(new_id()),
        project_id: ProjectId(new_id()),
        node_key: "deploy".to_owned(),
        node_kind: NodeKind::Operation,
        iteration: 0,
        attempt_id: AttemptId(new_id()),
        attempt_no: 1,
        fencing_token: 1,
        worker_id: "wiring-test".to_owned(),
        lease_expires_at: DateTime::UNIX_EPOCH,
    }
}

#[tokio::test]
async fn release_executor_routes_deploy_step() {
    for (load, expected) in [
        (Load::Release, (1, 0)),
        (Load::Other, (0, 1)),
        (Load::Broken, (0, 0)),
    ] {
        let deploy = Arc::new(Counting::default());
        let inner = Arc::new(Counting::default());
        let release = Release {
            deploy: deploy.clone(),
            operations: Arc::new(Operations(load)),
        };
        let executor = release.wrap(inner.clone());
        let claim = claim();
        let body = tokio::time::timeout(DEADLINE, executor.execute(&claim))
            .await
            .expect("the executor returns in time");
        assert_eq!((deploy.count(), inner.count()), expected);
        match (load, body.result) {
            (Load::Broken, StepResult::Failed { class, message }) => {
                assert!(matches!(class, FailureClass::Transient), "{class:?}");
                assert_eq!(message, "storage_error");
            }
            (Load::Release | Load::Other, StepResult::Succeeded) => {}
            (_, result) => panic!("unexpected result {result:?}"),
        }
    }
}

#[tokio::test]
async fn release_wiring_follows_the_mode() {
    assert!(matches!(wiring::release(&|_| None), Ok(None)));
    let off = |key: &str| {
        assert_eq!(key, MODE, "release mode off reads nothing else");
        Some(String::new())
    };
    assert!(matches!(wiring::release(&off), Ok(None)));
    let settings = settings();
    let lookup = |key: &str| {
        let found = settings.iter().find(|(name, _)| *name == key);
        found.map(|(_, value)| value.clone())
    };
    assert!(matches!(wiring::release(&lookup), Ok(Some(_))));
    let unknown = |key: &str| (key == MODE).then(|| "maybe".to_owned());
    assert!(matches!(
        wiring::release(&unknown),
        Err(ReleaseConfigError::InvalidValue(MODE))
    ));
}

/// The exit status and stderr of the binary with exactly this environment.
fn start(environment: &[(&str, String)]) -> (ExitStatus, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_olympus-orchestrator"))
        .env_clear()
        .envs(environment.iter().map(|(name, value)| (*name, value)))
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn olympus-orchestrator");
    let mut pipe = child.stderr.take().expect("stderr is piped");
    let reader = thread::spawn(move || {
        let mut text = String::new();
        pipe.read_to_string(&mut text).expect("read stderr");
        text
    });
    let deadline = Instant::now() + DEADLINE;
    let status = loop {
        if let Some(status) = child.try_wait().expect("try_wait the orchestrator") {
            break status;
        }
        if Instant::now() >= deadline {
            child.kill().expect("kill the orchestrator");
            child.wait().expect("reap the orchestrator");
            panic!("olympus-orchestrator did not exit within {DEADLINE:?}");
        }
        thread::sleep(Duration::from_millis(20));
    };
    (status, reader.join().expect("the stderr reader"))
}

#[track_caller]
fn assert_refuses_to_start(environment: &[(&str, String)], reason: &str, name: &str) {
    let (status, stderr) = start(environment);
    assert_eq!(status.code(), Some(78), "{reason} {name}: {stderr}");
    let lines: Vec<Value> = stderr
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .filter(|line: &Value| line["event"] == "startup_failed")
        .collect();
    assert_eq!(
        lines,
        [json!({"event": "startup_failed", "reason": reason, "name": name})],
        "{stderr}"
    );
    assert!(!stderr.contains("PRIVATE KEY"), "{reason} {name}");
}

fn without(name: &str) -> Vec<(&'static str, String)> {
    let mut environment = settings();
    environment.retain(|(key, _)| *key != name);
    environment
}

fn with(name: &str, value: &str) -> Vec<(&'static str, String)> {
    let mut environment = settings();
    let entry = environment.iter_mut().find(|(key, _)| *key == name);
    value.clone_into(&mut entry.expect("a known setting").1);
    environment
}

#[test]
fn orchestrator_fails_fast_without_app_config() {
    for name in [APP_ID, INSTALLATION_ID, REPOSITORIES, PRIVATE_KEY] {
        assert_refuses_to_start(&without(name), "missing_config", name);
    }
}

#[test]
fn invalid_values_fail_fast() {
    let bad_pem = "-----BEGIN RSA PRIVATE KEY-----\nbm90IGEga2V5\n-----END RSA PRIVATE KEY-----\n";
    assert_refuses_to_start(&with(PRIVATE_KEY, bad_pem), "invalid_config", PRIVATE_KEY);
    assert_refuses_to_start(&with(MODE, "maybe"), "invalid_value", MODE);
    assert_refuses_to_start(&without(DATABASE_URL), "missing_config", DATABASE_URL);
}
