//! Publishing an analyst result, resolving its proposal and closing the intake.

use chrono::{DateTime, Utc};
use olympus_app::tasks::{
    IntakeReceipt, JobAttempt, OwnerScope, ProposalAction, TaskError, TaskScope,
};
use olympus_domain::{
    domain::actor::Actor,
    ids::TaskId,
    tasks::{
        AnalystOutput, Brief, BriefPatch, Content, FieldChange, TaskState, invalid_output_fields,
        merge_patch,
    },
};
use sqlx::{PgConnection, types::Json};
use uuid::Uuid;

use super::{
    intake::{PgTaskIntakeStore, lock_owned, receipt},
    intake_jobs::leased,
    read,
    shared::{invalid, lock_task, other},
    write::revise,
};
use crate::ids::new_id;

const ANALYST: &str = "business-analyst";

/// Asks the question in the open thread and mentions the submitter, or resolves the thread.
async fn follow_up(
    conn: &mut PgConnection,
    scope: TaskScope,
    job: Uuid,
    question: Option<&str>,
    at: DateTime<Utc>,
) -> Result<(), TaskError> {
    let Some(question) = question else {
        sqlx::query("UPDATE olympus.task_intake_thread SET state='resolved' WHERE task_id=$1 AND state='open'")
            .bind(scope.task.as_uuid())
            .execute(conn)
            .await
            .map_err(other)?;
        return Ok(());
    };
    let open: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM olympus.task_intake_thread WHERE task_id=$1 AND state='open'",
    )
    .bind(scope.task.as_uuid())
    .fetch_optional(&mut *conn)
    .await
    .map_err(other)?;
    let thread = match open {
        Some(thread) => thread,
        None => {
            let thread = new_id();
            sqlx::query("INSERT INTO olympus.task_intake_thread (id,project_id,task_id,state,created_at) VALUES ($1,$2,$3,'open',$4)")
                .bind(thread)
                .bind(scope.project.as_uuid())
                .bind(scope.task.as_uuid())
                .bind(at)
                .execute(&mut *conn)
                .await
                .map_err(other)?;
            thread
        }
    };
    let message = new_id();
    sqlx::query("INSERT INTO olympus.task_intake_message (id,project_id,task_id,thread_id,source,body,job_id,created_at) VALUES ($1,$2,$3,$4,'analyst',$5,$6,$7)")
        .bind(message)
        .bind(scope.project.as_uuid())
        .bind(scope.task.as_uuid())
        .bind(thread)
        .bind(question)
        .bind(job)
        .bind(at)
        .execute(&mut *conn)
        .await
        .map_err(other)?;
    sqlx::query("INSERT INTO olympus.task_intake_mention (id,project_id,task_id,thread_id,message_id,job_id,recipient_id,created_at) SELECT $1,project_id,task_id,$3,$4,$5,member_id,$6 FROM olympus.task_intake WHERE task_id=$2")
        .bind(new_id())
        .bind(scope.task.as_uuid())
        .bind(thread)
        .bind(message)
        .bind(job)
        .bind(at)
        .execute(conn)
        .await
        .map_err(other)?;
    Ok(())
}

async fn content(conn: &mut PgConnection, scope: TaskScope) -> Result<(Content, i32), TaskError> {
    let task = read::view(conn, scope.project, scope.task).await?;
    let content = Content {
        title: task.title,
        brief: serde_json::from_value::<Brief>(task.brief).map_err(other)?,
    };
    Ok((content, task.revision))
}

struct NewChange<'a> {
    scope: TaskScope,
    job: Uuid,
    base_revision: i32,
    revision: Option<i32>,
    fields: &'a [FieldChange],
    review: Option<&'static str>,
    at: DateTime<Utc>,
}

async fn record(conn: &mut PgConnection, change: NewChange<'_>) -> Result<(), TaskError> {
    sqlx::query("INSERT INTO olympus.task_intake_change (id,project_id,task_id,job_id,base_revision,revision,fields,review,created_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)")
        .bind(new_id())
        .bind(change.scope.project.as_uuid())
        .bind(change.scope.task.as_uuid())
        .bind(change.job)
        .bind(change.base_revision)
        .bind(change.revision)
        .bind(Json(change.fields))
        .bind(change.review)
        .bind(change.at)
        .execute(conn)
        .await
        .map_err(other)?;
    Ok(())
}

/// Cancels the analysis and supersedes the proposal and questions of a task that leaves draft.
/// The caller holds the lock of the task row. A task without an intake is unaffected.
pub(super) async fn close_intake(
    conn: &mut PgConnection,
    task: TaskId,
    at: DateTime<Utc>,
) -> Result<(), TaskError> {
    sqlx::query("UPDATE olympus.task_intake_job SET state='cancelled',updated_at=$2 WHERE task_id=$1 AND state IN ('queued','running')")
        .bind(task.as_uuid())
        .bind(at)
        .execute(&mut *conn)
        .await
        .map_err(other)?;
    sqlx::query("UPDATE olympus.task_intake_change SET review='superseded' WHERE task_id=$1 AND review='pending'")
        .bind(task.as_uuid())
        .execute(&mut *conn)
        .await
        .map_err(other)?;
    sqlx::query(
        "UPDATE olympus.task_intake_thread SET state='resolved' WHERE task_id=$1 AND state='open'",
    )
    .bind(task.as_uuid())
    .execute(conn)
    .await
    .map_err(other)?;
    Ok(())
}

