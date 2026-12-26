//! AC-09 quota parking, account reservation, the charge of a closed Job, reactivation, the token
//! budget and quota-parked time (agent-delivery T9). One real run per test on a disposable PostgreSQL and a manual clock.
//! There is no cluster, no provider call and no real credential.

// reason: test code reads the fixture through std
#![allow(clippy::disallowed_methods)]

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use async_trait::async_trait;
use chrono::{DateTime, TimeDelta, Utc};
use olympus_app::{
    agent_jobs::{
        JobEnd, JobPace, JobRunner,
        ports::{
            ClusterError, DeferReason, JobAdmin, JobCluster, JobLedger, JobLedgerError, JobRequest,
            JobRow, JobSpec, JobState, NewGrant, Reservation, job_ids,
        },
    },
    delivery::ports::AgentLedger,
    execution::{Claim, StepEngine, WorkQueue},
    profiles::RoleProfiles,
    usage::{
        AttemptUsage, NewProviderAccount, ProviderAdmin, ProviderAdminError, TokenGate, UsageLedger,
    },
};
use olympus_domain::{
    agent_contract::{AdapterFailure, ClientKind, Effort, TaskEnvelope, ToolName, Usage},
    agent_jobs::{AttemptOutcome, JobCondition, JobObservation},
    agent_token::AgentTokenKey,
    clock::Clock,
    domain::actor::Actor,
    ids::{AttemptId, MemberId, ProjectId, RunId},
    profiles::{FailoverPolicy, NewProfile, ProfileBudget},
    storage::claims::{ClaimConfig, ClaimRef},
    workflow::{
        graph::WorkflowGraph,
        roles::Role,
        step_result::{CommitOutcome, StepReceipt, StepResult},
    },
};
use olympus_postgres::{
    PgExecution,
    agent_jobs::{PgJobAdmin, PgJobLedger},
    delivery::PgDeliveryLedger,
    profiles::PgRoleProfiles,
    usage::{PgProviderAccounts, PgUsageLedger},
    workflow::{
        retry::{resume_auth_expired, resume_parked_run},
        revisions::publish_revision,
        start_run::{RequestKey, StartRunCommand, start_run},
        timers::fire_due,
    },
};
use olympus_testkit::{ManualClock, TestDb, fixtures};
use serde_json::{Value, json};
use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;

const SLUG: &str = "usage";
const NAMESPACE: &str = "olympus-agents";
const HOUR: i64 = 3_600;

fn start() -> DateTime<Utc> {
    "2026-12-14T10:00:00Z".parse().expect("test instant")
}

fn owner() -> Actor {
    Actor::Machine("olympus-admin".into())
}

fn worker() -> Actor {
    Actor::Orchestrator("t9-test".into())
}

fn quota(reset_at: Option<DateTime<Utc>>) -> AttemptOutcome {
    AttemptOutcome::Adapter(AdapterFailure::QuotaExhausted { reset_at })
}

/// `(status, status_reason, attempt_count, max_attempts)` of a step.
type StepState = (String, Option<String>, i32, i32);

fn parked(attempts: i32, max_attempts: i32) -> StepState {
    (
        "blocked".into(),
        Some("quota_exhausted".into()),
        attempts,
        max_attempts,
    )
}

struct World {
    db: TestDb,
    clock: Arc<ManualClock>,
    engine: PgExecution,
    ledger: Arc<PgJobLedger>,
    accounts: PgProviderAccounts,
    project: ProjectId,
    run: RunId,
    grant: Uuid,
}

impl World {
    /// A running run whose `root` is done and whose `agents` steps `s0..` are ready.
    async fn new(agents: usize) -> Self {
        let mut db = TestDb::fresh().await;
        db.migrator.close().await;
        db.app.close().await;
        db.app = PgPoolOptions::new()
            .max_connections(4)
            .idle_timeout(Duration::from_millis(200))
            .acquire_timeout(Duration::from_secs(120))
            .connect(&db.url_for("olympus_app", &db.name))
            .await
            .expect("connect the application pool");
        let clock = Arc::new(ManualClock::new(start()));
        let project = fixtures::insert_project(&db, SLUG).await;

        let node =
            |key: &str| json!({"key":key,"kind":"agent","title":key,"role":null,"config":{}});
        let keys: Vec<String> = (0..agents).map(|index| format!("s{index}")).collect();
        let nodes: Vec<Value> = std::iter::once(node("root"))
            .chain(keys.iter().map(|key| node(key)))
            .collect();
        let edges: Vec<Value> = keys
            .iter()
            .map(|key| json!({"from":"root","to":key,"kind":"next","max_iterations":null}))
            .collect();
        let graph: WorkflowGraph =
            serde_json::from_value(json!({"schema_version":1,"nodes":nodes,"edges":edges}))
                .expect("the graph deserializes");
        publish_revision(
            &db.app,
            clock.as_ref(),
            project,
            "w",
            &graph,
            &Actor::System,
        )
        .await
        .expect("publish the graph");
        let run = new_run(&db, &clock, project, "T-1").await;

        let admin = PgJobAdmin::new(db.app.clone(), clock.clone());
        let grant = admin
            .issue_grant(
                &owner(),
                NewGrant {
                    project_id: project,
                    namespace: NAMESPACE.into(),
                    roles: vec![Role::Developer],
                    expires_at: start() + TimeDelta::days(1),
                },
            )
            .await
            .expect("issue a grant");
        admin
            .publish_allowlist(
                &owner(),
                project,
                Role::Developer,
                vec!["api.anthropic.com".into()],
            )
            .await
            .expect("publish an allowlist");

        let world = Self {
            engine: PgExecution::new(db.app.clone(), clock.clone()),
            ledger: Arc::new(PgJobLedger::new(db.app.clone(), clock.clone())),
            accounts: PgProviderAccounts::new(db.app.clone(), clock.clone()),
            db,
            clock,
            project,
            run,
            grant,
        };
        let root = world.claim().await;
        assert_eq!(root.node_key, "root");
        world.commit(&root, StepResult::Succeeded).await;
        world
    }

    async fn account(&self, name: &str, fee: Option<u64>) -> Uuid {
        let new = NewProviderAccount {
            name: name.into(),
            secret_ref: format!("olympus-provider-{name}"),
            monthly_fee_usd_micros: fee,
        };
        let registered = self
            .accounts
            .register(&owner(), SLUG, new)
            .await
            .expect("register an account");
        assert!(registered.created);
        assert_eq!(registered.project_id, self.project);
        registered.account_id
    }

    async fn claim(&self) -> Claim {
        self.engine
            .claim_next("t9-test", &ClaimConfig::default())
            .await
            .expect("claim")
            .expect("a ready step")
    }

    /// Claims every ready step, keyed by node.
    async fn claim_all(&self) -> BTreeMap<String, Claim> {
        let mut claims = BTreeMap::new();
        while let Some(claim) = self
            .engine
            .claim_next("t9-test", &ClaimConfig::default())
            .await
            .expect("claim")
        {
            claims.insert(claim.node_key.clone(), claim);
        }
        claims
    }

