//! Acceptance tests for the pure rules of agent Jobs (AC-04, T4): times, grants, outcomes and
//! host patterns.

use std::path::Path;

use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{DateTime, Duration, Utc};
use olympus_domain::{
    agent_contract::{AdapterFailure, ConfigProblem, TaskEnvelope},
    agent_jobs::{
        AttemptOutcome, Grant, JobCondition, JobDenied, JobIds, JobObservation, MAX_ENVELOPE_BYTES,
        PodObservation, Terminated, active_deadline_seconds, attempt_secret_name, authorize,
        classify, is_allowed_host_pattern, job_name, operation_key, token_expiry,
    },
    agent_token::{AgentTokenKey, mint_agent_token, verify},
    ids::{AttemptId, ProjectId, RunId, StepId},
    workflow::{failure::FailureClass, roles::Role, step_result::StepResult},
};
use uuid::Uuid;

const NAMESPACE: &str = "olympus-agents";

fn now() -> DateTime<Utc> {
    "2026-12-14T10:00:00Z".parse().expect("test instant")
}

fn seconds(count: i64) -> Duration {
    Duration::seconds(count)
}

fn id(text: &str) -> Uuid {
    text.parse().expect("test id")
}

fn attempt() -> AttemptId {
    AttemptId(id("0190a000-0000-7000-8000-000000000001"))
}

#[test]
fn deadline_and_token_times() {
    for (max_wall_ms, expected) in [(60_000, 660), (3_600_001, 4_201), (7_200_000, 7_800)] {
        assert_eq!(
            active_deadline_seconds(max_wall_ms),
            expected,
            "{max_wall_ms}"
        );
    }

    let key = AgentTokenKey::from_base64(&STANDARD.encode([42; 32])).expect("a 32 byte key");
    assert_eq!(key.as_bytes(), [42; 32]);
    assert_eq!(format!("{key:?}"), "AgentTokenKey(..)");
    for refused in [
        STANDARD.encode([42; 31]),
        STANDARD.encode([42; 33]),
        "not base64".to_owned(),
        String::new(),
    ] {
        assert!(AgentTokenKey::from_base64(&refused).is_err(), "{refused:?}");
    }

    let expires = token_expiry(now(), 7_800);
    assert_eq!(expires, now() + seconds(7_920));
    let token = mint_agent_token(key.as_bytes(), attempt(), 7, expires);
    let check = |token: &str, at| verify(key.as_bytes(), token, attempt(), at);
    assert_eq!(check(&token, now()), Some(7));
    assert_eq!(check(&token, now() + seconds(7_980)), Some(7));
    assert_eq!(check(&token, now() + seconds(7_981)), None);
    let other_fence = token.replacen(
        &format!("{}.7.", attempt()),
        &format!("{}.8.", attempt()),
        1,
    );
    assert_ne!(other_fence, token);
    assert_eq!(check(&other_fence, now()), None, "the fence is signed");
    let other = AttemptId(id("0190a000-0000-7000-8000-000000000009"));
    assert_eq!(verify(key.as_bytes(), &token, other, now()), None);

    assert_eq!(
        job_name(attempt()),
        "olympus-agent-0190a000000070008000000000000001"
    );
    assert_eq!(
        attempt_secret_name(attempt()),
        "olympus-attempt-0190a000000070008000000000000001"
    );
    let run = RunId(id("0190a000-0000-7000-8000-000000000003"));
    assert_eq!(
        operation_key(run, "implement", 2, 3),
        "0190a000-0000-7000-8000-000000000003:implement:2:3"
    );
}

/// One request that `authorize` accepts until a row breaks it.
struct Request {
    ids: JobIds,
    env: TaskEnvelope,
    namespace: &'static str,
    grant: Option<Grant>,
    revision: Option<i32>,
}

