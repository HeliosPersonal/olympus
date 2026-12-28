//! Reading the intake view and the mention feed.

use olympus_app::tasks::{
    ActiveJob, ChangeView, IntakeView, MentionView, MessageView, OwnerScope, ProposalView,
    TaskError, TaskScope, ThreadView,
};
use olympus_domain::{
    ids::{MemberId, ProjectId, TaskId},
    tasks::{
        AuthorKind, Brief, FailureCode, FieldChange, IntakeFacts, JobState, TaskState, ThreadState,
        intake_status,
    },
};
use sqlx::{PgConnection, Row, postgres::PgRow, types::Json};
use uuid::Uuid;

use super::{
    intake::{PgTaskIntakeStore, require_submitter},
    read,
    shared::other,
};

/// A stored word that the schema constraints keep within its enum.
pub(super) fn word<T>(value: Option<T>) -> Result<T, TaskError> {
    value.ok_or_else(|| {
        other(sqlx::Error::Decode(
            "unknown intake value in the database".into(),
        ))
    })
}

fn message_of(row: &PgRow) -> Result<MessageView, TaskError> {
    Ok(MessageView {
        id: row.try_get("id").map_err(other)?,
        author_kind: word(AuthorKind::parse(row.try_get("source").map_err(other)?))?,
        author_id: row.try_get("actor_id").map_err(other)?,
        text: row.try_get("body").map_err(other)?,
        created_at: row.try_get("created_at").map_err(other)?,
    })
}

pub(super) async fn message(conn: &mut PgConnection, id: Uuid) -> Result<MessageView, TaskError> {
    let row = sqlx::query(
        "SELECT id,source,actor_id,body,created_at FROM olympus.task_intake_message WHERE id=$1",
    )
    .bind(id)
    .fetch_one(conn)
    .await
    .map_err(other)?;
    message_of(&row)
}

async fn threads(conn: &mut PgConnection, task: TaskId) -> Result<Vec<ThreadView>, TaskError> {
    let rows = sqlx::query(
        "SELECT id,state FROM olympus.task_intake_thread WHERE task_id=$1 ORDER BY created_at,id",
    )
    .bind(task.as_uuid())
    .fetch_all(&mut *conn)
    .await
    .map_err(other)?;
    let messages = sqlx::query("SELECT id,thread_id,source,actor_id,body,created_at FROM olympus.task_intake_message WHERE task_id=$1 ORDER BY seq")
        .bind(task.as_uuid())
        .fetch_all(conn)
        .await
        .map_err(other)?;
    rows.iter()
        .map(|row| {
            let id: Uuid = row.try_get("id").map_err(other)?;
            let mut own = Vec::new();
            for message in &messages {
                if message.try_get::<Uuid, _>("thread_id").map_err(other)? == id {
                    own.push(message_of(message)?);
                }
            }
            Ok(ThreadView {
                id,
                state: word(ThreadState::parse(row.try_get("state").map_err(other)?))?,
                messages: own,
            })
        })
        .collect()
}

async fn changes(conn: &mut PgConnection, task: TaskId) -> Result<Vec<ChangeView>, TaskError> {
    let rows = sqlx::query("SELECT c.job_id,j.reply_id,c.revision,c.fields FROM olympus.task_intake_change c JOIN olympus.task_intake_job j ON j.id=c.job_id WHERE c.task_id=$1 AND c.revision IS NOT NULL ORDER BY c.revision")
        .bind(task.as_uuid())
        .fetch_all(conn)
        .await
        .map_err(other)?;
    rows.iter()
        .map(|row| {
            let fields: Json<Vec<FieldChange>> = row.try_get("fields").map_err(other)?;
            Ok(ChangeView {
                job_id: row.try_get("job_id").map_err(other)?,
                reply_id: row.try_get("reply_id").map_err(other)?,
                revision: row.try_get("revision").map_err(other)?,
                fields: fields.0,
            })
        })
        .collect()
}

/// The pending proposal, with `before` taken from the content the task has now.
async fn proposal(
    conn: &mut PgConnection,
    task: TaskId,
    revision: i32,
    title: &str,
    brief: &serde_json::Value,
) -> Result<Option<ProposalView>, TaskError> {
    let row = sqlx::query(
        "SELECT id,fields FROM olympus.task_intake_change WHERE task_id=$1 AND review='pending'",
    )
    .bind(task.as_uuid())
    .fetch_optional(conn)
    .await
    .map_err(other)?;
    let Some(row) = row else {
        return Ok(None);
    };
    let mut fields: Vec<FieldChange> = row
        .try_get::<Json<Vec<FieldChange>>, _>("fields")
        .map_err(other)?
        .0;
    for field in &mut fields {
        field.before = match field.field.as_str() {
            "title" => serde_json::Value::from(title),
            name => brief[name].clone(),
        };
    }
    Ok(Some(ProposalView {
        id: row.try_get("id").map_err(other)?,
        expected_revision: revision,
        fields,
    }))
}