    fn envelope(&self, claim: &Claim) -> TaskEnvelope {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/agent-clients/envelopes/agent_developer.json"
        );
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

    async fn reserve(&self, claim: &Claim) -> Reservation {
        let envelope = self.envelope(claim);
        let request = JobRequest {
            claim,
            grant_id: self.grant,
            envelope: &envelope,
        };
        self.ledger
            .reserve(&owner(), &request, NAMESPACE)
            .await
            .expect("reserve")
    }

    async fn hold(&self, claim: &Claim) -> JobRow {
        match self.reserve(claim).await {
            Reservation::Held(row) => row,
            other => panic!("no account is held: {other:?}"),
        }
    }

    /// Reserves and submits the Job; returns the Secret name of its account.
    async fn submit(&self, claim: &Claim) -> String {
        let row = self.hold(claim).await;
        self.set_state(claim, JobState::Submitted).await;
        row.secret_ref.expect("an agent Job has an account")
    }

    async fn set_state(&self, claim: &Claim, state: JobState) {
        self.ledger
            .set_state(claim.attempt_id, state)
            .await
            .expect("set the Job state");
    }

    async fn finish(&self, claim: &Claim, outcome: &AttemptOutcome) {
        self.ledger
            .finish(&worker(), claim.attempt_id, outcome)
            .await
            .expect("finish the Job");
    }

    /// A submitted Job that ends with `outcome`.
    async fn job(&self, claim: &Claim, outcome: &AttemptOutcome) -> String {
        let secret = self.submit(claim).await;
        self.finish(claim, outcome).await;
        secret
    }

    async fn commit(&self, claim: &Claim, result: StepResult) -> CommitOutcome {
        let receipt = StepReceipt {
            claim: ClaimRef {
                step_id: claim.step_id,
                fencing_token: claim.fencing_token,
            },
            result,
            artifacts: vec![],
            detail: json!({}),
        };
        self.engine
            .commit_result(&worker(), receipt)
            .await
            .expect("commit")
    }

    /// Runs the runner against a cluster that must not be called.
    async fn run_without_a_job(&self, claim: &Claim) -> JobEnd {
        let cluster = Arc::new(FakeCluster::refusing());
        let envelope = self.envelope(claim);
        let request = JobRequest {
            claim,
            grant_id: self.grant,
            envelope: &envelope,
        };
        let end = self.runner(cluster.clone()).run(&request).await;
        assert!(cluster.states_at_create().is_empty(), "a Job was created");
        end.expect("the runner")
    }

    fn runner(&self, cluster: Arc<FakeCluster>) -> JobRunner {
        let key = AgentTokenKey::from_base64("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=")
            .expect("a 32 byte key");
        JobRunner::new(
            self.ledger.clone(),
            cluster,
            self.clock.clone(),
            key,
            worker(),
        )
        .with_pace(JobPace {
            poll: Duration::from_millis(10),
            submit_tries: 1,
            gone_polls: 2,
        })
    }

    fn advance(&self, seconds: i64) {
        self.clock.advance(TimeDelta::seconds(seconds));
    }

    async fn fire(&self) -> usize {
        fire_due(&self.db.app, self.clock.as_ref(), 100)
            .await
            .expect("fire the due timers")
            .len()
    }

    async fn step(&self, claim: &Claim) -> StepState {
        sqlx::query_as(
            "SELECT status::text,status_reason,attempt_count,max_attempts \
             FROM olympus.step WHERE id=$1",
        )
        .bind(claim.step_id.as_uuid())
        .fetch_one(&self.db.admin)
        .await
        .expect("read the step")
    }

    async fn run_state(&self, run: RunId) -> (String, Option<String>) {
        sqlx::query_as("SELECT status::text,status_reason FROM olympus.run WHERE id=$1")
            .bind(run.as_uuid())
            .fetch_one(&self.db.admin)
            .await
            .expect("read the run")
    }

    /// `(state, due_at)` of the retry timers of a step, oldest first.
    async fn timers(&self, claim: &Claim) -> Vec<(String, DateTime<Utc>)> {
        sqlx::query_as(
            "SELECT state::text,due_at FROM olympus.timer \
             WHERE step_id=$1 AND kind='retry' ORDER BY created_at,due_at",
        )
        .bind(claim.step_id.as_uuid())
        .fetch_all(&self.db.admin)
        .await
        .expect("read the timers")
    }

    async fn pending_due(&self, claim: &Claim) -> DateTime<Utc> {
        let pending: Vec<DateTime<Utc>> = self
            .timers(claim)
            .await
            .into_iter()
            .filter(|(state, _)| state == "pending")
            .map(|(_, due)| due)
            .collect();
        assert_eq!(pending.len(), 1, "one pending timer");
        pending[0]
    }

    /// `(status, quota_reset_at)` of an account.
    async fn account_state(&self, name: &str) -> (String, Option<DateTime<Utc>>) {
        sqlx::query_as("SELECT status,quota_reset_at FROM olympus.provider_account WHERE name=$1")
            .bind(name)
            .fetch_one(&self.db.admin)
            .await
            .expect("read the account")
    }

    async fn count(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sql)
            .fetch_one(&self.db.admin)
            .await
            .expect("count rows")
    }

    async fn job_rows(&self, claim: &Claim) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM olympus.agent_job WHERE attempt_id=$1")
            .bind(claim.attempt_id.as_uuid())
            .fetch_one(&self.db.admin)
            .await
            .expect("count the Job rows")
    }

    /// `(run_id, role, elapsed_ms, share_usd_micros, exhaustion)` of the charge of an attempt.
    async fn charge(&self, claim: &Claim) -> Option<Charge> {
        sqlx::query_as(
            "SELECT run_id,role,elapsed_ms,share_usd_micros,exhaustion \
             FROM olympus.job_charge WHERE attempt_id=$1 AND project_id=$2",
        )
        .bind(claim.attempt_id.as_uuid())
        .bind(self.project.as_uuid())
        .fetch_optional(&self.db.admin)
        .await
        .expect("read the charge")
    }

    fn charged(&self, elapsed_ms: i64, share: Option<i64>, exhaustion: Option<&str>) -> Charge {
        (
            self.run.as_uuid(),
            "developer".into(),
            elapsed_ms,
            share,
            exhaustion.map(str::to_owned),
        )
    }
}

type Charge = (Uuid, String, i64, Option<i64>, Option<String>);

