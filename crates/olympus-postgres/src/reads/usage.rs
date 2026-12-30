//! Recorded usage per finished agent attempt.

use chrono::{DateTime, Utc};
use olympus_domain::ids::ProjectId;
use serde_json::Value;
use sqlx::PgPool;

/// An attempt of an agent step, or any other that was charged or reported usage. A cluster-quota
/// deferral ran no agent, as in the cost read.
pub(super) async fn read(
    pool: &PgPool,
    project: ProjectId,
    since: Option<DateTime<Utc>>,
    limit: u32,
) -> Result<Vec<Value>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT json_build_object('attempt_id',a.id,'run_id',a.run_id,'task_id',r.task_id,\
         'node_key',s.node_key,'role',COALESCE(u.role,j.role,c.role),'model',u.model,\
         'attempt_no',a.attempt_no,'started_at',a.started_at,'finished_at',a.finished_at,\
         'input_tokens',u.input_tokens,'output_tokens',u.output_tokens,\
         'estimate_usd_micros',u.estimate_usd_micros) \
         FROM olympus.attempt a \
         JOIN olympus.step s ON s.id=a.step_id AND s.project_id=a.project_id \
         JOIN olympus.run r ON r.id=a.run_id AND r.project_id=a.project_id \
         LEFT JOIN olympus.attempt_usage u ON u.attempt_id=a.id AND u.project_id=a.project_id \
         LEFT JOIN olympus.agent_job j ON j.attempt_id=a.id AND j.project_id=a.project_id \
         LEFT JOIN olympus.job_charge c ON c.attempt_id=a.id AND c.project_id=a.project_id \
         WHERE a.project_id=$1 AND a.finished_at IS NOT NULL \
         AND ($2::timestamptz IS NULL OR a.finished_at >= $2) \
         AND (s.node_kind='agent' OR u.attempt_id IS NOT NULL OR c.attempt_id IS NOT NULL) \
         AND NOT EXISTS (SELECT 1 FROM olympus.execution_history h \
         WHERE h.run_id=a.run_id AND h.attempt_id=a.id \
         AND h.event_name='workflow.step.deferred' AND h.cause='cluster_quota') \
         ORDER BY a.finished_at DESC, a.id DESC LIMIT $3",
    )
    .bind(project.as_uuid())
    .bind(since)
    .bind(i64::from(limit))
    .fetch_all(pool)
    .await
}
