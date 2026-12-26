//! Fixtures of the release candidate evidence and of the production approval.

use chrono::{Duration, SecondsFormat};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use olympus_app::release::{NewEvidence, PairEvidence, ProducerIdentity, ReleaseEvidence};
use olympus_domain::{
    clock::SharedClock,
    domain::actor::Actor,
    ids::{ProjectId, ReleaseTargetId, RunId},
    release::EvidenceKind,
};
use olympus_postgres::release::PgReleaseEvidence;

use crate::{TestDb, new_id};

mod dispatcher;
mod guard;
mod run;

pub use dispatcher::FakeDispatcher;
pub use guard::{claim_request, deploy_caller, report_request};
pub use run::{advance_to_approval, approve_release, release_project, start_release_run};

pub const RELEASE_TARGET: &str = "constant-learning-production";
pub const RELEASE_IMAGE: &str = "ghcr.io/heliospersonal/constant-learning";
pub const DEPLOY_REPOSITORY: &str = "HeliosPersonal/infrastructure-helios";
pub const DEPLOY_WORKFLOW: &str =
    "HeliosPersonal/infrastructure-helios/.github/workflows/olympus-deploy.yml@refs/heads/main";
const SOURCE_WORKFLOW: &str =
    "HeliosPersonal/constant-learning/.github/workflows/candidate-build.yml@refs/heads/main";

/// The source commit of every seeded candidate.
pub fn release_source_sha() -> String {
    "a".repeat(40)
}

/// An image digest made of one repeated hex digit.
pub fn release_digest(c: char) -> String {
    format!("sha256:{}", c.to_string().repeat(64))
}

/// Inserts the release target of `contracts/release/targets/constant-learning-production.json`.
pub async fn seed_release_target(db: &TestDb, project: ProjectId) -> ReleaseTargetId {
    insert_release_target(&db.admin, project).await
}

/// [`seed_release_target`] on an administrator pool.
pub async fn insert_release_target(admin: &PgPool, project: ProjectId) -> ReleaseTargetId {
    let id = new_id();
    sqlx::query(
        "INSERT INTO olympus.release_target (id, project_id, target_id, namespace, deployment, image_repo, public_host, source_repository, source_workflow, deploy_repository, deploy_workflow, base_digest, created_at, updated_at) \
         VALUES ($1, $2, 'constant-learning-production', 'apps-production', 'constant-learning', 'ghcr.io/heliospersonal/constant-learning', 'constant-learning.devoverflow.org', \
         'HeliosPersonal/constant-learning', 'HeliosPersonal/constant-learning/.github/workflows/candidate-build.yml@refs/heads/main', \
         'HeliosPersonal/infrastructure-helios', '.github/workflows/olympus-deploy.yml', NULL, now(), now())",
    )
    .bind(id)
    .bind(project.as_uuid())
    .execute(admin)
    .await
    .expect("insert release target fixture");
    ReleaseTargetId(id)
}

/// Inserts one passed `verification_verdict` of the run and returns its id. The parent rows of the
/// verdict other than the run are not created.
pub async fn seed_passed_verdict(
    db: &TestDb,
    project: ProjectId,
    run: RunId,
    developer_sha: &str,
    qa_sha: &str,
    tree_sha: &str,
) -> Uuid {
    insert_passed_verdict(&db.admin, project, run, developer_sha, qa_sha, tree_sha).await
}