async fn new_run(db: &TestDb, clock: &Arc<ManualClock>, project: ProjectId, key: &str) -> RunId {
    let task = fixtures::insert_task(db, project, key, "Task").await;
    let command = StartRunCommand {
        project_id: project,
        request_key: RequestKey::try_from(key).expect("a request key"),
        task_id: task.id,
        expected_task_revision: 1,
        workflow_key: "w".into(),
        expected_workflow_revision: None,
        source_revision: "a".repeat(40),
        role_policy: serde_json::from_value(json!({"schema_version":1,"roles":{}}))
            .expect("parse the role policy"),
        budget: serde_json::from_value(json!({"schema_version":1,"max_wall_clock_ms":7200000,"max_attempts_per_step":3,"max_cost_usd_micros":null}))
            .expect("parse the budget"),
        route: serde_json::from_value(json!({"schema_version":1,"kind":"production_only","targets":["production"]}))
            .expect("parse the route"),
        actor: Actor::System,
    };
    start_run(&db.app, clock.as_ref(), command)
        .await
        .expect("start the run")
        .run
        .id
}

/// A cluster that accepts every Job and reports it complete, or must not be called at all.
struct FakeCluster {
    db: Option<sqlx::PgPool>,
    clock: Option<Arc<ManualClock>>,
    states: Mutex<Vec<String>>,
    /// Every create is refused and no Job exists.
    out_of_quota: bool,
}

impl FakeCluster {
    fn refusing() -> Self {
        Self {
            db: None,
            clock: None,
            states: Mutex::new(Vec::new()),
            out_of_quota: false,
        }
    }

    fn completing(world: &World) -> Self {
        Self {
            db: Some(world.db.admin.clone()),
            clock: Some(world.clock.clone()),
            states: Mutex::new(Vec::new()),
            out_of_quota: false,
        }
    }

    fn out_of_quota(world: &World) -> Self {
        Self {
            out_of_quota: true,
            ..Self::completing(world)
        }
    }

    /// The state of the Job row each time a create was received.
    fn states_at_create(&self) -> Vec<String> {
        self.states.lock().expect("lock").clone()
    }
}

#[async_trait]
impl JobCluster for FakeCluster {
    fn namespace(&self) -> &str {
        NAMESPACE
    }

    async fn create(&self, spec: &JobSpec) -> Result<(), ClusterError> {
        let db = self.db.as_ref().expect("no Job is expected");
        let state: String =
            sqlx::query_scalar("SELECT state FROM olympus.agent_job WHERE attempt_id=$1")
                .bind(spec.attempt_id.as_uuid())
                .fetch_one(db)
                .await
                .expect("the row is written before the Job");
        self.states.lock().expect("lock").push(state);
        if self.out_of_quota {
            return Err(ClusterError::Quota);
        }
        Ok(())
    }

    async fn observe(&self, _: &str) -> Result<Option<JobObservation>, ClusterError> {
        if self.out_of_quota {
            return Ok(None);
        }
        let now = self.clock.as_ref().expect("no Job is expected").now();
        Ok(Some(JobObservation {
            created_at: now,
            condition: Some(JobCondition::Complete),
            pod: None,
        }))
    }

    async fn delete(&self, _: &str) -> Result<(), ClusterError> {
        Ok(())
    }

    async fn job_names(&self) -> Result<Vec<String>, ClusterError> {
        Ok(Vec::new())
    }
}

#[tokio::test]
async fn parked_account_starts_no_job() {
    let world = World::new(2).await;
    world.account("a", None).await;
    let claims = world.claim_all().await;
    let reset = start() + TimeDelta::hours(2);
    world.job(&claims["s0"], &quota(Some(reset))).await;
    assert_eq!(
        world.account_state("a").await,
        ("active".into(), Some(reset))
    );

    let second = &claims["s1"];
    let reservation = world.reserve(second).await;
    assert!(
        matches!(reservation, Reservation::QuotaParked(at) if at == reset),
        "{reservation:?}"
    );
    let end = world.run_without_a_job(second).await;
    assert_eq!(end, JobEnd::Finished(quota(Some(reset))));
    assert_eq!(world.job_rows(second).await, 0);
}

#[tokio::test]
async fn quota_parks_until_reset() {
    let world = World::new(1).await;
    world.account("a", None).await;
    let claim = world.claim().await;
    let reset = start() + TimeDelta::hours(2);
    let outcome = quota(Some(reset));
    world.job(&claim, &outcome).await;
    world.commit(&claim, outcome.step_result()).await;

    assert_eq!(world.step(&claim).await, parked(1, 4));
    let blocked = ("blocked".into(), Some("quota_exhausted".into()));
    assert_eq!(world.run_state(world.run).await, blocked);
    let due = world.pending_due(&claim).await;
    println!("quota_parks_until_reset: timer due_at {due}");
    assert_eq!(due, reset);

    world.advance(2 * HOUR - 1);
    assert_eq!(world.fire().await, 0, "one second early");
    assert_eq!(world.step(&claim).await.0, "blocked");
    world.advance(1);
    assert_eq!(world.fire().await, 1);
    assert_eq!(world.step(&claim).await.0, "ready");
    assert_eq!(world.run_state(world.run).await, ("running".into(), None));

    let again = world.claim().await;
    assert_eq!(again.attempt_no, 2);
    world.submit(&again).await;

    // Without a reported reset the account and the step wait the default.
    let outcome = quota(None);
    world.finish(&again, &outcome).await;
    let wait = world.clock.now() + TimeDelta::seconds(900);
    assert_eq!(
        world.account_state("a").await,
        ("active".into(), Some(wait))
    );
    world.commit(&again, outcome.step_result()).await;
    assert_eq!(world.step(&again).await, parked(2, 5));
    assert_eq!(world.pending_due(&again).await, wait);
}

#[tokio::test]
async fn quota_raises_stop_at_twenty() {
    let world = World::new(1).await;
    let result = quota(None).step_result();
    for park in 1..=21 {
        let claim = world.claim().await;
        world.commit(&claim, result.clone()).await;
        assert_eq!(
            world.step(&claim).await,
            parked(park, 3 + park.min(20)),
            "park {park}"
        );
        world.advance(900);
        assert_eq!(world.fire().await, 1, "park {park}");
    }
    let findings = "SELECT count(*) FROM olympus.finding WHERE kind='quota_parked'";
    assert_eq!(world.count(findings).await, 21);
}

#[tokio::test]
async fn reservation_park_uses_the_reset() {
    let world = World::new(3).await;
    world.account("a", None).await;
    world.account("b", None).await;
    let claims = world.claim_all().await;
    let (later, sooner) = (start() + TimeDelta::hours(3), start() + TimeDelta::hours(2));
    assert_eq!(world.submit(&claims["s0"]).await, "olympus-provider-a");
    assert_eq!(world.submit(&claims["s1"]).await, "olympus-provider-b");
    world.finish(&claims["s0"], &quota(Some(later))).await;
    world.finish(&claims["s1"], &quota(Some(sooner))).await;

    // Both are parked: the step waits for the one that comes back first.
    let third = &claims["s2"];
    let end = world.run_without_a_job(third).await;
    assert_eq!(end, JobEnd::Finished(quota(Some(sooner))));
    world.commit(third, end.step_result()).await;
    assert_eq!(world.step(third).await, parked(1, 4));
    assert_eq!(world.pending_due(third).await, sooner);
    assert_eq!(world.job_rows(third).await, 0);
}

