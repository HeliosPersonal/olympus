// reason: test code may read the environment and the wall clock
#![allow(clippy::disallowed_methods)]
//! Gives the run of the Rust run screen fixture a release candidate, for the approval page tests.
//!
//! Subcommands: `prepare`, `seed`, `qualify`, `confirm`, `rollback` and `age-session`. Needs `OLYMPUS_TEST_DATABASE_URL` (a superuser URL of a disposable local
//! PostgreSQL) already seeded by `poc_fixture`. Used by `tests/fixtures/rust-api/launch.mjs` and by the local demo of
//! `tests/fixtures/poc-agent-run/launch.mjs`.
#![allow(clippy::print_stdout, clippy::print_stderr)]

use std::{process::ExitCode, sync::Arc};

use chrono::{DateTime, Duration, SecondsFormat, Utc};
use olympus_app::release::{
    NewEvidence, ProducerIdentity, ReleaseEvidence,
    approval::{ClaimRequest, DeployCaller, ReleaseApproval, ReportOutcome, RollbackStatement},
    observe::{ObservationStatus, RawSample, ReleaseObservations, SampleKind},
};
use olympus_domain::{
    clock::SharedClock,
    domain::actor::Actor,
    ids::{MemberId, ProjectId, RunId},
    release::EvidenceKind,
};
use olympus_platform::clock::SystemClock;
use olympus_postgres::release::{
    PgReleaseApproval, PgReleaseEvidence, observe::PgReleaseObservations,
};
use olympus_testkit::{
    ManualClock, TEST_APP_PASSWORD,
    release::{
        claim_request, deploy_caller, insert_release_target, release_digest, report_request,
        seed_qualified_candidate,
    },
    require_database_url,
};
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

const DATABASE: &str = "olympus_poc_fixture";

type Failure = Box<dyn std::error::Error>;

struct Pools {
    app: PgPool,
    admin: PgPool,
}

async fn pools() -> Result<Pools, Failure> {
    let mut url = url::Url::parse(&require_database_url())?;
    url.set_path(DATABASE);
    let admin = PgPool::connect(url.as_str()).await?;
    url.set_username("olympus_app")
        .map_err(|()| "cannot set user")?;
    url.set_password(Some(TEST_APP_PASSWORD))
        .map_err(|()| "cannot set password")?;
    let app = PgPool::connect(url.as_str()).await?;
    Ok(Pools { app, admin })
}

async fn seed(pools: &Pools, run: RunId) -> Result<(), Failure> {
    let project: Uuid = sqlx::query_scalar("SELECT project_id FROM olympus.run WHERE id = $1")
        .bind(run.as_uuid())
        .fetch_one(&pools.admin)
        .await?;
    let project = ProjectId(project);
    let clock: SharedClock = Arc::new(SystemClock);
    insert_release_target(&pools.admin, project).await;
    // The digest live before the candidate, which a rollback returns to.
    sqlx::query("UPDATE olympus.release_target SET base_digest = $2 WHERE project_id = $1")
        .bind(project.as_uuid())
        .bind(release_digest('2'))
        .execute(&pools.admin)
        .await?;
    seed_qualified_candidate(
        &pools.app,
        &pools.admin,
        clock,
        project,
        run,
        &release_digest('1'),
    )
    .await;
    println!("{}", json!({"seeded": true}));
    Ok(())
}

/// Names the digest that is live before the first candidate, which a rollback returns to, and
/// leaves connections for these subcommands beside the running API and orchestrator.
async fn prepare(pools: &Pools) -> Result<(), Failure> {
    sqlx::query("ALTER ROLE olympus_app CONNECTION LIMIT 60")
        .execute(&pools.admin)
        .await?;
    sqlx::query("UPDATE olympus.release_target SET base_digest = $1 WHERE base_digest IS NULL")
        .bind(release_digest('2'))
        .execute(&pools.admin)
        .await?;
    println!("{}", json!({"prepared": true}));
    Ok(())
}

