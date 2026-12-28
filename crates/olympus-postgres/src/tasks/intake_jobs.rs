//! The analysis queue: capture, claim, lease expiry, failure and retry.

use chrono::{DateTime, Duration, Utc};
use olympus_app::tasks::{ClaimedAnalysis, JobAttempt, OwnerScope, TaskError, TaskScope};
use olympus_domain::{
    ids::{ProjectId, TaskId},
    tasks::{
        ANALYST_SCHEMA_VERSION, AnalystInput, AnalystMessage, AuthorKind, Brief, FailureCode,
        JobState, TaskState,
    },
};
use sqlx::{PgConnection, Row, types::Json};
use uuid::Uuid;

use super::{
    intake::{PgTaskIntakeStore, lock_owned},
    intake_view::word,
    read,
    shared::{lock_task, other},
};
use crate::ids::new_id;

const LEASE_SECONDS: i64 = 90;
const MAX_ATTEMPTS: u8 = 3;

pub(super) struct NewJob {
    pub scope: TaskScope,
    pub reply_id: Option<Uuid>,
    /// The sequence number of the last message the analyst may see.
    pub cutoff: i64,
    pub at: DateTime<Utc>,
}

/// Queues an analysis of the task as it is now. The caller holds the lock that serializes it.
pub(super) async fn insert(conn: &mut PgConnection, job: NewJob) -> Result<Uuid, TaskError> {
    let task = read::view(conn, job.scope.project, job.scope.task).await?;
    let intake = sqlx::query(
        "SELECT source_text,request->>'locale' AS locale FROM olympus.task_intake WHERE task_id=$1",
    )
    .bind(job.scope.task.as_uuid())
    .fetch_one(&mut *conn)
    .await
    .map_err(other)?;
    let messages: Vec<(String, String)> = sqlx::query_as("SELECT source,body FROM olympus.task_intake_message WHERE task_id=$1 AND seq<=$2 ORDER BY seq")
        .bind(job.scope.task.as_uuid())
        .bind(job.cutoff)
        .fetch_all(&mut *conn)
        .await
        .map_err(other)?;
    let input = AnalystInput {
        schema_version: ANALYST_SCHEMA_VERSION,
        source_text: intake.try_get("source_text").map_err(other)?,
        title: task.title,
        brief: serde_json::from_value::<Brief>(task.brief).map_err(other)?,
        locale: intake.try_get("locale").map_err(other)?,
        messages: messages
            .into_iter()
            .map(|(source, text)| {
                Ok(AnalystMessage {
                    author_kind: word(AuthorKind::parse(&source))?,
                    text,
                })
            })
            .collect::<Result<_, TaskError>>()?,
    };
    let id = new_id();
    sqlx::query("INSERT INTO olympus.task_intake_job (id,project_id,task_id,reply_id,base_revision,cutoff,input,state,attempt,created_at,updated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,'queued',1,$8,$8)")
        .bind(id)
        .bind(job.scope.project.as_uuid())
        .bind(job.scope.task.as_uuid())
        .bind(job.reply_id)
        .bind(task.revision)
        .bind(job.cutoff)
        .bind(Json(input))
        .bind(job.at)
        .execute(conn)
        .await
        .map_err(other)?;
    Ok(id)
}

/// The running job that `attempt` and `lease` still own.
pub(super) struct LeasedJob {
    pub base_revision: i32,
}

/// `None` for a stale claim: another attempt or token, a finished job or an expired lease.
pub(super) async fn leased(
    conn: &mut PgConnection,
    scope: TaskScope,
    attempt: JobAttempt,
    lease: Uuid,
    now: DateTime<Utc>,
) -> Result<Option<LeasedJob>, TaskError> {
    let base: Option<i32> = sqlx::query_scalar("SELECT base_revision FROM olympus.task_intake_job WHERE id=$1 AND task_id=$2 AND project_id=$3 AND state='running' AND attempt=$4 AND lease_token=$5 AND lease_expires_at>$6")
        .bind(attempt.job_id)
        .bind(scope.task.as_uuid())
        .bind(scope.project.as_uuid())
        .bind(i32::from(attempt.attempt))
        .bind(lease)
        .bind(now)
        .fetch_optional(conn)
        .await
        .map_err(other)?;
    Ok(base.map(|base_revision| LeasedJob { base_revision }))
}