#[tokio::test]
async fn park_after_passed_reset_waits_default() {
    let world = World::new(2).await;
    world.account("a", None).await;
    world.account("b", None).await;
    let claims = world.claim_all().await;
    let first = &claims["s0"];
    let outcome = quota(Some(start() + TimeDelta::seconds(10)));
    assert_eq!(world.submit(first).await, "olympus-provider-a");
    world.finish(first, &outcome).await;
    // The other account is parked until much later.
    let later = start() + TimeDelta::hours(2);
    assert_eq!(world.submit(&claims["s1"]).await, "olympus-provider-b");
    world.finish(&claims["s1"], &quota(Some(later))).await;

    world.advance(11);
    world.commit(first, outcome.step_result()).await;
    assert_eq!(
        world.pending_due(first).await,
        world.clock.now() + TimeDelta::seconds(900)
    );
}

#[tokio::test]
async fn duplicate_quota_commit_parks_once() {
    let world = World::new(1).await;
    world.account("a", None).await;
    let claim = world.claim().await;
    let outcome = quota(Some(start() + TimeDelta::hours(2)));
    world.job(&claim, &outcome).await;

    let first = world.commit(&claim, outcome.step_result()).await;
    assert!(
        matches!(first, CommitOutcome::Committed { .. }),
        "{first:?}"
    );
    let second = world.commit(&claim, outcome.step_result()).await;
    assert!(
        matches!(second, CommitOutcome::Duplicate { .. }),
        "{second:?}"
    );
    assert_eq!(world.step(&claim).await, parked(1, 4));
    assert_eq!(world.timers(&claim).await.len(), 1);
    let findings = "SELECT count(*) FROM olympus.finding WHERE kind='quota_parked'";
    assert_eq!(world.count(findings).await, 1);
}

/// Pins a developer profile that allows account failover to the attempt.
async fn allow_failover(world: &World, claim: &Claim) {
    let profiles = PgRoleProfiles::new(world.db.app.clone(), world.clock.clone());
    let profile = profiles
        .publish(
            &owner(),
            NewProfile {
                project_id: world.project,
                role: Role::Developer,
                profile_key: "developer_default".into(),
                client: ClientKind::ClaudeCode,
                model: "claude-sonnet-5".into(),
                effort: Some(Effort::Medium),
                instructions: "Work carefully.".into(),
                tools: vec![ToolName::Read],
                budget: ProfileBudget {
                    max_turns: 30,
                    max_tokens: None,
                    max_wall_ms: 600_000,
                    max_run_tokens: None,
                },
                failover: FailoverPolicy {
                    allow_account_failover: true,
                    allow_runtime_failover: false,
                },
            },
        )
        .await
        .unwrap_or_else(|_| panic!("publish the profile"));
    sqlx::query(
        "INSERT INTO olympus.attempt_pin (attempt_id,project_id,run_id,profile_id,\
         profile_revision,instructions_sha256,envelope_sha256,pinned_at) \
         VALUES ($1,$2,$3,$4,$5,decode(repeat('00',32),'hex'),decode(repeat('00',32),'hex'),$6)",
    )
    .bind(claim.attempt_id.as_uuid())
    .bind(world.project.as_uuid())
    .bind(world.run.as_uuid())
    .bind(profile.id)
    .bind(profile.revision)
    .bind(world.clock.now())
    .execute(&world.db.admin)
    .await
    .expect("pin the profile");
}

/// Parks the step on quota, waits for the reset and claims it again.
async fn park_and_retry(world: &World, claim: &Claim) -> Claim {
    let outcome = quota(Some(world.clock.now() + TimeDelta::hours(2)));
    world.finish(claim, &outcome).await;
    world.commit(claim, outcome.step_result()).await;
    world.advance(2 * HOUR);
    assert_eq!(world.fire().await, 1);
    let again = world.claim().await;
    assert_eq!(again.step_id, claim.step_id);
    again
}

#[tokio::test]
async fn quota_retry_stays_on_its_account() {
    let world = World::new(2).await;
    world.account("a", None).await;
    world.account("b", None).await;
    let claims = world.claim_all().await;
    let (other, step) = (&claims["s0"], &claims["s1"]);
    allow_failover(&world, step).await;
    assert_eq!(world.submit(other).await, "olympus-provider-a");
    assert_eq!(world.submit(step).await, "olympus-provider-b");
    world.finish(other, &AttemptOutcome::Succeeded).await;
    world.commit(other, StepResult::Succeeded).await;

    let again = park_and_retry(&world, step).await;
    allow_failover(&world, &again).await;
    // `a` is free and first by name, and the policy allows failover: the step still stays.
    assert_eq!(world.submit(&again).await, "olympus-provider-b");

    let outcome = quota(Some(world.clock.now() + TimeDelta::hours(2)));
    world.finish(&again, &outcome).await;
    world.commit(&again, outcome.step_result()).await;
    let due = world.pending_due(&again).await;
    let disabled = world
        .accounts
        .disable(&owner(), SLUG, "b")
        .await
        .expect("disable the account");
    assert!(disabled.changed);
    assert_eq!(world.account_state("b").await.0, "disabled");
    assert_eq!(
        world.pending_due(&again).await,
        due,
        "the park keeps its timer"
    );

    world.advance(2 * HOUR);
    assert_eq!(world.fire().await, 1);
    let last = world.claim().await;
    assert_eq!(world.submit(&last).await, "olympus-provider-a");
}

async fn history(world: &World, run: RunId) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM olympus.execution_history \
         WHERE run_id=$1 AND event_name='workflow.run.resumed'",
    )
    .bind(run.as_uuid())
    .fetch_one(&world.db.admin)
    .await
    .expect("count the events")
}

const REACTIVATED: &str =
    "SELECT count(*) FROM olympus.audit_event WHERE event_name='agent.account.reactivated'";

