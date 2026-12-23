//! The cost read from the charges and the usage of the attempts.

use std::collections::HashMap;

use async_trait::async_trait;
use olympus_app::{
    cost::{Breakdown, CostError, CostSource, PullRequestCost, RunCost, TaskCost},
    usage::UsageError,
};
use olympus_domain::{
    ids::{ProjectId, RunId, TaskId},
    usage::{AttemptFigures, summarize},
};
use sqlx::{PgConnection, PgPool, Row, postgres::PgRow};
use uuid::Uuid;

/// Implements [`CostSource`] on one pool.
pub struct PgCostSource {
    pool: PgPool,
}

impl PgCostSource {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn cost<E: std::error::Error + Send + Sync + 'static>(error: E) -> CostError {
    CostError(Box::new(error))
}

/// An attempt that was charged or reported usage.
struct Attempt {
    task_id: TaskId,
    role: Option<String>,
    figures: AttemptFigures,
}

/// The stored amounts and counts are never negative.
fn amount(row: &PgRow, column: &str) -> Result<Option<u64>, sqlx::Error> {
    Ok(row
        .try_get::<Option<i64>, _>(column)?
        .map(i64::unsigned_abs))
}

fn attempt(row: &PgRow) -> Result<Attempt, sqlx::Error> {
    Ok(Attempt {
        task_id: TaskId(row.try_get("task_id")?),
        role: row.try_get("role")?,
        figures: AttemptFigures {
            has_job: row.try_get("has_job")?,
            complete: row.try_get("complete")?,
            input: amount(row, "input_tokens")?,
            output: amount(row, "output_tokens")?,
            estimate: amount(row, "estimate_usd_micros")?,
            revision: row.try_get("pricing_revision")?,
            share: amount(row, "share_usd_micros")?,
        },
    })
}

/// The attempts of the project in this run, or in the runs of these tasks. A cluster-quota
/// deferral ran no agent, although its closed Job has a charge.
async fn attempts(
    conn: &mut PgConnection,
    project: ProjectId,
    run: Option<RunId>,
    tasks: Option<&[Uuid]>,
) -> Result<Vec<Attempt>, sqlx::Error> {
    sqlx::query(
        "SELECT r.task_id,COALESCE(c.role,u.role) AS role,\
         c.attempt_id IS NOT NULL OR u.billing_mode='subscription' AS has_job,\
         COALESCE(u.complete,false) AS complete,u.input_tokens,u.output_tokens,\
         u.estimate_usd_micros,u.pricing_revision,c.share_usd_micros \
         FROM (SELECT attempt_id,run_id,project_id FROM olympus.job_charge \
         UNION SELECT attempt_id,run_id,project_id FROM olympus.attempt_usage) a \
         JOIN olympus.run r ON r.id=a.run_id AND r.project_id=a.project_id \
         LEFT JOIN olympus.job_charge c ON c.attempt_id=a.attempt_id \
         LEFT JOIN olympus.attempt_usage u ON u.attempt_id=a.attempt_id \
         WHERE a.project_id=$1 AND ($2::uuid IS NULL OR a.run_id=$2) \
         AND ($3::uuid[] IS NULL OR r.task_id=ANY($3)) \
         AND NOT EXISTS (SELECT 1 FROM olympus.execution_history h \
         WHERE h.run_id=a.run_id AND h.attempt_id=a.attempt_id \
         AND h.event_name='workflow.step.deferred' AND h.cause='cluster_quota')",
    )
    .bind(project.as_uuid())
    .bind(run.map(|run| run.as_uuid()))
    .bind(tasks)
    .fetch_all(conn)
    .await?
    .iter()
    .map(attempt)
    .collect()
}

fn summary<'a>(attempts: impl Iterator<Item = &'a Attempt>) -> Option<Breakdown> {
    let figures: Vec<AttemptFigures> = attempts.map(|attempt| attempt.figures.clone()).collect();
    summarize(&figures)
}

fn estimate(usage: Option<&Breakdown>) -> Option<u64> {
    usage.and_then(|usage| usage.api_equivalent_usd_micros)
}

/// The integration pull request holds the work of every role.
fn pull_request(row: &PgRow, attempts: &[Attempt]) -> Result<PullRequestCost, sqlx::Error> {
    let role: String = row.try_get("role")?;
    let number: i32 = row.try_get("number")?;
    let usage = summary(
        attempts
            .iter()
            .filter(|attempt| role == "integration" || attempt.role.as_ref() == Some(&role)),
    );
    Ok(PullRequestCost {
        number: number.unsigned_abs(),
        url: row.try_get("url")?,
        usd_micros: estimate(usage.as_ref()),
        usage,
    })
}

/// The estimate of the whole run, cut to `i64::MAX`. `None` unless every attempt has a
/// complete usage with a price, and for a run of another project.
pub async fn run_usd_micros(
    pool: &PgPool,
    project: ProjectId,
    run: RunId,
) -> Result<Option<i64>, UsageError> {
    let other = |error: sqlx::Error| UsageError(Box::new(error));
    let mut conn = pool.acquire().await.map_err(other)?;
    let found = attempts(&mut conn, project, Some(run), None)
        .await
        .map_err(other)?;
    let whole = summary(found.iter())
        .filter(|usage| usage.incomplete_attempts == 0 && usage.unpriced_attempts == 0);
    Ok(estimate(whole.as_ref()).map(|sum| i64::try_from(sum).unwrap_or(i64::MAX)))
}

#[async_trait]
impl CostSource for PgCostSource {
    async fn run_cost(&self, project: ProjectId, run: RunId) -> Result<Option<RunCost>, CostError> {
        let mut tx = self.pool.begin().await.map_err(cost)?;
        let found = attempts(&mut tx, project, Some(run), None)
            .await
            .map_err(cost)?;
        let Some(usage) = summary(found.iter()) else {
            return Ok(None);
        };
        let pull_requests = sqlx::query(
            "SELECT role,number,url FROM olympus.pull_request \
             WHERE project_id=$1 AND run_id=$2 ORDER BY number",
        )
        .bind(project.as_uuid())
        .bind(run.as_uuid())
        .fetch_all(&mut *tx)
        .await
        .map_err(cost)?
        .iter()
        .map(|row| pull_request(row, &found))
        .collect::<Result<_, _>>()
        .map_err(cost)?;
        tx.commit().await.map_err(cost)?;
        Ok(Some(RunCost {
            run_usd_micros: usage.api_equivalent_usd_micros,
            pull_requests,
            usage: Some(usage),
        }))
    }

    async fn task_costs(
        &self,
        project: ProjectId,
        tasks: &[TaskId],
    ) -> Result<HashMap<TaskId, TaskCost>, CostError> {
        let ids: Vec<Uuid> = tasks.iter().map(|task| task.0).collect();
        let mut conn = self.pool.acquire().await.map_err(cost)?;
        let found = attempts(&mut conn, project, None, Some(&ids))
            .await
            .map_err(cost)?;
        Ok(tasks
            .iter()
            .filter_map(|task| {
                let usage = summary(found.iter().filter(|attempt| attempt.task_id == *task))?;
                let cost = TaskCost {
                    usd_micros: usage.api_equivalent_usd_micros,
                    usage: Some(usage),
                };
                Some((*task, cost))
            })
            .collect())
    }
}
