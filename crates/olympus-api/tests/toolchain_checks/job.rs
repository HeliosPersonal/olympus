//! The paired verification with `JobCheckRunner`: which image the Job gets, what it holds and
//! what each end of it means for the verdict.

use std::{sync::Arc, time::Duration};

use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::TimeDelta;
use olympus_app::{
    agent_jobs::{
        JobPace, JobRunner,
        checks::JobCheckRunner,
        ports::{JobAdmin, JobLedger, JobRequest, NewGrant, Reservation},
    },
    delivery::ports::DeliveryAdmin,
    execution::Claim,
    verification::{VerifyError, ports::CheckRunnerError},
};
use olympus_domain::{
    agent_contract::TaskEnvelope,
    agent_token::AgentTokenKey,
    clock::Clock,
    evidence::{ExitKind, ReportError, VerdictOutcome, VerdictRow},
    workflow::{roles::Role, scope::ScopeRules},
};
use olympus_integrations::delivery_sources::GitRunSources;
use olympus_postgres::{
    agent_jobs::{PgJobAdmin, PgJobLedger},
    delivery::{PgDeliveryAdmin, PgDeliveryLedger},
};
use sqlx::Row;
use tempfile::TempDir;

use crate::{
    cluster::{FakeJobs, Plays},
    support::{COMMANDS, Paired, REPO, actor},
};

const IMAGE: &str = "ghcr.io/heliospersonal/olympus-agent-dotnet@sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

struct Checks {
    paired: Paired,
    jobs: Arc<FakeJobs>,
    scratch: TempDir,
}

impl Checks {
    /// Work of both roles, ready to be verified; no image and no grant yet.
    async fn bare() -> Self {
        let paired = Paired::new().await;
        paired.both_work().await;
        let jobs = Arc::new(FakeJobs::new(
            paired.catalog.clone(),
            paired.store.clone(),
            paired.world.clock.clone(),
        ));
        Self {
            paired,
            jobs,
            scratch: TempDir::new().expect("scratch"),
        }
    }

    async fn ready() -> Self {
        let checks = Self::bare().await;
        checks.name_image().await;
        checks.grant().await;
        checks
    }

    async fn name_image(&self) {
        let world = &self.paired.world;
        PgDeliveryAdmin::new(world.db.app.clone(), world.clock.clone())
            .set_repository(
                &actor(),
                &world.slug,
                REPO,
                "candidate-build.yml",
                Some(IMAGE),
            )
            .await
            .expect("name the image");
    }

    fn job_admin(&self) -> PgJobAdmin {
        let world = &self.paired.world;
        PgJobAdmin::new(world.db.app.clone(), world.clock.clone())
    }

    /// A developer grant and the allowlist of `qa`.
    async fn grant(&self) {
        let world = &self.paired.world;
        let project = world.integration.project_id;
        let admin = self.job_admin();
        let hosts = vec!["api.nuget.org".to_owned()];
        admin
            .publish_allowlist(&actor(), project, Role::Qa, hosts)
            .await
            .expect("publish the allowlist");
        let grant = NewGrant {
            project_id: project,
            namespace: "olympus-agents".to_owned(),
            roles: vec![Role::Developer],
            expires_at: world.clock.now() + TimeDelta::hours(1),
        };
        admin.issue_grant(&actor(), grant).await.expect("a grant");
    }

    fn runner(&self) -> Arc<JobCheckRunner> {
        let world = &self.paired.world;
        let (pool, clock) = (world.db.app.clone(), world.clock.clone());
        let ledger = Arc::new(PgJobLedger::new(pool.clone(), clock.clone()));
        let key = AgentTokenKey::from_base64(&STANDARD.encode([7; 32])).expect("a key");
        let jobs = JobRunner::new(ledger, self.jobs.clone(), clock.clone(), key, actor())
            .with_pace(JobPace {
                poll: Duration::from_millis(10),
                submit_tries: 3,
                gone_polls: 20,
            });
        let mirrors = world.mirror_dir();
        let mirrors = mirrors.parent().expect("the cache").to_path_buf();
        Arc::new(JobCheckRunner::new(
            Arc::new(jobs),
            Arc::new(GitRunSources::new(
                mirrors,
                self.scratch.path().to_path_buf(),
            )),
            Arc::new(PgDeliveryLedger::new(pool, clock.clone())),
            self.paired.catalog.clone(),
            self.paired.store.clone(),
            clock,
            actor(),
        ))
    }