#[tokio::test]
async fn reactivate_resumes_auth_parked_runs() {
    let world = World::new(3).await;
    world.account("a", None).await;
    let expired = world.account("b", None).await;
    let claims = world.claim_all().await;
    let (quota_step, auth_step) = (&claims["s0"], &claims["s1"]);

    let outcome = quota(Some(start() + TimeDelta::hours(2)));
    world.job(quota_step, &outcome).await;
    world.commit(quota_step, outcome.step_result()).await;
    let auth = AttemptOutcome::Adapter(AdapterFailure::AuthExpired);
    assert_eq!(world.job(auth_step, &auth).await, "olympus-provider-b");
    world.commit(auth_step, auth.step_result()).await;
    assert_eq!(world.account_state("b").await.0, "auth_expired");
    let blocked = ("blocked".into(), Some("auth_expired".into()));
    assert_eq!(world.run_state(world.run).await, blocked);

    let reactivated = world
        .accounts
        .reactivate(&owner(), SLUG, "b")
        .await
        .expect("reactivate");
    assert_eq!(reactivated.account_id, expired);
    assert!(reactivated.changed);
    assert_eq!(reactivated.runs_resumed, 1);
    assert_eq!(world.account_state("b").await.0, "active");
    assert_eq!(world.run_state(world.run).await, ("running".into(), None));
    assert_eq!(world.step(auth_step).await.0, "ready");
    assert_eq!(world.step(auth_step).await.1, None);
    assert_eq!(
        world.step(quota_step).await,
        parked(1, 4),
        "it stays parked"
    );
    assert_eq!(world.timers(quota_step).await.len(), 1);
    assert_eq!(
        world.pending_due(quota_step).await,
        start() + TimeDelta::hours(2)
    );
    assert_eq!(history(&world, world.run).await, 1);
    assert_eq!(world.count(REACTIVATED).await, 1);

    let disabled = world
        .accounts
        .disable(&owner(), SLUG, "b")
        .await
        .expect("disable");
    assert!(disabled.changed);
    let refused = world.accounts.reactivate(&owner(), SLUG, "b").await;
    assert!(matches!(refused, Err(ProviderAdminError::Disabled)));
    assert_eq!(world.account_state("b").await.0, "disabled");
    let unknown = world.accounts.reactivate(&owner(), SLUG, "nobody").await;
    assert!(matches!(unknown, Err(ProviderAdminError::UnknownAccount)));
    let unknown = world.accounts.reactivate(&owner(), "nobody", "b").await;
    assert!(matches!(unknown, Err(ProviderAdminError::UnknownProject)));
    assert_eq!(world.count(REACTIVATED).await, 1);
}

#[tokio::test]
async fn reactivate_again_resumes_runs() {
    let world = World::new(1).await;
    world.account("a", None).await;
    let claim = world.claim().await;
    let auth = AttemptOutcome::Adapter(AdapterFailure::AuthExpired);
    world.job(&claim, &auth).await;
    world.commit(&claim, auth.step_result()).await;

    // A second run of the project parks on the same expired login.
    let second_run = new_run(&world.db, &world.clock, world.project, "T-2").await;
    let second = world.claim().await;
    assert_eq!(second.run_id, second_run);
    world.commit(&second, auth.step_result()).await;
    let blocked = ("blocked".into(), Some("auth_expired".into()));
    assert_eq!(world.run_state(second_run).await, blocked);

    // The command stopped after the account and before the runs.
    sqlx::query("UPDATE olympus.provider_account SET status='active'")
        .execute(&world.db.admin)
        .await
        .expect("reactivate the account only");

    let again = world
        .accounts
        .reactivate(&owner(), SLUG, "a")
        .await
        .expect("reactivate again");
    assert!(!again.changed);
    assert_eq!(again.runs_resumed, 2);
    for (run, claim) in [(world.run, &claim), (second_run, &second)] {
        assert_eq!(world.run_state(run).await, ("running".into(), None));
        assert_eq!(world.step(claim).await.0, "ready");
        assert_eq!(history(&world, run).await, 1);
    }

    let third = world
        .accounts
        .reactivate(&owner(), SLUG, "a")
        .await
        .expect("nothing is left");
    assert!(!third.changed);
    assert_eq!(third.runs_resumed, 0);
    assert_eq!(
        world.count(REACTIVATED).await,
        0,
        "the account did not change"
    );
}

#[tokio::test]
async fn close_charges_the_job() {
    let world = World::new(9).await;
    world.account("a", Some(30_000_000)).await;
    let elapsed: i64 = 2_592;
    let charged = |exhaustion| world.charged(2_592_000, Some(30_000), exhaustion);

    for (state, outcome, exhaustion) in [
        (JobState::Submitted, AttemptOutcome::Succeeded, None),
        (JobState::Uncertain, AttemptOutcome::Succeeded, None),
        (JobState::Submitted, quota(None), Some("quota")),
        (
            JobState::Uncertain,
            AttemptOutcome::Adapter(AdapterFailure::TurnLimit),
            Some("turns"),
        ),
        (
            JobState::Submitted,
            AttemptOutcome::DeadlineExceeded,
            Some("wall_time"),
        ),
    ] {
        let claim = world.claim().await;
        world.hold(&claim).await;
        world.set_state(&claim, state).await;
        world.advance(elapsed);
        world.finish(&claim, &outcome).await;
        assert_eq!(
            world.charge(&claim).await,
            Some(charged(exhaustion)),
            "{state:?} {outcome:?}"
        );
        if exhaustion == Some("quota") {
            // Let the parked account come back.
            world.advance(901);
        }
    }

    // No agent ran: never sent to the cluster, refused by it, or without an image.
    for (state, outcome) in [
        (None, AttemptOutcome::Deleted),
        (Some(JobState::Submitted), AttemptOutcome::Rejected),
        (Some(JobState::Submitted), AttemptOutcome::ImagePullFailed),
    ] {
        let claim = world.claim().await;
        world.hold(&claim).await;
        if let Some(state) = state {
            world.set_state(&claim, state).await;
        }
        world.advance(elapsed);
        world.finish(&claim, &outcome).await;
        assert_eq!(world.charge(&claim).await, None, "{outcome:?}");
    }

    // A late reaper does not inflate the share: 30 000 000 over 8 100 000 ms is 93 750.
    let claim = world.claim().await;
    world.submit(&claim).await;
    world.advance(20 * HOUR);
    world.finish(&claim, &AttemptOutcome::Deleted).await;
    assert_eq!(
        world.charge(&claim).await,
        Some(world.charged(8_100_000, Some(93_750), None))
    );

    // The runner records that a create was sent before it sends it. A second run gives it a
    // fresh claim.
    new_run(&world.db, &world.clock, world.project, "T-2").await;
    let claim = world.claim().await;
    assert_eq!(claim.node_key, "root");
    // The grant of the world is over by now.
    let grant = PgJobAdmin::new(world.db.app.clone(), world.clock.clone())
        .issue_grant(
            &owner(),
            NewGrant {
                project_id: world.project,
                namespace: NAMESPACE.into(),
                roles: vec![Role::Developer],
                expires_at: world.clock.now() + TimeDelta::days(1),
            },
        )
        .await
        .expect("issue a grant");
    let cluster = Arc::new(FakeCluster::completing(&world));
    let envelope = world.envelope(&claim);
    let request = JobRequest {
        claim: &claim,
        grant_id: grant,
        envelope: &envelope,
    };
    let end = world.runner(cluster.clone()).run(&request).await;
    assert_eq!(
        end.expect("the runner"),
        JobEnd::Finished(AttemptOutcome::Succeeded)
    );
    assert_eq!(cluster.states_at_create(), ["uncertain"]);
}