/// [`seed_passed_verdict`] on an administrator pool.
pub async fn insert_passed_verdict(
    admin: &PgPool,
    project: ProjectId,
    run: RunId,
    developer_sha: &str,
    qa_sha: &str,
    tree_sha: &str,
) -> Uuid {
    let id = new_id();
    // Unique for each verdict, as the table requires.
    let composed = format!("{:0>40}", id.simple().to_string());
    let parent = format!("{:0>40}", new_id().simple().to_string());
    let mut tx = admin.begin().await.expect("begin verdict fixture");
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await
        .expect("disable foreign keys for the verdict fixture");
    sqlx::query(
        "INSERT INTO olympus.verification_verdict (id, project_id, run_id, step_id, attempt_id, task_id, analyst_brief_id, brief_revision, base_sha, developer_sha, qa_sha, parent_composed_sha, composed_commit_sha, composed_tree_sha, outcome, runner_environment, checks, qa_check_manifest, evidence_artifact_id, evidence_sha256, created_by, created_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, 1, repeat('0', 40), $8, $9, $10, $11, $12, 'pass', 'fixture', '[]', '{}', $13, decode(repeat('00', 32), 'hex'), 'fixture', now())",
    )
    .bind(id)
    .bind(project.as_uuid())
    .bind(run.as_uuid())
    .bind(new_id())
    .bind(new_id())
    .bind(new_id())
    .bind(new_id())
    .bind(developer_sha)
    .bind(qa_sha)
    .bind(parent)
    .bind(composed)
    .bind(tree_sha)
    .bind(new_id())
    .execute(&mut *tx)
    .await
    .expect("insert verdict fixture");
    tx.commit().await.expect("commit verdict fixture");
    id
}

fn passing_result(kind: EvidenceKind, digest: &str, now: chrono::DateTime<chrono::Utc>) -> Value {
    let at =
        |seconds| (now - Duration::seconds(seconds)).to_rfc3339_opts(SecondsFormat::Secs, true);
    match kind {
        EvidenceKind::Build => json!({"image":RELEASE_IMAGE}),
        EvidenceKind::Tests => json!({"suite":"dotnet-test","passed":3,"failed":0,"skipped":0}),
        EvidenceKind::Smoke => json!({"status":"passed","fixture_id":"smoke-0123456789",
            "image_digest_run":digest,"health_status":200,"cleanup":"removed",
            "started_at":at(120),"finished_at":at(60)}),
        EvidenceKind::Pair => json!({}),
    }
}

/// Records one passing producer evidence of build run 42 for the digest.
pub async fn record_producer_evidence(
    app: &PgPool,
    clock: SharedClock,
    project: ProjectId,
    run: RunId,
    kind: EvidenceKind,
    digest: &str,
    attempt: i32,
) {
    let now = clock.now();
    PgReleaseEvidence::new(app.clone(), clock)
        .record_evidence(NewEvidence {
            project,
            run,
            target: RELEASE_TARGET.into(),
            kind,
            source_sha: release_source_sha(),
            image_digest: digest.into(),
            producer: ProducerIdentity {
                repository: "HeliosPersonal/constant-learning".into(),
                workflow: SOURCE_WORKFLOW.into(),
                git_ref: "refs/heads/main".into(),
                run_id: "42".into(),
                run_attempt: attempt,
            },
            result: passing_result(kind, digest, now),
            observed_at: now,
        })
        .await
        .expect("record producer evidence");
}

/// Gives the run a qualified candidate: build, tests, smoke and the verified pair.
pub async fn seed_qualified_candidate(
    app: &PgPool,
    admin: &PgPool,
    clock: SharedClock,
    project: ProjectId,
    run: RunId,
    digest: &str,
) {
    for kind in [
        EvidenceKind::Build,
        EvidenceKind::Tests,
        EvidenceKind::Smoke,
    ] {
        record_producer_evidence(app, clock.clone(), project, run, kind, digest, 1).await;
    }
    let sha = |c: char| c.to_string().repeat(40);
    let verdict_id =
        insert_passed_verdict(admin, project, run, &sha('c'), &sha('d'), &sha('e')).await;
    PgReleaseEvidence::new(app.clone(), clock)
        .record_pair_evidence(
            &Actor::Orchestrator("orchestrator-1".into()),
            PairEvidence {
                project,
                run,
                merged_sha: release_source_sha(),
                merged_tree_sha: sha('e'),
                verdict_id,
            },
        )
        .await
        .expect("record pair evidence");
}

/// The four keys of an approval subject for the newest candidate of the run.
pub async fn candidate_subject(
    app: &PgPool,
    clock: SharedClock,
    project: ProjectId,
    run: RunId,
) -> Value {
    let view = PgReleaseEvidence::new(app.clone(), clock)
        .run_candidate(project, run)
        .await
        .expect("read the candidate")
        .expect("the run has a candidate");
    json!({"target":view.target,"image_digest":view.image_digest,"source_sha":view.source_sha,
        "verification_revision":view.verification_revision.expect("a complete candidate")})
}