    async fn verify(&self) -> Result<VerdictRow, VerifyError> {
        let service = self.paired.service_with(self.runner());
        let claim = &self.paired.world.integration;
        let by = actor();
        let work = service.verify_pair(&by, claim);
        tokio::time::timeout(Duration::from_secs(60), work)
            .await
            .expect("the verification ends")
    }

    fn created(&self) -> usize {
        self.jobs.seen.lock().expect("seen").len()
    }

    fn play(&self, plays: Plays) {
        *self.jobs.plays.lock().expect("plays") = plays;
    }
}

#[tokio::test]
async fn verdict_records_the_image_digest() {
    let checks = Checks::ready().await;
    let verdict = checks.verify().await.expect("a verdict");
    assert_eq!(verdict.outcome, VerdictOutcome::Pass, "{verdict:?}");
    assert_eq!(verdict.runner_environment, IMAGE);

    let seen = checks.jobs.seen.lock().expect("seen");
    let [job] = &seen[..] else {
        panic!("{} Jobs", seen.len());
    };
    assert_eq!((job.role, job.secret_ref.as_deref()), (None, None));
    assert_eq!(job.image.as_deref(), Some(IMAGE));
    assert_eq!(job.deadline, 1_800);
    assert_eq!(job.spec.commands, COMMANDS);
    assert_eq!(job.spec.commit_sha, verdict.composed_commit_sha);
    assert_eq!(job.spec.tree_sha, verdict.composed_tree_sha);
    assert_eq!(job.spec.qa_paths, ScopeRules::default_acceptance().qa_paths);
    assert_eq!(job.spec.command_timeout_seconds, 900);
    assert_eq!(job.spec.deadline_seconds, 1_800);
}

#[tokio::test]
async fn environment_from_the_job_is_ignored() {
    let checks = Checks::ready().await;
    let verdict = checks.verify().await.expect("a verdict");
    assert_ne!(verdict.runner_environment, "what-the-job-says");
    assert_eq!(verdict.runner_environment, IMAGE);
}

#[tokio::test]
async fn check_job_holds_no_account() {
    let checks = Checks::ready().await;
    checks.verify().await.expect("a verdict");
    let row = sqlx::query("SELECT role, account_id::text AS account, image FROM olympus.agent_job")
        .fetch_one(&checks.paired.world.db.admin)
        .await
        .expect("the Job row");
    assert_eq!(row.get::<String, _>("role"), "checks");
    assert_eq!(row.get::<Option<String>, _>("account"), None);
    assert_eq!(
        row.get::<Option<String>, _>("image").as_deref(),
        Some(IMAGE)
    );
}

#[tokio::test]
async fn check_job_needs_a_grant() {
    let checks = Checks::bare().await;
    checks.name_image().await;
    let failure = checks.verify().await;
    assert!(
        matches!(
            failure,
            Err(VerifyError::Runner(CheckRunnerError::Unavailable(_)))
        ),
        "{failure:?}"
    );
    assert_eq!(checks.created(), 0);
    assert_eq!(checks.paired.rows().await, 0);

    checks.grant().await;
    checks.verify().await.expect("a verdict with a grant");
    assert_eq!(checks.created(), 1);
}

#[tokio::test]
async fn tampered_command_stores_no_verdict() {
    let checks = Checks::ready().await;
    checks.play(Plays::Tampers);
    let failure = checks.verify().await;
    assert!(
        matches!(
            failure,
            Err(VerifyError::BadReport(ReportError::CommandMismatch))
        ),
        "{failure:?}"
    );
    assert_eq!(checks.paired.rows().await, 0);
}

fn assert_missing_toolchain(verdict: &VerdictRow, environment: &str) {
    assert_eq!(verdict.outcome, VerdictOutcome::Environment);
    assert_eq!(verdict.runner_environment, environment);
    let kinds: Vec<ExitKind> = verdict.checks.iter().map(|c| c.exit_kind).collect();
    assert_eq!(kinds, [ExitKind::MissingToolchain; 2]);
}