#[tokio::test]
async fn concurrent_finish_charges_once() {
    let world = World::new(4).await;
    world.account("a", None).await;
    for _ in 0..4 {
        let claim = world.claim().await;
        world.submit(&claim).await;
        // The runner and the reaper close the same Job.
        let exhausted = quota(None);
        let (runner, reaper, late) = tokio::join!(
            world.finish(&claim, &AttemptOutcome::Succeeded),
            world.finish(&claim, &AttemptOutcome::Deleted),
            world.finish(&claim, &exhausted),
        );
        let ((), (), ()) = (runner, reaper, late);
        let charges: i64 =
            sqlx::query_scalar("SELECT count(*) FROM olympus.job_charge WHERE attempt_id=$1")
                .bind(claim.attempt_id.as_uuid())
                .fetch_one(&world.db.admin)
                .await
                .expect("count the charges");
        assert_eq!(charges, 1);
        let (_, _, elapsed, share, exhaustion) = world.charge(&claim).await.expect("the charge");
        assert_eq!((elapsed, share), (0, None), "an account without a fee");
        // The charge and the account follow the one close that won.
        let outcome: String =
            sqlx::query_scalar("SELECT outcome FROM olympus.agent_job WHERE attempt_id=$1")
                .bind(claim.attempt_id.as_uuid())
                .fetch_one(&world.db.admin)
                .await
                .expect("the outcome");
        let won_quota = outcome == "quota_exhausted";
        assert_eq!(exhaustion.is_some(), won_quota, "{outcome}");
        assert_eq!(
            world.account_state("a").await.1.is_some(),
            won_quota,
            "{outcome}"
        );
        world.advance(901);
        sqlx::query("UPDATE olympus.provider_account SET quota_reset_at=NULL")
            .execute(&world.db.admin)
            .await
            .expect("free the account");
    }
}

#[tokio::test]
async fn park_waits_for_the_pin_not_the_last_account() {
    let world = World::new(3).await;
    world.account("a", None).await;
    world.account("b", None).await;
    let claims = world.claim_all().await;
    let (exhausted, step, other) = (&claims["s0"], &claims["s1"], &claims["s2"]);
    let in_an_hour = start() + TimeDelta::hours(1);
    assert_eq!(world.submit(exhausted).await, "olympus-provider-a");
    // The last Job of the step ran on `b` and was evicted.
    assert_eq!(world.submit(step).await, "olympus-provider-b");
    world.finish(exhausted, &quota(Some(in_an_hour))).await;
    world.finish(step, &AttemptOutcome::Evicted).await;
    world
        .commit(step, AttemptOutcome::Evicted.step_result())
        .await;
    // Another step then uses up `b` for six days.
    assert_eq!(world.submit(other).await, "olympus-provider-b");
    let in_six_days = start() + TimeDelta::days(6);
    world.finish(other, &quota(Some(in_six_days))).await;

    world.advance(6);
    let again = world.claim().await;
    assert_eq!(again.step_id, step.step_id);
    let end = world.run_without_a_job(&again).await;
    assert_eq!(end, JobEnd::Finished(quota(Some(in_an_hour))));
    world.commit(&again, end.step_result()).await;
    assert_eq!(world.step(&again).await, parked(2, 4));
    assert_eq!(world.pending_due(&again).await, in_an_hour);
}

#[tokio::test]
async fn pinned_expired_account_expires_the_step() {
    let world = World::new(1).await;
    world.account("a", None).await;
    world.account("b", None).await;
    let claim = world.claim().await;
    assert_eq!(world.submit(&claim).await, "olympus-provider-a");
    let again = park_and_retry(&world, &claim).await;
    assert_eq!(world.step(&again).await.3, 4);
    // Another Job found the login of `a` expired.
    sqlx::query("UPDATE olympus.provider_account SET status='auth_expired' WHERE name='a'")
        .execute(&world.db.admin)
        .await
        .expect("expire the account");

    let reservation = world.reserve(&again).await;
    assert!(
        matches!(reservation, Reservation::AccountExpired),
        "`b` is free: {reservation:?}"
    );
    let end = world.run_without_a_job(&again).await;
    let auth = AttemptOutcome::Adapter(AdapterFailure::AuthExpired);
    assert_eq!(end, JobEnd::Finished(auth));
    world.commit(&again, end.step_result()).await;
    let blocked = ("blocked".into(), Some("auth_expired".into()), 2, 5);
    assert_eq!(world.step(&again).await, blocked);
}

#[tokio::test]
async fn login_parks_share_the_raise_limit() {
    let world = World::new(1).await;
    let auth = AttemptOutcome::Adapter(AdapterFailure::AuthExpired);
    // Login parks and quota parks take turns; together they give at most 20 attempts back.
    for park in 1..=23 {
        let claim = world.claim().await;
        let login = park % 2 == 1;
        let outcome = if login { auth.clone() } else { quota(None) };
        world.commit(&claim, outcome.step_result()).await;
        assert_eq!(world.step(&claim).await.3, 3 + park.min(20), "park {park}");
        if login {
            let resumed =
                resume_auth_expired(&world.db.app, world.clock.as_ref(), world.run, &owner())
                    .await
                    .expect("resume the run");
            assert!(resumed, "park {park}");
        } else {
            world.advance(900);
            assert_eq!(world.fire().await, 1, "park {park}");
        }
    }
}

/// A ledger on which the reaper closes the reserved row right before the runner marks it sent.
struct ReapedFirst(Arc<PgJobLedger>);

#[async_trait]
impl JobLedger for ReapedFirst {
    async fn reserve(
        &self,
        actor: &Actor,
        request: &JobRequest<'_>,
        namespace: &str,
    ) -> Result<Reservation, JobLedgerError> {
        self.0.reserve(actor, request, namespace).await
    }

    async fn reserve_checks(
        &self,
        actor: &Actor,
        claim: &Claim,
        namespace: &str,
        input: olympus_domain::ids::ArtifactId,
    ) -> Result<Reservation, JobLedgerError> {
        self.0.reserve_checks(actor, claim, namespace, input).await
    }

    async fn set_state(&self, attempt: AttemptId, state: JobState) -> Result<bool, JobLedgerError> {
        if state == JobState::Uncertain {
            self.0
                .finish(&worker(), attempt, &AttemptOutcome::Deleted)
                .await?;
        }
        self.0.set_state(attempt, state).await
    }

    async fn holds(&self, claim: &ClaimRef) -> Result<bool, JobLedgerError> {
        self.0.holds(claim).await
    }

    async fn finish(
        &self,
        actor: &Actor,
        attempt: AttemptId,
        outcome: &AttemptOutcome,
    ) -> Result<(), JobLedgerError> {
        self.0.finish(actor, attempt, outcome).await
    }

    async fn defer(
        &self,
        actor: &Actor,
        claim: &Claim,
        reason: DeferReason,
    ) -> Result<bool, JobLedgerError> {
        self.0.defer(actor, claim, reason).await
    }