impl Request {
    fn valid() -> Self {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/agent-clients/envelopes/agent_developer.json");
        let env: TaskEnvelope =
            serde_json::from_slice(&std::fs::read(path).expect("envelope fixture"))
                .expect("the fixture is an envelope");
        Self {
            ids: JobIds {
                project_id: env.project_id,
                run_id: env.run_id,
                step_id: env.step_id,
                attempt_id: env.attempt_id,
                node_key: env.node_key.clone(),
                iteration: env.iteration,
            },
            grant: Some(Grant {
                project_id: env.project_id,
                namespace: NAMESPACE.to_owned(),
                roles: vec![Role::Qa, Role::Developer],
                expires_at: now() + seconds(1),
                revoked_at: None,
            }),
            env,
            namespace: NAMESPACE,
            revision: Some(1),
        }
    }

    fn check(&self) -> Result<(), JobDenied> {
        authorize(
            &self.ids,
            &self.env,
            self.namespace,
            self.grant.as_ref(),
            self.revision,
            now(),
        )
    }

    fn on_grant(&mut self, change: impl FnOnce(&mut Grant)) {
        if let Some(grant) = &mut self.grant {
            change(grant);
        }
    }

    /// Gives the envelope exactly `bytes` bytes of JSON. A control character takes six.
    fn resize(&mut self, bytes: usize) {
        let size = |env: &TaskEnvelope| serde_json::to_vec(env).expect("envelope JSON").len();
        self.env.instructions = String::new();
        let missing = bytes - size(&self.env);
        self.env.instructions = char::from(1).to_string().repeat(missing / 6);
        self.env.instructions.push_str(&"a".repeat(missing % 6));
        assert_eq!(size(&self.env), bytes);
    }
}