#[tokio::test]
async fn image_pull_failure_is_missing_toolchain() {
    let checks = Checks::ready().await;
    checks.play(Plays::PullFails);
    let verdict = checks.verify().await.expect("a verdict");
    assert_missing_toolchain(&verdict, IMAGE);
}

#[tokio::test]
async fn project_without_an_image_is_missing_toolchain() {
    let checks = Checks::bare().await;
    checks.grant().await;
    let verdict = checks.verify().await.expect("a verdict");
    assert_missing_toolchain(&verdict, "no-agent-image");
    assert_eq!(checks.created(), 0);
    let rows = checks
        .paired
        .world
        .count("SELECT count(*) FROM olympus.agent_job")
        .await;
    assert_eq!(rows, 0);
}

#[tokio::test]
async fn deadline_is_timed_out() {
    let checks = Checks::ready().await;
    checks.play(Plays::Deadline);
    let failure = checks.verify().await;
    assert!(
        matches!(
            failure,
            Err(VerifyError::Runner(CheckRunnerError::TimedOut))
        ),
        "{failure:?}"
    );
}

#[tokio::test]
async fn job_without_a_report_is_unavailable() {
    let checks = Checks::ready().await;
    checks.play(Plays::Silent);
    let failure = checks.verify().await;
    assert!(
        matches!(
            failure,
            Err(VerifyError::Runner(CheckRunnerError::Unavailable(_)))
        ),
        "{failure:?}"
    );
}

fn developer_envelope(claim: &Claim, clock: &dyn Clock) -> TaskEnvelope {
    let text =
        include_str!("../../../../tests/fixtures/agent-clients/envelopes/agent_developer.json");
    let mut envelope: TaskEnvelope = serde_json::from_str(text).expect("an envelope");
    envelope.project_id = claim.project_id;
    envelope.run_id = claim.run_id;
    envelope.step_id = claim.step_id;
    envelope.attempt_id = claim.attempt_id;
    envelope.node_key = claim.node_key.clone();
    envelope.iteration = claim.iteration;
    envelope.deadline = clock.now() + TimeDelta::hours(2);
    envelope
}

#[tokio::test]
async fn agent_job_uses_the_project_image() {
    let checks = Checks::bare().await;
    checks.name_image().await;
    let world = &checks.paired.world;
    let claim = &world.developer;
    sqlx::query(
        "INSERT INTO olympus.provider_account (id, project_id, name, client, billing_mode, \
         concurrency_limit, secret_ref, created_at, updated_at) VALUES \
         ($1, $2, 'main', 'claude_code', 'subscription', 1, 'olympus-provider-main', $3, $3)",
    )
    .bind(olympus_testkit::new_id())
    .bind(claim.project_id.as_uuid())
    .bind(world.now())
    .execute(&world.db.admin)
    .await
    .expect("an account");
    let admin = checks.job_admin();
    admin
        .publish_allowlist(
            &actor(),
            claim.project_id,
            Role::Developer,
            vec!["api.anthropic.com".to_owned()],
        )
        .await
        .expect("an allowlist");
    let grant = NewGrant {
        project_id: claim.project_id,
        namespace: "olympus-agents".to_owned(),
        roles: vec![Role::Developer],
        expires_at: world.now() + TimeDelta::hours(1),
    };
    let grant_id = admin.issue_grant(&actor(), grant).await.expect("a grant");
    let envelope = developer_envelope(claim, world.clock.as_ref());
    let request = JobRequest {
        claim,
        grant_id,
        envelope: &envelope,
    };
    let ledger = PgJobLedger::new(world.db.app.clone(), world.clock.clone());
    let reserved = ledger.reserve(&actor(), &request, "olympus-agents").await;
    let Ok(Reservation::Held(row)) = reserved else {
        panic!("{reserved:?}");
    };
    assert_eq!(row.image.as_deref(), Some(IMAGE));
    let stored: Option<String> = sqlx::query_scalar("SELECT image FROM olympus.agent_job")
        .fetch_one(&world.db.admin)
        .await
        .expect("the Job row");
    assert_eq!(stored.as_deref(), Some(IMAGE));
}
