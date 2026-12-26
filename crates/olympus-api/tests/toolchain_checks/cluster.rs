//! A `JobCluster` that ends each check Job inside `create`, as it is told to.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use async_trait::async_trait;
use bytes::Bytes;
use chrono::TimeDelta;
use futures::stream;
use olympus_app::{
    agent_jobs::ports::{ClusterError, JobCluster, JobSpec},
    artifacts::{self, NewArtifact, store::PutLimits},
};
use olympus_blobstore::PvcStore;
use olympus_domain::{
    agent_jobs::{JobCondition, JobObservation, PodObservation, Terminated, job_name},
    clock::Clock,
    domain::actor::Actor,
    evidence::{CheckReport, CheckResult, CheckSpec, ExitKind},
    workflow::roles::Role,
};
use olympus_postgres::PgArtifactCatalog;
use olympus_testkit::ManualClock;

pub const REPORT_TYPE: &str = "application/vnd.olympus.check-report+json";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plays {
    /// A passing report that claims another environment.
    Passes,
    /// A report whose first command is not the requested one.
    Tampers,
    /// Completes without a report.
    Silent,
    PullFails,
    Deadline,
}

/// What the Job of one `create` was made of.
pub struct Seen {
    pub role: Option<Role>,
    pub secret_ref: Option<String>,
    pub image: Option<String>,
    pub deadline: i64,
    pub spec: CheckSpec,
}

pub struct FakeJobs {
    pub plays: Mutex<Plays>,
    pub seen: Mutex<Vec<Seen>>,
    jobs: Mutex<HashMap<String, JobObservation>>,
    catalog: Arc<PgArtifactCatalog>,
    store: Arc<PvcStore>,
    clock: Arc<ManualClock>,
}

impl FakeJobs {
    pub fn new(
        catalog: Arc<PgArtifactCatalog>,
        store: Arc<PvcStore>,
        clock: Arc<ManualClock>,
    ) -> Self {
        Self {
            plays: Mutex::new(Plays::Passes),
            seen: Mutex::default(),
            jobs: Mutex::default(),
            catalog,
            store,
            clock,
        }
    }

    async fn upload(&self, spec: &CheckSpec, tamper: bool) {
        let mut results: Vec<CheckResult> = spec
            .commands
            .iter()
            .map(|command| CheckResult {
                command: command.clone(),
                exit_kind: ExitKind::Ok,
                exit_code: Some(0),
                duration_ms: 1,
                stdout_tail: String::new(),
                stderr_tail: String::new(),
                skipped_tests: Vec::new(),
            })
            .collect();
        if tamper {
            results[0].command = "true".to_owned();
        }
        let report = CheckReport {
            environment: "what-the-job-says".to_owned(),
            results,
        };
        let meta = NewArtifact {
            project_id: spec.project_id,
            run_id: spec.run_id,
            step_id: Some(spec.step_id),
            attempt_id: Some(spec.attempt_id),
            name: "check-report.json".to_owned(),
            media_type: REPORT_TYPE.to_owned(),
            created_by: Actor::Machine("fake-check-job".to_owned()),
        };
        let limits = PutLimits {
            max_bytes: 8 * 1024 * 1024,
            expected_sha256: None,
        };
        let bytes = serde_json::to_vec(&report).expect("report JSON");
        let body = Box::pin(stream::iter([Ok(Bytes::from(bytes))]));
        artifacts::upload(
            self.catalog.as_ref(),
            self.store.as_ref(),
            self.clock.as_ref(),
            meta,
            body,
            limits,
        )
        .await
        .expect("upload the report");
    }

    fn observation(&self, plays: Plays) -> JobObservation {
        let created = self.clock.now() - TimeDelta::hours(1);
        let condition = match plays {
            Plays::PullFails => None,
            Plays::Deadline => Some(JobCondition::Failed {
                reason: "DeadlineExceeded".to_owned(),
            }),
            _ => Some(JobCondition::Complete),
        };
        let pulling = plays == Plays::PullFails;
        JobObservation {
            created_at: created,
            condition,
            pod: Some(PodObservation {
                created_at: created,
                evicted: false,
                waiting_reason: pulling.then(|| "ImagePullBackOff".to_owned()),
                terminated: (!pulling).then_some(Terminated {
                    exit_code: 0,
                    reason: None,
                    message: None,
                }),
            }),
        }
    }
}

#[async_trait]
impl JobCluster for FakeJobs {
    fn namespace(&self) -> &str {
        "olympus-agents"
    }

    async fn create(&self, spec: &JobSpec) -> Result<(), ClusterError> {
        let checks: CheckSpec = serde_json::from_slice(&spec.envelope).expect("a check spec");
        let plays = *self.plays.lock().expect("plays");
        if matches!(plays, Plays::Passes | Plays::Tampers) {
            self.upload(&checks, plays == Plays::Tampers).await;
        }
        let name = job_name(spec.attempt_id);
        let observed = self.observation(plays);
        self.jobs.lock().expect("jobs").insert(name, observed);
        self.seen.lock().expect("seen").push(Seen {
            role: spec.role,
            secret_ref: spec.secret_ref.clone(),
            image: spec.image.clone(),
            deadline: spec.active_deadline_seconds,
            spec: checks,
        });
        Ok(())
    }

    async fn observe(&self, job_name: &str) -> Result<Option<JobObservation>, ClusterError> {
        Ok(self.jobs.lock().expect("jobs").get(job_name).cloned())
    }

    async fn delete(&self, job_name: &str) -> Result<(), ClusterError> {
        self.jobs.lock().expect("jobs").remove(job_name);
        Ok(())
    }

    async fn job_names(&self) -> Result<Vec<String>, ClusterError> {
        Ok(self.jobs.lock().expect("jobs").keys().cloned().collect())
    }
}