type Change<T> = (&'static str, fn(&mut T));
type Break = (&'static str, fn(&mut Request), JobDenied);

#[test]
fn grant_table() {
    assert_eq!(Request::valid().check(), Ok(()));
    let mut largest = Request::valid();
    largest.resize(MAX_ENVELOPE_BYTES);
    assert_eq!(largest.check(), Ok(()), "exactly at the limit");

    // In the order of the checks.
    let failures: [Break; 10] = [
        (
            "envelope_invalid",
            |r| r.env.deadline = now(),
            JobDenied::EnvelopeInvalid,
        ),
        (
            "envelope_mismatch",
            |r| r.ids.iteration += 1,
            JobDenied::EnvelopeMismatch,
        ),
        (
            "envelope_too_large",
            |r| r.resize(MAX_ENVELOPE_BYTES + 1),
            JobDenied::EnvelopeTooLarge,
        ),
        ("missing_grant", |r| r.grant = None, JobDenied::MissingGrant),
        (
            "cross_project",
            |r| r.on_grant(|g| g.project_id = ProjectId(Uuid::nil())),
            JobDenied::CrossProject,
        ),
        (
            "cross_namespace",
            |r| r.on_grant(|g| g.namespace = "other-agents".to_owned()),
            JobDenied::CrossNamespace {
                granted: "other-agents".to_owned(),
                requested: NAMESPACE.to_owned(),
            },
        ),
        (
            "grant_expired",
            |r| r.on_grant(|g| g.expires_at = now()),
            JobDenied::GrantExpired,
        ),
        (
            "grant_revoked",
            |r| r.on_grant(|g| g.revoked_at = Some(now())),
            JobDenied::GrantRevoked,
        ),
        (
            "role_not_granted",
            |r| r.on_grant(|g| g.roles = vec![Role::Qa]),
            JobDenied::RoleNotGranted(Role::Developer),
        ),
        (
            "no_egress_allowlist",
            |r| r.revision = None,
            JobDenied::NoEgressAllowlist(Role::Developer),
        ),
    ];
    for (label, break_it, denied) in &failures {
        let mut request = Request::valid();
        break_it(&mut request);
        assert_eq!(request.check().as_ref(), Err(denied), "{label}");
        assert_eq!(denied.label(), *label);
    }
    assert_eq!(JobDenied::NoAccount.label(), "no_account");
    for pair in failures.windows(2) {
        let [(first, break_first, denied), (second, break_second, _)] = pair else {
            panic!("windows of two");
        };
        let mut request = Request::valid();
        break_second(&mut request);
        break_first(&mut request);
        assert_eq!(
            request.check().as_ref(),
            Err(denied),
            "{first} before {second}"
        );
    }

    let mismatches: [Change<JobIds>; 6] = [
        ("project", |i| i.project_id = ProjectId(Uuid::nil())),
        ("run", |i| i.run_id = RunId(Uuid::nil())),
        ("step", |i| i.step_id = StepId(Uuid::nil())),
        ("attempt", |i| i.attempt_id = AttemptId(Uuid::nil())),
        ("node key", |i| i.node_key.push('x')),
        ("iteration", |i| i.iteration = 1),
    ];
    for (label, change) in mismatches {
        let mut request = Request::valid();
        change(&mut request.ids);
        assert_eq!(request.check(), Err(JobDenied::EnvelopeMismatch), "{label}");
    }
}

fn failed(reason: &str) -> Option<JobCondition> {
    Some(JobCondition::Failed {
        reason: reason.to_owned(),
    })
}

fn backoff() -> Option<JobCondition> {
    failed("BackoffLimitExceeded")
}

fn job(age: i64, condition: Option<JobCondition>, pod: Option<PodObservation>) -> JobObservation {
    JobObservation {
        created_at: now() - seconds(age),
        condition,
        pod,
    }
}

fn running(age: i64) -> PodObservation {
    PodObservation {
        created_at: now() - seconds(age),
        evicted: false,
        waiting_reason: None,
        terminated: None,
    }
}

fn waiting(age: i64, reason: &str) -> PodObservation {
    PodObservation {
        waiting_reason: Some(reason.to_owned()),
        ..running(age)
    }
}

fn evicted(age: i64) -> PodObservation {
    PodObservation {
        evicted: true,
        ..running(age)
    }
}

fn exited(age: i64, exit_code: i32, reason: &str, message: Option<&str>) -> PodObservation {
    PodObservation {
        terminated: Some(Terminated {
            exit_code,
            reason: Some(reason.to_owned()),
            message: message.map(str::to_owned),
        }),
        ..running(age)
    }
}

fn exit(code: i32, message: Option<&str>) -> Option<AttemptOutcome> {
    let pod = exited(300, code, "Error", message);
    classify(Some(&job(300, backoff(), Some(pod))), now())
}

type Expected = Option<(AttemptOutcome, &'static str, Option<FailureClass>)>;

#[test]
fn outcome_table() {
    use AttemptOutcome::{
        Adapter, DeadlineExceeded, Evicted, ImagePullFailed, OutOfMemory, PodMissing, Succeeded,
    };
    use FailureClass::{Permanent, Transient};

    let done = || exited(300, 0, "Completed", None);
    let reset_message = r#"{"failure":"quota_exhausted","reset_at":"2026-12-14T12:00:00Z"}"#;
    let reset = now() + Duration::hours(2);
    let pull_failed = || Some((ImagePullFailed, "image_pull_failed", Some(Transient)));
    let execution = || {
        let failure = AdapterFailure::Execution("agent job".into());
        Some((Adapter(failure), "execution", Some(Transient)))
    };
    let missing = || Some((PodMissing, "pod_missing", Some(Transient)));
    let cases: Vec<(&str, Option<JobObservation>, Expected)> = vec![
        (
            "succeeded",
            Some(job(300, Some(JobCondition::Complete), Some(done()))),
            Some((Succeeded, "succeeded", None)),
        ),
        ("running", Some(job(300, None, Some(running(300)))), None),
        ("finishing", Some(job(300, None, Some(done()))), None),
        (
            "evicted",
            Some(job(300, backoff(), Some(evicted(300)))),
            Some((Evicted, "evicted", Some(Transient))),
        ),
        (
            "oom",
            Some(job(
                300,
                backoff(),
                Some(exited(300, 137, "OOMKilled", None)),
            )),
            Some((OutOfMemory, "out_of_memory", Some(Permanent))),
        ),
        (
            "killed",
            Some(job(300, backoff(), Some(exited(300, 137, "Error", None)))),
            Some((
                Adapter(AdapterFailure::Execution("agent job".into())),
                "execution",
                Some(Transient),
            )),
        ),
        (
            "deadline",
            Some(job(
                4_200,
                failed("DeadlineExceeded"),
                Some(exited(4_200, 143, "Error", None)),
            )),
            Some((DeadlineExceeded, "deadline_exceeded", Some(Transient))),
        ),
        (
            "image_pull",
            Some(job(120, None, Some(waiting(120, "ImagePullBackOff")))),
            pull_failed(),
        ),
        (
            "image_pull with the other reason",
            Some(job(120, None, Some(waiting(120, "ErrImagePull")))),
            pull_failed(),
        ),
        (
            "image_pull_young",
            Some(job(119, None, Some(waiting(119, "ErrImagePull")))),
            None,
        ),
        (
            "waiting for the mount",
            Some(job(300, None, Some(waiting(300, "ContainerCreating")))),
            None,
        ),
        (
            "invalid_image",
            Some(job(1, None, Some(waiting(1, "InvalidImageName")))),
            pull_failed(),
        ),
        ("no_pod", Some(job(60, None, None)), missing()),
        ("no_pod_young", Some(job(59, None, None)), None),
        (
            "failed without a pod",
            Some(job(1, backoff(), None)),
            missing(),
        ),
        ("vanished", None, missing()),
        // A failed Job is never still running, whatever its pod says.
        (
            "refused at admission: a pod without a container status",
            Some(job(300, backoff(), Some(running(300)))),
            execution(),
        ),
        (
            "failed while the container is created",
            Some(job(300, backoff(), Some(waiting(300, "ContainerCreating")))),
            execution(),
        ),
        (
            "failed after exit 0",
            Some(job(300, backoff(), Some(done()))),
            execution(),
        ),
        (
            "failed while a young pod pulls its image",
            Some(job(119, backoff(), Some(waiting(119, "ErrImagePull")))),
            execution(),
        ),
        // Which row wins.
        (
            "a failed pull before the fallback",
            Some(job(120, backoff(), Some(waiting(120, "ErrImagePull")))),
            pull_failed(),
        ),
        (
            "complete before the pod",
            Some(job(300, Some(JobCondition::Complete), None)),
            Some((Succeeded, "succeeded", None)),
        ),
        (
            "deadline before eviction",
            Some(job(4_200, failed("DeadlineExceeded"), Some(evicted(4_200)))),
            Some((DeadlineExceeded, "deadline_exceeded", Some(Transient))),
        ),
        (
            "eviction before out of memory",
            Some(job(
                300,
                backoff(),
                Some(PodObservation {
                    evicted: true,
                    ..exited(300, 137, "OOMKilled", None)
                }),
            )),
            Some((Evicted, "evicted", Some(Transient))),
        ),
    ];
    for (case, observed, expected) in cases {
        let outcome = classify(observed.as_ref(), now());
        match expected {
            None => assert_eq!(outcome, None, "{case}"),
            Some((expected, label, class)) => {
                let outcome = outcome.unwrap_or_else(|| panic!("{case} has an outcome"));
                assert_eq!(outcome, expected, "{case}");
                assert_eq!(outcome.label(), label, "{case}");
                assert_eq!(outcome.failure_class(), class, "{case}");
                let result = match class {
                    None => StepResult::Succeeded,
                    Some(class) => StepResult::Failed {
                        class,
                        message: format!("agent job: {label}"),
                    },
                };
                assert_eq!(outcome.step_result(), result, "{case}");
            }
        }
    }

    // The exit code decides; a message that claims success changes nothing.
    let claims_success = Some(r#"{"failure":"succeeded","reset_at":null}"#);
    for (code, failure, class) in [
        (10, AdapterFailure::AuthExpired, FailureClass::AuthExpired),
        (
            12,
            AdapterFailure::InvalidOutput("agent job".into()),
            Permanent,
        ),
        (
            13,
            AdapterFailure::Configuration(ConfigProblem::Invalid("job")),
            Permanent,
        ),
        (14, AdapterFailure::Timeout, Transient),
        (15, AdapterFailure::TurnLimit, Permanent),
        (1, AdapterFailure::Execution("agent job".into()), Transient),
        (16, AdapterFailure::Execution("agent job".into()), Transient),
    ] {
        for message in [None, claims_success] {
            let outcome = exit(code, message).expect("a failed Job has an outcome");
            assert_eq!(outcome, Adapter(failure.clone()), "exit {code}");
            assert_eq!(outcome.failure_class(), Some(class), "exit {code}");
        }
    }

    // Only a quota message has something to say.
    let at = |time: DateTime<Utc>| format!(r#"{{"reset_at":"{}"}}"#, time.to_rfc3339());
    let week = now() + Duration::days(7);
    for (message, expected) in [
        (Some(reset_message.to_owned()), Some(reset)),
        (Some(at(week)), Some(week)),
        (Some(at(week + seconds(1))), None),
        (Some(at(now() + Duration::days(8))), None),
        (Some(at(now())), None),
        (Some(at(now() - Duration::hours(1))), None),
        (Some(r#"{"reset_at":null}"#.to_owned()), None),
        (Some(r#"{"reset_at":"soon"}"#.to_owned()), None),
        (Some("not JSON".to_owned()), None),
        (None, None),
    ] {
        let outcome = exit(11, message.as_deref()).expect("a failed Job has an outcome");
        let quota = AdapterFailure::QuotaExhausted { reset_at: expected };
        assert_eq!(outcome, Adapter(quota), "{message:?}");
        assert_eq!(outcome.label(), "quota_exhausted");
        assert_eq!(outcome.failure_class(), Some(FailureClass::QuotaExhausted));
    }

    // Outcomes that no observation gives.
    for (outcome, label, class) in [
        (AttemptOutcome::LeaseLost, "lease_lost", Transient),
        (
            AttemptOutcome::ClusterUnavailable,
            "cluster_unavailable",
            Transient,
        ),
        (AttemptOutcome::Deleted, "deleted", Transient),
        (AttemptOutcome::Rejected, "rejected", Permanent),
    ] {
        assert_eq!(outcome.label(), label);
        assert_eq!(outcome.failure_class(), Some(class), "{label}");
    }
}

#[test]
fn host_pattern_table() {
    let longest = format!("{}com", "a.".repeat(125));
    assert_eq!(longest.len(), 253);
    for allowed in [
        "api.anthropic.com",
        ".anthropic.com",
        "a-b.c1.example",
        "1.example",
        longest.as_str(),
    ] {
        assert!(is_allowed_host_pattern(allowed), "{allowed}");
    }
    let too_long = format!("a{longest}");
    for refused in [
        "",
        ".",
        "*",
        "*.example.com",
        "a..b",
        "a..example",
        "..a.example",
        "10.0.0.1",
        "a.example:443",
        "API.example.com",
        "localhost",
        ".com",
        "-a.example",
        "a-.example",
        "a_b.example",
        "a.example.",
        "a.e",
        "a.example/path",
        "https://a.example",
        "a.example ",
        "a.example\n",
        too_long.as_str(),
    ] {
        assert!(!is_allowed_host_pattern(refused), "{refused:?}");
    }
}