    async fn current_grant(&self, project: ProjectId) -> Result<Option<Uuid>, JobLedgerError> {
        self.0.current_grant(project).await
    }

    async fn abandoned(&self) -> Result<Vec<JobRow>, JobLedgerError> {
        self.0.abandoned().await
    }

    async fn unknown_jobs(&self, names: &[String]) -> Result<Vec<String>, JobLedgerError> {
        self.0.unknown_jobs(names).await
    }

    async fn ended_runs(
        &self,
        runs: &[RunId],
        before: DateTime<Utc>,
    ) -> Result<Vec<RunId>, JobLedgerError> {
        self.0.ended_runs(runs, before).await
    }
}

#[tokio::test]
async fn reaped_reservation_creates_no_job() {
    within("the test", async {
        let world = World::new(2).await;
        world.account("a", None).await;
        world.account("b", None).await;
        let claims = world.claim_all().await;

        // The port says whether an open row was changed.
        let open = &claims["s1"];
        world.hold(open).await;
        let changed = world
            .ledger
            .set_state(open.attempt_id, JobState::Uncertain)
            .await
            .expect("mark an open row");
        assert!(changed);
        world.finish(open, &AttemptOutcome::Deleted).await;
        let changed = world
            .ledger
            .set_state(open.attempt_id, JobState::Submitted)
            .await
            .expect("mark a closed row");
        assert!(!changed);

        let claim = &claims["s0"];
        let cluster = Arc::new(FakeCluster::completing(&world));
        let key = AgentTokenKey::from_base64("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=")
            .expect("a 32 byte key");
        let runner = JobRunner::new(
            Arc::new(ReapedFirst(world.ledger.clone())),
            cluster.clone(),
            world.clock.clone(),
            key,
            worker(),
        )
        .with_pace(JobPace {
            poll: Duration::from_millis(10),
            submit_tries: 1,
            gone_polls: 2,
        });
        let envelope = world.envelope(claim);
        let request = JobRequest {
            claim,
            grant_id: world.grant,
            envelope: &envelope,
        };

        let end = within("the runner", runner.run(&request))
            .await
            .expect("the runner");

        assert!(cluster.states_at_create().is_empty(), "a Job was created");
        assert_ne!(end, JobEnd::Finished(AttemptOutcome::Succeeded));
        assert_eq!(world.job_rows(claim).await, 1);
        assert_eq!(world.charge(claim).await, None, "nothing was sent");
    })
    .await;
}

/// `work`, or a failure that says what did not end.
async fn within<T>(what: &str, work: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(120), work)
        .await
        .unwrap_or_else(|_| panic!("{what} did not end"))
}

fn usage_of(world: &World) -> PgUsageLedger {
    PgUsageLedger::new(world.db.app.clone(), world.clock.clone())
}

async fn gate(world: &World, claim: &Claim, max_run_tokens: u64) -> TokenGate {
    let ledger = usage_of(world);
    let ids = job_ids(claim);
    let actor = worker();
    let check = ledger.check_run_tokens(&actor, &ids, max_run_tokens);
    within("the token check", check)
        .await
        .expect("check the token budget")
}

async fn unverified(world: &World) -> i64 {
    world
        .count(
            "SELECT count(*) FROM olympus.finding \
             WHERE kind='usage_unverified' AND NOT detail ? 'agent'",
        )
        .await
}

async fn agent_reports_unverified(world: &World) {
    sqlx::query(
        "INSERT INTO olympus.finding (id,project_id,run_id,kind,severity,summary,detail,\
         created_at) VALUES ($1,$2,$3,'usage_unverified','warning','Reported by an agent.',\
         '{\"agent\":{}}',$4)",
    )
    .bind(Uuid::now_v7())
    .bind(world.project.as_uuid())
    .bind(world.run.as_uuid())
    .bind(world.clock.now())
    .execute(&world.db.admin)
    .await
    .expect("insert the agent finding");
}