/// Adds the producer evidence that the fake CI of the agent fixture does not send (tests and
/// smoke) to the candidate it built.
async fn qualify(pools: &Pools, run: RunId) -> Result<(), Failure> {
    let (project, target, source_sha, digest, repository, workflow, git_ref, producer_run): (
        Uuid,
        String,
        String,
        String,
        String,
        String,
        String,
        String,
    ) = sqlx::query_as(
        "SELECT e.project_id, t.target_id, e.source_sha, e.image_digest, e.producer_repository, e.producer_workflow, e.producer_ref, e.producer_run_id FROM olympus.release_evidence e JOIN olympus.release_candidate c ON c.id = e.candidate_id JOIN olympus.release_target t ON t.project_id = e.project_id WHERE c.run_id = $1 AND e.kind = 'build' ORDER BY e.seq DESC LIMIT 1",
    )
    .bind(run.as_uuid())
    .fetch_optional(&pools.admin)
    .await?
    .ok_or("the run has no built candidate yet; wait for the approval step")?;
    let project = ProjectId(project);
    let now = Utc::now();
    let port = PgReleaseEvidence::new(pools.app.clone(), Arc::new(SystemClock));
    for (kind, result) in [
        (
            EvidenceKind::Tests,
            json!({"suite":"dotnet-test","passed":3,"failed":0,"skipped":0}),
        ),
        (
            EvidenceKind::Smoke,
            json!({"status":"passed","fixture_id":"smoke-0123456789",
                "image_digest_run":digest,"health_status":200,"cleanup":"removed",
                "started_at":(now - Duration::seconds(120)).to_rfc3339_opts(SecondsFormat::Secs, true),
                "finished_at":(now - Duration::seconds(60)).to_rfc3339_opts(SecondsFormat::Secs, true)}),
        ),
    ] {
        port.record_evidence(NewEvidence {
            project,
            run,
            target: target.clone(),
            kind,
            source_sha: source_sha.clone(),
            image_digest: digest.clone(),
            producer: ProducerIdentity {
                repository: repository.clone(),
                workflow: workflow.clone(),
                git_ref: git_ref.clone(),
                run_id: producer_run.clone(),
                run_attempt: 1,
            },
            result,
            observed_at: now,
        })
        .await
        .map_err(|error| format!("evidence refused: {error:?}"))?;
    }
    println!("{}", json!({"qualified": true}));
    Ok(())
}

/// Claims the approval of the run and reports a successful rollout, as the Helios guard would.
async fn confirm(pools: &Pools, run: RunId) -> Result<(), Failure> {
    let (approval_id, project, target, image_digest, source_sha, operation_key, live): (
        Uuid,
        Uuid,
        String,
        String,
        String,
        String,
        Option<String>,
    ) = sqlx::query_as(
        "SELECT approval_id, project_id, target, image_digest, source_sha, operation_key, target_revision FROM olympus.release_approval WHERE run_id = $1",
    )
    .bind(run.as_uuid())
    .fetch_one(&pools.admin)
    .await?;
    // The pin of the release target, which the world of the agent fixture names differently.
    let (repository, workflow): (String, String) = sqlx::query_as(
        "SELECT deploy_repository, deploy_workflow FROM olympus.release_target WHERE project_id = $1",
    )
    .bind(project)
    .fetch_one(&pools.admin)
    .await?;
    let caller = DeployCaller {
        workflow: format!("{repository}/{workflow}@refs/heads/main"),
        repository,
        ..deploy_caller(ProjectId(project))
    };
    let subject = json!({"target":target,"image_digest":image_digest,"source_sha":source_sha});
    let port = PgReleaseApproval::new(pools.app.clone(), Arc::new(SystemClock));
    let request = ClaimRequest {
        live_digest: live,
        ..claim_request(approval_id, &subject, "4242")
    };
    port.claim(&caller, request)
        .await
        .map_err(|error| format!("claim refused: {error:?}"))?;
    let report = report_request(&operation_key, "4242", &image_digest, chrono::Utc::now());
    match port.report(&caller, report).await {
        Ok(ReportOutcome::Confirmed) => {}
        Ok(_) => return Err("the report was not confirmed".into()),
        Err(error) => return Err(format!("report refused: {error:?}").into()),
    }
    println!("{}", json!({"confirmed": true}));
    Ok(())
}