/// The intake of a task that has one.
pub(super) async fn load(
    conn: &mut PgConnection,
    scope: TaskScope,
) -> Result<IntakeView, TaskError> {
    let source_text: String = sqlx::query_scalar(
        "SELECT source_text FROM olympus.task_intake WHERE task_id=$1 AND project_id=$2",
    )
    .bind(scope.task.as_uuid())
    .bind(scope.project.as_uuid())
    .fetch_optional(&mut *conn)
    .await
    .map_err(other)?
    .ok_or(TaskError::TaskNotFound)?;
    let task = read::view(conn, scope.project, scope.task).await?;
    let closed = task.state != TaskState::Draft;
    let job = sqlx::query("SELECT id,attempt,state,failure_code FROM olympus.task_intake_job WHERE task_id=$1 ORDER BY seq DESC LIMIT 1")
        .bind(scope.task.as_uuid())
        .fetch_one(&mut *conn)
        .await
        .map_err(other)?;
    let latest_job = word(JobState::parse(job.try_get("state").map_err(other)?))?;
    let failure: Option<String> = job.try_get("failure_code").map_err(other)?;
    let shows_job = matches!(
        latest_job,
        JobState::Queued | JobState::Running | JobState::Failed
    );
    let active_job = if shows_job && !closed {
        Some(ActiveJob {
            id: job.try_get("id").map_err(other)?,
            attempt: u8::try_from(job.try_get::<i32, _>("attempt").map_err(other)?)
                .map_err(other)?,
            failure_code: failure.as_deref().and_then(FailureCode::parse),
        })
    } else {
        None
    };
    let threads = threads(conn, scope.task).await?;
    let proposal = proposal(conn, scope.task, task.revision, &task.title, &task.brief).await?;
    let status = intake_status(IntakeFacts {
        closed,
        latest_job,
        pending_proposal: proposal.is_some(),
        open_thread: threads
            .iter()
            .any(|thread| thread.state == ThreadState::Open),
        brief_complete: serde_json::from_value::<Brief>(task.brief)
            .is_ok_and(|brief| brief.is_complete()),
    });
    Ok(IntakeView {
        source_text,
        status,
        active_job,
        threads,
        changes: changes(conn, scope.task).await?,
        proposal,
    })
}

impl PgTaskIntakeStore {
    pub(super) async fn read_intake(&self, owner: OwnerScope) -> Result<IntakeView, TaskError> {
        let mut tx = self.pool.begin().await.map_err(other)?;
        // One snapshot, so that the parts of the view agree.
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(&mut *tx)
            .await
            .map_err(other)?;
        require_submitter(&mut tx, owner.scope, owner.member).await?;
        load(&mut tx, owner.scope).await
    }

    pub(super) async fn unread(
        &self,
        project: ProjectId,
        member: MemberId,
    ) -> Result<Vec<MentionView>, TaskError> {
        let rows = sqlx::query("SELECT id,task_id,thread_id,message_id,created_at FROM olympus.task_intake_mention WHERE project_id=$1 AND recipient_id=$2 AND read_at IS NULL ORDER BY created_at DESC,id DESC LIMIT 50")
            .bind(project.as_uuid())
            .bind(member.as_uuid())
            .fetch_all(&self.pool)
            .await
            .map_err(other)?;
        rows.iter()
            .map(|row| {
                Ok(MentionView {
                    id: row.try_get("id").map_err(other)?,
                    task_id: TaskId::from_uuid(row.try_get("task_id").map_err(other)?),
                    thread_id: row.try_get("thread_id").map_err(other)?,
                    message_id: row.try_get("message_id").map_err(other)?,
                    created_at: row.try_get("created_at").map_err(other)?,
                })
            })
            .collect()
    }

    pub(super) async fn mark_read(
        &self,
        project: ProjectId,
        member: MemberId,
        mention: Uuid,
    ) -> Result<(), TaskError> {
        let done = sqlx::query("UPDATE olympus.task_intake_mention SET read_at=COALESCE(read_at,$4) WHERE id=$1 AND project_id=$2 AND recipient_id=$3")
            .bind(mention)
            .bind(project.as_uuid())
            .bind(member.as_uuid())
            .bind(self.clock.now())
            .execute(&self.pool)
            .await
            .map_err(other)?;
        (done.rows_affected() == 1)
            .then_some(())
            .ok_or(TaskError::TaskNotFound)
    }
}
