//! SQL of the delivery evidence of a run: its role branches and verified commit pairs.

use olympus_app::reads::{BranchEvidence, DeliveryEvidence, VerdictEvidence};
use olympus_domain::{
    evidence::{
        InvalidationReason, StatusFacts, VerdictOutcome, VerdictRow, VerdictStatus, verdict_status,
    },
    ids::{ArtifactId, AttemptId, ProjectId, RunId, StepId, TaskId},
};
use sqlx::{PgConnection, PgPool, Row, postgres::PgRow, types::Json};
use uuid::Uuid;

/// Reads one snapshot, so the statuses belong to the branches beside them.
pub(super) async fn read(
    pool: &PgPool,
    project: ProjectId,
    run: RunId,
) -> Result<Option<DeliveryEvidence>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(&mut *tx)
        .await?;
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM olympus.run WHERE id=$1 AND project_id=$2)",
    )
    .bind(run.as_uuid())
    .bind(project.as_uuid())
    .fetch_one(&mut *tx)
    .await?;
    if !exists {
        return Ok(None);
    }
    let branches = branches(&mut tx, project, run).await?;
    let verdicts = verdicts(&mut tx, project, run, &branches).await?;
    tx.commit().await?;
    Ok(Some(DeliveryEvidence {
        run_id: run,
        branches,
        verdicts,
    }))
}

async fn branches(
    conn: &mut PgConnection,
    project: ProjectId,
    run: RunId,
) -> Result<Vec<BranchEvidence>, sqlx::Error> {
    sqlx::query(
        "SELECT b.role,b.branch,b.base_sha,(SELECT h.head_sha FROM olympus.role_branch_head h \
         WHERE h.role_branch_id=b.id ORDER BY h.seq DESC LIMIT 1) AS head_sha \
         FROM olympus.role_branch b WHERE b.run_id=$1 AND b.project_id=$2 \
         AND b.role IN ('developer','qa') ORDER BY b.role",
    )
    .bind(run.as_uuid())
    .bind(project.as_uuid())
    .fetch_all(conn)
    .await?
    .iter()
    .map(|row| {
        Ok(BranchEvidence {
            role: row.try_get("role")?,
            branch: row.try_get("branch")?,
            base_sha: row.try_get("base_sha")?,
            head_sha: row.try_get("head_sha")?,
        })
    })
    .collect()
}

/// The verdicts, newest first, judged against the newest brief and heads. Git is not read.
async fn verdicts(
    conn: &mut PgConnection,
    project: ProjectId,
    run: RunId,
    branches: &[BranchEvidence],
) -> Result<Vec<VerdictEvidence>, sqlx::Error> {
    let brief: Option<(Uuid, i32)> = sqlx::query_as(
        "SELECT id,revision FROM olympus.analyst_brief WHERE run_id=$1 AND project_id=$2 \
         ORDER BY revision DESC LIMIT 1",
    )
    .bind(run.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    // A verdict names a brief of its run, so a run without a brief has no verdict.
    let Some((brief_id, brief_revision)) = brief else {
        return Ok(Vec::new());
    };
    let head = |role: &str, base: &str| {
        branches
            .iter()
            .find(|branch| branch.role == role)
            .and_then(|branch| branch.head_sha.clone())
            .unwrap_or_else(|| base.to_owned())
    };
    sqlx::query(
        "SELECT * FROM olympus.verification_verdict WHERE run_id=$1 AND project_id=$2 \
         ORDER BY seq DESC",
    )
    .bind(run.as_uuid())
    .bind(project.as_uuid())
    .fetch_all(conn)
    .await?
    .iter()
    .map(|row| {
        let verdict = decode(row)?;
        let facts = StatusFacts {
            brief_id,
            brief_revision,
            developer_head: head("developer", &verdict.base_sha),
            qa_head: head("qa", &verdict.base_sha),
            git: None,
        };
        Ok(evidence(verdict, &facts))
    })
    .collect()
}

fn evidence(verdict: VerdictRow, facts: &StatusFacts) -> VerdictEvidence {
    let (status, reasons) = match verdict_status(&verdict, facts) {
        VerdictStatus::Current => ("current", Vec::new()),
        VerdictStatus::Invalidated(reasons) => {
            ("invalidated", reasons.iter().map(reason).collect())
        }
    };
    VerdictEvidence {
        id: verdict.id,
        outcome: verdict.outcome.as_str(),
        brief_revision: verdict.brief_revision,
        developer_sha: verdict.developer_sha,
        qa_sha: verdict.qa_sha,
        composed_tree_sha: verdict.composed_tree_sha,
        status,
        reasons,
        evidence_artifact_id: verdict.evidence_artifact_id.as_uuid(),
    }
}

fn reason(reason: &InvalidationReason) -> &'static str {
    match reason {
        InvalidationReason::CriteriaSuperseded { .. } => "criteria_superseded",
        InvalidationReason::DeveloperShaChanged { .. } => "developer_sha_changed",
        InvalidationReason::QaShaChanged { .. } => "qa_sha_changed",
        InvalidationReason::TreeChanged { .. } => "tree_changed",
        InvalidationReason::RefMoved { .. } => "ref_moved",
    }
}

fn decode(row: &PgRow) -> Result<VerdictRow, sqlx::Error> {
    let outcome = match row.try_get::<&str, _>("outcome")? {
        "pass" => VerdictOutcome::Pass,
        "fail" => VerdictOutcome::Fail,
        "environment" => VerdictOutcome::Environment,
        other => {
            return Err(sqlx::Error::Decode(
                format!("unknown verdict outcome {other:?}").into(),
            ));
        }
    };
    let Json(checks) = row.try_get("checks")?;
    let Json(qa_check_manifest) = row.try_get("qa_check_manifest")?;
    Ok(VerdictRow {
        id: row.try_get("id")?,
        project_id: ProjectId(row.try_get("project_id")?),
        run_id: RunId(row.try_get("run_id")?),
        task_id: TaskId(row.try_get("task_id")?),
        step_id: StepId(row.try_get("step_id")?),
        attempt_id: AttemptId(row.try_get("attempt_id")?),
        analyst_brief_id: row.try_get("analyst_brief_id")?,
        brief_revision: row.try_get("brief_revision")?,
        base_sha: row.try_get("base_sha")?,
        developer_sha: row.try_get("developer_sha")?,
        qa_sha: row.try_get("qa_sha")?,
        parent_composed_sha: row.try_get("parent_composed_sha")?,
        composed_commit_sha: row.try_get("composed_commit_sha")?,
        composed_tree_sha: row.try_get("composed_tree_sha")?,
        outcome,
        runner_environment: row.try_get("runner_environment")?,
        checks,
        qa_check_manifest,
        evidence_artifact_id: ArtifactId(row.try_get("evidence_artifact_id")?),
    })
}