/// Regresses the confirmed rollout of the run with two restarts, records that the previous digest
/// is compatible and prepares the rollback run.
async fn rollback(pools: &Pools, run: RunId) -> Result<(), Failure> {
    let (id, project, started, image_digest, namespace, deployment): (
        Uuid,
        Uuid,
        DateTime<Utc>,
        String,
        String,
        String,
    ) = sqlx::query_as(
        "SELECT o.id, o.project_id, o.window_start, o.image_digest, t.namespace, t.deployment FROM olympus.release_observation o JOIN olympus.release_target t ON t.id = o.target_id WHERE o.run_id = $1",
    )
    .bind(run.as_uuid())
    .fetch_one(&pools.admin)
    .await?;
    // The digest that was live before this release: the seed one only for the first release.
    let previous: Option<String> = sqlx::query_scalar(
        "SELECT target_revision FROM olympus.release_approval WHERE run_id = $1",
    )
    .bind(run.as_uuid())
    .fetch_one(&pools.admin)
    .await?;
    let previous = previous.unwrap_or_else(|| release_digest('2'));
    // A digest that was built here is stated with the source that built it.
    let previous_source: Option<String> = sqlx::query_scalar(
        "SELECT source_sha FROM olympus.release_candidate \
         WHERE project_id = $1 AND image_digest = $2 LIMIT 1",
    )
    .bind(project)
    .bind(&previous)
    .fetch_optional(&pools.admin)
    .await?;
    let sample = |seconds, value| RawSample {
        kind: SampleKind::Restarts,
        observed_at: started + Duration::seconds(seconds),
        value,
        namespace: namespace.clone(),
        deployment: deployment.clone(),
        series: "constant-learning-7d9f-abc/app".into(),
        image_digest: Some(image_digest.clone()),
    };
    // Only the evaluation of the window runs ahead of the wall clock.
    let later = Arc::new(ManualClock::new(started + Duration::seconds(200)));
    let window = PgReleaseObservations::new(pools.app.clone(), later);
    window
        .ingest(id, vec![sample(60, 0.0), sample(120, 2.0)])
        .await?;
    if window.evaluate(id, false).await? != ObservationStatus::Finding {
        return Err("the window did not end with a finding".into());
    }
    let clock: SharedClock = Arc::new(SystemClock);
    let statement = RollbackStatement {
        from_digest: image_digest.clone(),
        to_digest: previous,
        to_source_sha: previous_source.unwrap_or_else(|| "b".repeat(40)),
        migrations_added: 0,
        infisical_compatible: true,
        evidence: "fixture restore drill".into(),
    };
    let owner = Actor::Owner(MemberId(Uuid::nil()));
    PgReleaseApproval::new(pools.app.clone(), clock.clone())
        .record_statement(
            &owner,
            ProjectId(project),
            "constant-learning-production",
            statement,
        )
        .await?;
    PgReleaseObservations::new(pools.app.clone(), clock)
        .prepare_rollbacks()
        .await?;
    let rollback: Uuid =
        sqlx::query_scalar("SELECT run_id FROM olympus.release_rollback WHERE observation_id = $1")
            .bind(id)
            .fetch_one(&pools.admin)
            .await?;
    println!("{}", json!({"rollback_run_id": rollback}));
    Ok(())
}

/// Moves the sign-in of every session into the past, so that an approval needs a new sign-in.
async fn age_session(pools: &Pools, seconds: i32) -> Result<(), Failure> {
    sqlx::query("UPDATE olympus.session SET auth_time = auth_time - make_interval(secs => $1)")
        .bind(f64::from(seconds))
        .execute(&pools.admin)
        .await?;
    println!("{}", json!({"aged": true}));
    Ok(())
}

fn flag<'a>(args: &'a [String], name: &str) -> Result<&'a str, Failure> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
        .ok_or_else(|| format!("{name} is required").into())
}

async fn run_command(args: &[String]) -> Result<(), Failure> {
    if args.first().map(String::as_str) == Some("age-session") {
        let seconds = flag(args, "--seconds")?.parse()?;
        return age_session(&pools().await?, seconds).await;
    }
    if args.first().map(String::as_str) == Some("prepare") {
        return prepare(&pools().await?).await;
    }
    let run = RunId(flag(args, "--run")?.parse()?);
    match args.first().map(String::as_str) {
        Some("seed") => seed(&pools().await?, run).await,
        Some("qualify") => qualify(&pools().await?, run).await,
        Some("confirm") => confirm(&pools().await?, run).await,
        Some("rollback") => rollback(&pools().await?, run).await,
        _ => Err(
            "usage: release_fixture prepare | <seed|qualify|confirm|rollback> --run <uuid> | age-session --seconds <n>".into(),
        ),
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run_command(&args).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
