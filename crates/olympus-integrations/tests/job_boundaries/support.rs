//! The database, the clock and the claims that every test of this binary shares.

use std::{
    future::Future,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{DateTime, TimeDelta, Utc};
use olympus_app::{
    agent_jobs::{
        JobEnd, JobPace, JobRunner,
        ports::{
            JobAdmin, JobCluster, JobLedger, JobRequest, JobRow, JobSpec, NewGrant, Reservation,
        },
    },
    execution::{Claim, WorkQueue},
};
use olympus_domain::{
    agent_contract::TaskEnvelope,
    agent_jobs::{active_deadline_seconds, token_expiry},
    agent_token::{AgentTokenKey, mint_agent_token},
    clock::Clock,
    domain::actor::Actor,
    ids::{AttemptId, ProjectId, StepId},
    storage::claims::ClaimConfig,
    workflow::roles::Role,
};
use olympus_integrations::kubernetes::{AgentJobSettings, KubeJobCluster};
use olympus_postgres::{
    PgExecution,
    agent_jobs::{PgJobAdmin, PgJobLedger},
};
use olympus_testkit::{ManualClock, TestDb, fixtures::insert_ready_steps, new_id};
use serde_json::Value;
use tempfile::TempDir;
use uuid::Uuid;

use crate::fake_cluster::{Call, FakeCluster};

pub const NAMESPACE: &str = "olympus-agents";
pub const IMAGE: &str = "ghcr.io/heliospersonal/olympus-agent@sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
/// The seconds that end every lease of `ClaimConfig::default()`.
pub const PAST_THE_LEASE: i64 = 31;

pub fn start() -> DateTime<Utc> {
    "2026-12-14T10:00:00Z".parse().expect("test instant")
}

pub fn actor() -> Actor {
    Actor::Orchestrator("t4-test".to_owned())
}

fn token_key() -> AgentTokenKey {
    AgentTokenKey::from_base64(&STANDARD.encode([42; 32])).expect("a 32 byte key")
}

pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

pub fn fixture(name: &str) -> Value {
    let path = fixtures().join("agent-jobs").join(name);
    serde_json::from_slice(&std::fs::read(&path).expect("read a fixture")).expect("fixture JSON")
}

pub fn outcome_case(name: &str) -> Value {
    fixture(&format!("outcomes/{name}.json"))
}

pub fn settings() -> AgentJobSettings {
    AgentJobSettings {
        namespace: NAMESPACE.to_owned(),
        image: IMAGE.to_owned(),
        job_ttl_seconds: 3_600,
        api_url: "http://olympus-api.olympus.svc.cluster.local:8080".to_owned(),
        api_ip: "10.43.0.50".parse().expect("IPv4"),
        proxy_ip: "10.43.0.51".parse().expect("IPv4"),
        proxy_port: 3_128,
    }
}

/// Waits for something that the code under test does on its own.
pub async fn wait_until(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    while !condition() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for {what}"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// `finished:<label>`, `denied:<label>` or `deferred:<reason>`.
pub fn describe(end: &JobEnd) -> String {
    match end {
        JobEnd::Finished(outcome) => format!("finished:{}", outcome.label()),
        JobEnd::Denied(denied) => format!("denied:{}", denied.label()),
        JobEnd::Deferred(reason) => format!("deferred:{}", reason.as_str()),
    }
}

pub fn held(reservation: Reservation) -> JobRow {
    match reservation {
        Reservation::Held(row) => row,
        Reservation::Previous(_) => panic!("an earlier Job of the step is open"),
        Reservation::NoCapacity => panic!("no free account"),
        Reservation::QuotaParked(until) => panic!("the account is parked until {until}"),
        Reservation::AccountExpired => panic!("the account is expired"),
        Reservation::Denied(denied) => panic!("denied: {}", denied.label()),
        Reservation::LeaseLost => panic!("the lease is lost"),
    }
}

pub fn request<'a>(claim: &'a Claim, grant_id: Uuid, envelope: &'a TaskEnvelope) -> JobRequest<'a> {
    JobRequest {
        claim,
        grant_id,
        envelope,
    }
}

/// What the runner builds from a held row, for the tests that play its steps themselves.
pub fn job_spec(
    row: &JobRow,
    claim: &Claim,
    envelope: &TaskEnvelope,
    now: DateTime<Utc>,
) -> JobSpec {
    let deadline = active_deadline_seconds(envelope.budget.max_wall_ms);
    JobSpec {
        attempt_id: claim.attempt_id,
        project_id: claim.project_id,
        run_id: claim.run_id,
        role: Some(envelope.role),
        operation_key: row.operation_key.clone(),
        secret_ref: row.secret_ref.clone(),
        image: None,
        egress_revision: row.egress_revision,
        active_deadline_seconds: deadline,
        envelope: serde_json::to_vec(envelope).expect("envelope JSON"),
        token: mint_agent_token(
            token_key().as_bytes(),
            claim.attempt_id,
            claim.fencing_token,
            token_expiry(now, deadline),
        ),
    }
}

pub fn count_calls(calls: &[Call], method: &str, path_end: &str) -> usize {
    calls.iter().filter(|c| c.is(method, path_end)).count()
}

/// The index of the first call from `from` on that matches.
pub fn position(calls: &[Call], from: usize, matches: impl Fn(&Call) -> bool) -> usize {
    let found = calls.iter().skip(from).position(matches);
    from + found.unwrap_or_else(|| panic!("no such call after {from} in {calls:#?}"))
}

/// One database, one clock, one fake cluster and the claims of two projects.
pub struct World {
    pub db: TestDb,
    pub clock: Arc<ManualClock>,
    pub cluster: FakeCluster,
    /// The two claimed steps of each project.
    pub claims: [[Claim; 2]; 2],
    scratch: TempDir,
}

impl World {
    /// Without grants, allowlists and accounts.
    pub async fn bare() -> Self {
        let db = TestDb::fresh().await;
        let clock = Arc::new(ManualClock::new(start()));
        let mut projects = Vec::new();
        for _ in 0..2 {
            let steps = insert_ready_steps(&db, 2, start()).await;
            projects.push([
                claim_step(&db, &clock, steps[0]).await,
                claim_step(&db, &clock, steps[1]).await,
            ]);
        }
        let [first, second]: [[Claim; 2]; 2] = projects.try_into().expect("two projects");
        Self {
            cluster: FakeCluster::start(clock.clone()).await,
            db,
            clock,
            claims: [first, second],
            scratch: TempDir::new().expect("scratch directory"),
        }
    }

    /// Both projects have a grant, a developer allowlist and the account `main-<index>`.
    pub async fn ready() -> (Self, [Uuid; 2]) {
        let world = Self::bare().await;
        let mut grants = Vec::new();
        for (index, account) in ["main-0", "main-1"].into_iter().enumerate() {
            grants.push(world.open(world.claims[index][0].project_id, account).await);
        }
        let grants = grants.try_into().expect("two grants");
        (world, grants)
    }

    pub fn ledger(&self) -> Arc<PgJobLedger> {
        Arc::new(PgJobLedger::new(self.db.app.clone(), self.clock.clone()))
    }

    pub fn admin(&self) -> PgJobAdmin {
        PgJobAdmin::new(self.db.app.clone(), self.clock.clone())
    }

    pub fn execution(&self) -> PgExecution {
        PgExecution::new(self.db.app.clone(), self.clock.clone())
    }

    /// A new client of `cluster`.
    pub fn client_of(&self, cluster: &FakeCluster) -> Arc<KubeJobCluster> {
        let connection = cluster.connection(self.scratch.path());
        Arc::new(KubeJobCluster::new(connection, settings()).expect("a cluster client"))
    }

    pub fn client(&self) -> Arc<KubeJobCluster> {
        self.client_of(&self.cluster)
    }

    /// A new runner with its own ledger and client.
    pub fn runner_of(&self, cluster: &FakeCluster) -> JobRunner {
        let ledger: Arc<dyn JobLedger> = self.ledger();
        let client: Arc<dyn JobCluster> = self.client_of(cluster);
        JobRunner::new(ledger, client, self.clock.clone(), token_key(), actor()).with_pace(
            JobPace {
                poll: Duration::from_millis(10),
                submit_tries: 3,
                gone_polls: 20,
            },
        )
    }

    pub fn runner(&self) -> JobRunner {
        self.runner_of(&self.cluster)
    }

    pub fn advance(&self, seconds: i64) {
        self.clock.advance(TimeDelta::seconds(seconds));
    }

    /// The developer envelope of `claim`.
    pub fn envelope(&self, claim: &Claim) -> TaskEnvelope {
        let path = fixtures().join("agent-clients/envelopes/agent_developer.json");
        let mut envelope: TaskEnvelope =
            serde_json::from_slice(&std::fs::read(path).expect("read the envelope"))
                .expect("the fixture is an envelope");
        envelope.project_id = claim.project_id;
        envelope.run_id = claim.run_id;
        envelope.step_id = claim.step_id;
        envelope.attempt_id = claim.attempt_id;
        envelope.node_key = claim.node_key.clone();
        envelope.iteration = claim.iteration;
        envelope.deadline = self.clock.now() + TimeDelta::hours(2);
        envelope
    }

    /// A developer and QA grant that ends in one hour.
    pub fn new_grant(&self, project: ProjectId) -> NewGrant {
        NewGrant {
            project_id: project,
            namespace: NAMESPACE.to_owned(),
            roles: vec![Role::Developer, Role::Qa],
            expires_at: self.clock.now() + TimeDelta::hours(1),
        }
    }

    pub async fn grant(&self, new: NewGrant) -> Uuid {
        let issued = self.admin().issue_grant(&actor(), new).await;
        issued.expect("issue a grant")
    }

    pub async fn allow(&self, project: ProjectId, role: Role) -> i32 {
        let hosts = vec!["api.anthropic.com".to_owned()];
        let published = self
            .admin()
            .publish_allowlist(&actor(), project, role, hosts)
            .await;
        published.expect("publish an allowlist")
    }

    pub async fn account(&self, project: ProjectId, name: &str) -> Uuid {
        self.insert_account(project, name, &format!("olympus-provider-{name}"), 1)
            .await
            .expect("insert an account")
    }

    pub async fn insert_account(
        &self,
        project: ProjectId,
        name: &str,
        secret_ref: &str,
        limit: i32,
    ) -> Result<Uuid, sqlx::Error> {
        let id = new_id();
        sqlx::query(
            "INSERT INTO olympus.provider_account (id, project_id, name, client, billing_mode, \
             concurrency_limit, secret_ref, created_at, updated_at) \
             VALUES ($1, $2, $3, 'claude_code', 'subscription', $4, $5, $6, $6)",
        )
        .bind(id)
        .bind(project.as_uuid())
        .bind(name)
        .bind(limit)
        .bind(secret_ref)
        .bind(self.clock.now())
        .execute(&self.db.admin)
        .await
        .map(|_| id)
    }

    /// Grants a project what a Job needs and returns the grant.
    pub async fn open(&self, project: ProjectId, account: &str) -> Uuid {
        self.account(project, account).await;
        self.allow(project, Role::Developer).await;
        self.grant(self.new_grant(project)).await
    }

    /// Ends every expired claim and claims `step` again.
    pub async fn claim_again(&self, step: StepId) -> Claim {
        self.reclaim().await;
        claim_step(&self.db, &self.clock, step).await
    }

    pub async fn reclaim(&self) {
        self.execution()
            .reclaim_expired("t4-test", &ClaimConfig::default())
            .await
            .expect("reclaim");
    }

    /// `(state, outcome)` of the Job row of an attempt.
    pub async fn row(&self, attempt: AttemptId) -> Option<(String, Option<String>)> {
        sqlx::query_as("SELECT state, outcome FROM olympus.agent_job WHERE attempt_id = $1")
            .bind(attempt.as_uuid())
            .fetch_optional(&self.db.admin)
            .await
            .expect("read the Job row")
    }

    pub async fn assert_finished(&self, attempt: AttemptId, outcome: &str) {
        let expected = ("finished".to_owned(), Some(outcome.to_owned()));
        assert_eq!(self.row(attempt).await, Some(expected));
    }

    /// The payloads of an audit event, oldest first.
    pub async fn audits(&self, event: &str) -> Vec<Value> {
        sqlx::query_scalar(
            "SELECT payload FROM olympus.audit_event WHERE event_name = $1 ORDER BY seq",
        )
        .bind(event)
        .fetch_all(&self.db.admin)
        .await
        .expect("read the audit events")
    }

    pub async fn count(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sql)
            .fetch_one(&self.db.admin)
            .await
            .expect("count rows")
    }
}

/// Claims steps until `step` comes. Steps that another test part needs are claimed first.
pub async fn claim_step(db: &TestDb, clock: &Arc<ManualClock>, step: StepId) -> Claim {
    let queue = PgExecution::new(db.app.clone(), clock.clone());
    for _ in 0..100 {
        let claim = queue
            .claim_next("t4-test", &ClaimConfig::default())
            .await
            .expect("claim")
            .expect("a ready step");
        if claim.step_id == step {
            return claim;
        }
    }
    panic!("the step was not claimed");
}

/// Runs `request` while `meanwhile` plays the cluster.
pub async fn run_while(
    runner: &JobRunner,
    request: &JobRequest<'_>,
    meanwhile: impl Future<Output = ()>,
) -> JobEnd {
    let both = async { tokio::join!(runner.run(request), meanwhile) };
    let (end, ()) = tokio::time::timeout(Duration::from_secs(30), both)
        .await
        .expect("the run ends");
    end.expect("the ledger works")
}

/// Waits until the Job of `claim` and its Secret exist, then puts it into the state of a case.
pub async fn settle(cluster: &FakeCluster, claim: &Claim, case: &str) {
    let name = submitted(cluster, claim).await;
    cluster.apply(&name, &outcome_case(case));
}

/// Waits until the Job of `claim` and its Secret exist and returns the name of the Job.
pub async fn submitted(cluster: &FakeCluster, claim: &Claim) -> String {
    let secret = olympus_domain::agent_jobs::attempt_secret_name(claim.attempt_id);
    wait_until("the Job and its Secret", || {
        let secrets = cluster.secrets();
        secrets
            .iter()
            .any(|s| s["metadata"]["name"] == secret.as_str())
    })
    .await;
    olympus_domain::agent_jobs::job_name(claim.attempt_id)
}
