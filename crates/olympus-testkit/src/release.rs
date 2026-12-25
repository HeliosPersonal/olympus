//! Fixtures of the release candidate evidence, inserted as the fixture administrator.

use uuid::Uuid;

use olympus_domain::ids::{ProjectId, ReleaseTargetId, RunId};

use crate::{TestDb, new_id};

/// Inserts the release target of `contracts/release/targets/constant-learning-production.json`.
pub async fn seed_release_target(db: &TestDb, project: ProjectId) -> ReleaseTargetId {
    let id = new_id();
    sqlx::query(
        "INSERT INTO olympus.release_target (id, project_id, target_id, namespace, deployment, image_repo, public_host, source_repository, source_workflow, deploy_repository, deploy_workflow, base_digest, created_at, updated_at) \
         VALUES ($1, $2, 'constant-learning-production', 'apps-production', 'constant-learning', 'ghcr.io/heliospersonal/constant-learning', 'constant-learning.devoverflow.org', \
         'HeliosPersonal/constant-learning', 'HeliosPersonal/constant-learning/.github/workflows/candidate-build.yml@refs/heads/main', \
         'HeliosPersonal/infrastructure-helios', '.github/workflows/olympus-deploy.yml', NULL, now(), now())",
    )
    .bind(id)
    .bind(project.as_uuid())
    .execute(&db.admin)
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
    let id = new_id();
    // Unique for each verdict, as the table requires.
    let composed = format!("{:0>40}", id.simple().to_string());
    let parent = format!("{:0>40}", new_id().simple().to_string());
    let mut tx = db.admin.begin().await.expect("begin verdict fixture");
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