impl PgTaskIntakeStore {
    pub(super) async fn claim_job(&self) -> Result<Option<ClaimedAnalysis>, TaskError> {
        loop {
            let mut tx = self.pool.begin().await.map_err(other)?;
            let found: Option<(Uuid, Uuid, Uuid)> = sqlx::query_as("SELECT j.id,j.project_id,j.task_id FROM olympus.task_intake_job j JOIN olympus.task t ON t.id=j.task_id AND t.project_id=j.project_id WHERE j.state='queued' AND t.lifecycle='draft' ORDER BY j.seq LIMIT 1 FOR NO KEY UPDATE OF t SKIP LOCKED")
                .fetch_optional(&mut *tx)
                .await
                .map_err(other)?;
            let Some((job, project, task)) = found else {
                return Ok(None);
            };
            let now = self.clock.now();
            let lease = new_id();
            let claimed: Option<(i32, Json<AnalystInput>)> = sqlx::query_as("UPDATE olympus.task_intake_job SET state='running',lease_token=$2,lease_expires_at=$3,updated_at=$4 WHERE id=$1 AND state='queued' RETURNING attempt,input")
                .bind(job)
                .bind(lease)
                .bind(now + Duration::seconds(LEASE_SECONDS))
                .bind(now)
                .fetch_optional(&mut *tx)
                .await
                .map_err(other)?;
            // Another claimer took the job before the task was locked: look again.
            let Some((attempt, input)) = claimed else {
                continue;
            };
            tx.commit().await.map_err(other)?;
            return Ok(Some(ClaimedAnalysis {
                scope: TaskScope {
                    project: ProjectId::from_uuid(project),
                    task: TaskId::from_uuid(task),
                },
                attempt: JobAttempt {
                    job_id: job,
                    attempt: u8::try_from(attempt).map_err(other)?,
                },
                lease,
                input: input.0,
            }));
        }
    }

    pub(super) async fn expire_jobs(&self) -> Result<u64, TaskError> {
        let now = self.clock.now();
        let due: Vec<(Uuid, Uuid, Uuid)> = sqlx::query_as("SELECT id,project_id,task_id FROM olympus.task_intake_job WHERE state='running' AND lease_expires_at<=$1 ORDER BY seq")
            .bind(now)
            .fetch_all(&self.pool)
            .await
            .map_err(other)?;
        let mut expired = 0;
        for (job, project, task) in due {
            let mut tx = self.pool.begin().await.map_err(other)?;
            lock_task(
                &mut tx,
                ProjectId::from_uuid(project),
                TaskId::from_uuid(task),
            )
            .await?;
            let done = sqlx::query("UPDATE olympus.task_intake_job SET state='failed',failure_code=$2,updated_at=$3 WHERE id=$1 AND state='running' AND lease_expires_at<=$3")
                .bind(job)
                .bind(FailureCode::LeaseExpired.as_str())
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(other)?;
            tx.commit().await.map_err(other)?;
            expired += done.rows_affected();
        }
        Ok(expired)
    }

    pub(super) async fn fail_job(
        &self,
        scope: TaskScope,
        attempt: JobAttempt,
        lease: Uuid,
        code: FailureCode,
    ) -> Result<(), TaskError> {
        let mut tx = self.pool.begin().await.map_err(other)?;
        lock_task(&mut tx, scope.project, scope.task).await?;
        let now = self.clock.now();
        if leased(&mut tx, scope, attempt, lease, now).await?.is_none() {
            return Ok(());
        }
        sqlx::query("UPDATE olympus.task_intake_job SET state='failed',failure_code=$2,updated_at=$3 WHERE id=$1")
            .bind(attempt.job_id)
            .bind(code.as_str())
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(other)?;
        tx.commit().await.map_err(other)
    }

    pub(super) async fn retry_job(
        &self,
        owner: OwnerScope,
        job: Uuid,
        expected_attempt: u8,
    ) -> Result<JobAttempt, TaskError> {
        let scope = owner.scope;
        let mut tx = self.pool.begin().await.map_err(other)?;
        lock_owned(&mut tx, owner).await?;
        let row = sqlx::query("SELECT attempt,state,seq=(SELECT max(seq) FROM olympus.task_intake_job WHERE task_id=$2) AS latest FROM olympus.task_intake_job WHERE id=$1 AND task_id=$2")
            .bind(job)
            .bind(scope.task.as_uuid())
            .fetch_optional(&mut *tx)
            .await
            .map_err(other)?
            .ok_or(TaskError::TaskNotFound)?;
        let attempt =
            u8::try_from(row.try_get::<i32, _>("attempt").map_err(other)?).map_err(other)?;
        // A repeated request gets the attempt it already created.
        if expected_attempt >= 1 && expected_attempt.checked_add(1) == Some(attempt) {
            return Ok(JobAttempt {
                job_id: job,
                attempt,
            });
        }
        let task = read::view(&mut tx, scope.project, scope.task).await?;
        let failed = row.try_get::<String, _>("state").map_err(other)? == JobState::Failed.as_str();
        let latest: bool = row.try_get("latest").map_err(other)?;
        if expected_attempt != attempt
            || !failed
            || !latest
            || attempt >= MAX_ATTEMPTS
            || task.state != TaskState::Draft
        {
            return Err(TaskError::IntakeConflict);
        }
        sqlx::query("UPDATE olympus.task_intake_job SET state='queued',attempt=attempt+1,lease_token=NULL,lease_expires_at=NULL,failure_code=NULL,updated_at=$2 WHERE id=$1")
            .bind(job)
            .bind(self.clock.now())
            .execute(&mut *tx)
            .await
            .map_err(other)?;
        tx.commit().await.map_err(other)?;
        Ok(JobAttempt {
            job_id: job,
            attempt: attempt + 1,
        })
    }
}