/// Both token checks at once. The run stays locked until each of them waits for a lock, so
/// neither can have seen the other's finding before both are on their way to write.
async fn checked_together(world: &World, first: &Claim, second: &Claim) -> (TokenGate, TokenGate) {
    let mut held = world.db.admin.begin().await.expect("begin");
    sqlx::query("SELECT 1 FROM olympus.run WHERE id=$1 FOR UPDATE")
        .bind(world.run.as_uuid())
        .execute(&mut *held)
        .await
        .expect("lock the run");
    let release = async {
        let waiting = "SELECT count(*) FROM pg_stat_activity \
                       WHERE datname=current_database() AND wait_event_type='Lock'";
        within("both checks waiting", async {
            while world.count(waiting).await < 2 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
        held.commit().await.expect("release the run");
    };
    let (one, two, ()) = tokio::join!(
        gate(world, first, 3_500),
        gate(world, second, 3_500),
        release
    );
    (one, two)
}

#[tokio::test]
async fn token_gate_counts_finished_jobs_once() {
    within("the test", async {
        let world = World::new(3).await;
        for name in ["a", "b", "c"] {
            world.account(name, None).await;
        }
        let claims = world.claim_all().await;
        let (first, second, third) = (&claims["s0"], &claims["s1"], &claims["s2"]);
        agent_reports_unverified(&world).await;

        // The Job is over, its step is not: its usage may not be written yet.
        world.job(first, &AttemptOutcome::Succeeded).await;
        assert!(matches!(
            gate(&world, second, 3_500).await,
            TokenGate::Within
        ));
        assert_eq!(unverified(&world).await, 0);

        // Once the step is over, the Job without usage is named once, however many roles ask.
        world.commit(first, StepResult::Succeeded).await;
        let (one, two) = checked_together(&world, second, third).await;
        assert!(matches!(one, TokenGate::Within));
        assert!(matches!(two, TokenGate::Within));
        assert!(matches!(
            gate(&world, third, 3_500).await,
            TokenGate::Within
        ));
        assert_eq!(unverified(&world).await, 1);
        let (severity, summary, step, attempt, detail): (String, String, Uuid, Uuid, Value) =
            sqlx::query_as(
                "SELECT severity::text,summary,step_id,attempt_id,detail FROM olympus.finding \
             WHERE kind='usage_unverified' AND NOT detail ? 'agent' AND run_id=$1",
            )
            .bind(world.run.as_uuid())
            .fetch_one(&world.db.admin)
            .await
            .expect("read the finding");
        assert_eq!(
            (severity.as_str(), summary.as_str(), detail),
            ("warning", "usage_unverified", json!({}))
        );
        let callers =
            [second, third].map(|claim| (claim.step_id.as_uuid(), claim.attempt_id.as_uuid()));
        assert!(callers.contains(&(step, attempt)));

        // The reported input and output count, the caches do not.
        let reported = AttemptUsage {
            model: "claude-sonnet-5".into(),
            usage: Usage::Reported {
                input_tokens: 3_000,
                output_tokens: 500,
                cache_read_tokens: Some(1_200),
                cache_write_tokens: Some(300),
            },
            turn_count: 3,
            complete: true,
        };
        let inserted = usage_of(&world)
            .record(&job_ids(first), &reported)
            .await
            .expect("record the usage");
        assert!(inserted);
        assert!(matches!(
            gate(&world, second, 3_501).await,
            TokenGate::Within
        ));
        let exhausted = "SELECT count(*) FROM olympus.audit_event \
                     WHERE event_name='usage.budget.exhausted'";
        assert_eq!(world.count(exhausted).await, 0);
        for claim in [second, third] {
            assert!(matches!(
                gate(&world, claim, 3_500).await,
                TokenGate::Exhausted {
                    reported_tokens: 3_500
                }
            ));
        }
        // Every refused dispatch is audited.
        let events: Vec<Value> = sqlx::query_scalar(
            "SELECT payload FROM olympus.audit_event \
         WHERE event_name='usage.budget.exhausted' ORDER BY seq",
        )
        .fetch_all(&world.db.admin)
        .await
        .expect("read the audit events");
        let expected = [second, third].map(|claim| {
            json!({
                "schema_version": 1,
                "run_id": world.run.as_uuid(),
                "attempt_id": claim.attempt_id.as_uuid(),
                "limit": "tokens",
                "reported_tokens": 3_500,
                "max_run_tokens": 3_500,
            })
        });
        assert_eq!(events, expected);
        assert_eq!(unverified(&world).await, 1);
    })
    .await;
}

#[tokio::test]
async fn cluster_quota_deferral_is_not_counted() {
    within("the test", async {
        let world = World::new(2).await;
        world.account("a", None).await;
        let claims = world.claim_all().await;
        let (deferred, other) = (&claims["s0"], &claims["s1"]);

        // The cluster refuses the Job: the step waits, no agent ran, the close still charges.
        let envelope = world.envelope(deferred);
        let request = JobRequest {
            claim: deferred,
            grant_id: world.grant,
            envelope: &envelope,
        };
        let cluster = Arc::new(FakeCluster::out_of_quota(&world));
        let runner = world.runner(cluster);
        let end = within("the runner", runner.run(&request)).await;
        assert_eq!(
            end.expect("the runner"),
            JobEnd::Deferred(DeferReason::ClusterQuota)
        );
        assert!(world.charge(deferred).await.is_some());

        assert!(matches!(gate(&world, other, 1).await, TokenGate::Within));
        assert_eq!(unverified(&world).await, 0);

        // A Job that ran and reported nothing is named.
        world.job(other, &AttemptOutcome::Succeeded).await;
        world.commit(other, StepResult::Succeeded).await;
        assert!(matches!(gate(&world, deferred, 1).await, TokenGate::Within));
        assert_eq!(unverified(&world).await, 1);
    })
    .await;
}

const SPAN_MS: u64 = 3_600_000;

async fn parked_ms(world: &World, claim: &Claim) -> u64 {
    PgDeliveryLedger::new(world.db.app.clone(), world.clock.clone())
        .run_facts(claim)
        .await
        .expect("read the run facts")
        .quota_parked_ms
}

/// A timer of the step as the engine would leave it: `(created_at, due_at, fired_at)` in
/// seconds from the start of the world.
async fn insert_timer(
    world: &World,
    claim: &Claim,
    kind: &str,
    state: &str,
    (created, due, fired): (i64, i64, Option<i64>),
) {
    let at = |seconds: i64| start() + TimeDelta::seconds(seconds);
    sqlx::query(
        "INSERT INTO olympus.timer (id,project_id,run_id,step_id,kind,due_at,state,fired_at,\
         created_at) VALUES ($1,$2,$3,$4,$5::olympus.timer_kind,$6,$7::olympus.timer_state,$8,$9)",
    )
    .bind(Uuid::now_v7())
    .bind(world.project.as_uuid())
    .bind(world.run.as_uuid())
    .bind(claim.step_id.as_uuid())
    .bind(kind)
    .bind(at(due))
    .bind(state)
    .bind(fired.map(at))
    .bind(at(created))
    .execute(&world.db.admin)
    .await
    .expect("insert a timer");
}

#[tokio::test]
async fn quota_parked_time_is_a_union() {
    within("the test", async {
        // Two parks of parallel steps overlap by an hour.
        let world = World::new(2).await;
        world.account("a", None).await;
        let claims = world.claim_all().await;
        let (first, second) = (&claims["s0"], &claims["s1"]);
        assert_eq!(parked_ms(&world, first).await, 0);
        let outcome = quota(Some(start() + TimeDelta::hours(2)));
        world.job(first, &outcome).await;
        world.commit(first, outcome.step_result()).await;
        insert_timer(
            &world,
            second,
            "retry",
            "fired",
            (HOUR, 3 * HOUR, Some(3 * HOUR)),
        )
        .await;
        world.advance(4 * HOUR);
        assert_eq!(parked_ms(&world, first).await, 3 * SPAN_MS);

        // A pending park lasts until now. A resume by the owner ends it there.
        let world = World::new(1).await;
        world.account("a", None).await;
        let claim = world.claim().await;
        let outcome = quota(Some(start() + TimeDelta::hours(2)));
        world.job(&claim, &outcome).await;
        world.commit(&claim, outcome.step_result()).await;
        world.advance(HOUR / 2);
        assert_eq!(parked_ms(&world, &claim).await, SPAN_MS / 2);
        resume_parked_run(
            &world.db.app,
            world.clock.as_ref(),
            world.run,
            &Actor::Owner(MemberId(Uuid::now_v7())),
        )
        .await
        .expect("resume the run");
        world.advance(HOUR / 2);
        assert_eq!(parked_ms(&world, &claim).await, SPAN_MS / 2);
    })
    .await;
}

#[tokio::test]
async fn quota_parked_time_is_uncapped() {
    within("the test", async {
        const DAY: i64 = 24 * HOUR;
        let world = World::new(1).await;
        let claim = world.claim().await;
        for from in [-20 * DAY, -10 * DAY] {
            let span = (from, from + 5 * DAY, Some(from + 5 * DAY));
            insert_timer(&world, &claim, "retry", "fired", span).await;
        }
        assert_eq!(parked_ms(&world, &claim).await, 240 * SPAN_MS);

        // Cancelled without firing: it ends when it was due.
        insert_timer(
            &world,
            &claim,
            "retry",
            "cancelled",
            (-3 * DAY, -3 * DAY + HOUR, None),
        )
        .await;
        assert_eq!(parked_ms(&world, &claim).await, 241 * SPAN_MS);

        // Only quota parks count.
        insert_timer(
            &world,
            &claim,
            "wait_timeout",
            "fired",
            (-2 * DAY, -DAY, Some(-DAY)),
        )
        .await;
        assert_eq!(parked_ms(&world, &claim).await, 241 * SPAN_MS);
    })
    .await;
}