/// The patch reduced to the fields that `listed` names.
fn only(patch: BriefPatch, listed: &[FieldChange]) -> BriefPatch {
    let named = |name: &str| listed.iter().any(|change| change.field == name);
    BriefPatch {
        title: patch.title.filter(|_| named("title")),
        notes: patch.notes.filter(|_| named("notes")),
        expected_result: patch.expected_result.filter(|_| named("expected_result")),
        acceptance_criteria: patch
            .acceptance_criteria
            .filter(|_| named("acceptance_criteria")),
    }
}

impl PgTaskIntakeStore {
    pub(super) async fn complete_job(
        &self,
        scope: TaskScope,
        attempt: JobAttempt,
        lease: Uuid,
        output: AnalystOutput,
    ) -> Result<(), TaskError> {
        let mut tx = self.pool.begin().await.map_err(other)?;
        lock_task(&mut tx, scope.project, scope.task).await?;
        let now = self.clock.now();
        let Some(job) = leased(&mut tx, scope, attempt, lease, now).await? else {
            return Ok(());
        };
        if read::view(&mut tx, scope.project, scope.task).await?.state != TaskState::Draft {
            return Ok(());
        }
        let (current, _) = content(&mut tx, scope).await?;
        let fields = invalid_output_fields(&output, &current);
        if !fields.is_empty() {
            return Err(TaskError::Validation(
                fields.into_iter().map(invalid).collect(),
            ));
        }
        let (title, brief): (String, Json<Brief>) = sqlx::query_as(
            "SELECT title,brief FROM olympus.task_revision WHERE task_id=$1 AND revision=$2",
        )
        .bind(scope.task.as_uuid())
        .bind(job.base_revision)
        .fetch_one(&mut *tx)
        .await
        .map_err(other)?;
        let captured = Content {
            title,
            brief: brief.0,
        };
        let merge = merge_patch(&captured, &current, &output.patch);
        let change = NewChange {
            scope,
            job: attempt.job_id,
            base_revision: job.base_revision,
            revision: None,
            fields: &merge.changes,
            review: None,
            at: now,
        };
        if merge.conflict {
            // The whole result, its question included, waits for the owner.
            let change = NewChange {
                review: Some("pending"),
                ..change
            };
            record(&mut tx, change).await?;
        } else {
            if !merge.changes.is_empty() {
                let actor = Actor::Machine(ANALYST.to_owned());
                let task = revise(&mut tx, scope, &merge.next, &actor, now).await?;
                let change = NewChange {
                    revision: Some(task.revision),
                    ..change
                };
                record(&mut tx, change).await?;
            }
            let question = output.question.as_deref();
            follow_up(&mut tx, scope, attempt.job_id, question, now).await?;
        }
        sqlx::query("UPDATE olympus.task_intake_job SET state='completed',result=$2,updated_at=$3 WHERE id=$1")
            .bind(attempt.job_id)
            .bind(Json(&output))
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(other)?;
        tx.commit().await.map_err(other)
    }

    pub(super) async fn resolve(
        &self,
        owner: OwnerScope,
        proposal: Uuid,
        action: ProposalAction,
        expected_revision: i32,
    ) -> Result<IntakeReceipt, TaskError> {
        let scope = owner.scope;
        let mut tx = self.pool.begin().await.map_err(other)?;
        lock_owned(&mut tx, owner).await?;
        type Held = (
            Option<String>,
            Uuid,
            Json<AnalystOutput>,
            Json<Vec<FieldChange>>,
        );
        let (review, job, Json(output), Json(mut fields)): Held = sqlx::query_as("SELECT c.review,c.job_id,j.result,c.fields FROM olympus.task_intake_change c JOIN olympus.task_intake_job j ON j.id=c.job_id WHERE c.id=$1 AND c.task_id=$2 AND c.review IS NOT NULL")
            .bind(proposal)
            .bind(scope.task.as_uuid())
            .fetch_optional(&mut *tx)
            .await
            .map_err(other)?
            .ok_or(TaskError::TaskNotFound)?;
        let draft = read::view(&mut tx, scope.project, scope.task).await?.state == TaskState::Draft;
        if review.as_deref() != Some("pending") || !draft {
            return Err(TaskError::IntakeConflict);
        }
        let now = self.clock.now();
        let (resolution, revision) = match action {
            ProposalAction::Dismiss => ("dismissed", None),
            ProposalAction::Apply => {
                let (current, revision) = content(&mut tx, scope).await?;
                if revision != expected_revision {
                    return Err(TaskError::StaleRevision { current: revision });
                }
                // Only the fields the owner reviewed: the rest may have been edited since.
                let patch = only(output.patch, &fields);
                let merge = merge_patch(&current, &current, &patch);
                fields = merge.changes;
                let applied = if fields.is_empty() {
                    None
                } else {
                    let actor = Actor::Owner(owner.member);
                    let task = revise(&mut tx, scope, &merge.next, &actor, now).await?;
                    Some(task.revision)
                };
                follow_up(&mut tx, scope, job, output.question.as_deref(), now).await?;
                ("applied", applied)
            }
        };
        sqlx::query(
            "UPDATE olympus.task_intake_change SET review=$2,revision=$3,fields=$4 WHERE id=$1",
        )
        .bind(proposal)
        .bind(resolution)
        .bind(revision)
        .bind(Json(&fields))
        .execute(&mut *tx)
        .await
        .map_err(other)?;
        let receipt = receipt(&mut tx, scope).await?;
        tx.commit().await.map_err(other)?;
        Ok(receipt)
    }
}
