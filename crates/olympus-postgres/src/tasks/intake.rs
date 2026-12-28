//! PostgreSQL adapter of free-text intake: the port, submission and owner replies.

use async_trait::async_trait;
use olympus_app::tasks::{
    ClaimedAnalysis, IntakeReceipt, IntakeView, JobAttempt, MentionView, OwnerScope,
    ProposalAction, ReplyReceipt, TaskError, TaskIntakeStore, TaskScope,
};
use olympus_domain::{
    clock::SharedClock,
    domain::actor::Actor,
    ids::{MemberId, ProjectId, TaskId},
    tasks::{
        AnalystOutput, Brief, FailureCode, TaskState, ThreadState, is_valid_reply_text,
        is_valid_source_text, provisional_title,
    },
};
use sqlx::{PgConnection, PgPool, Row};
use uuid::Uuid;

use super::{
    intake_jobs::{self, NewJob},
    intake_view, read,
    shared::{invalid, lock_project, lock_task, other},
    write::{Draft, audit_draft, insert_draft},
};
use crate::ids::new_id;

/// Implements [`TaskIntakeStore`] on one pool.
pub struct PgTaskIntakeStore {
    pub(super) pool: PgPool,
    pub(super) clock: SharedClock,
}

impl PgTaskIntakeStore {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self { pool, clock }
    }

    async fn submit_text(
        &self,
        project: ProjectId,
        member: MemberId,
        key: Uuid,
        text: String,
        locale: String,
    ) -> Result<IntakeReceipt, TaskError> {
        if !is_valid_source_text(&text) {
            return Err(TaskError::Validation(vec![invalid("text")]));
        }
        let mut tx = self.pool.begin().await.map_err(other)?;
        lock_project(&mut tx, project).await?;
        let found = sqlx::query("SELECT task_id,source_text FROM olympus.task_intake WHERE project_id=$1 AND member_id=$2 AND idempotency_key=$3")
            .bind(project.as_uuid())
            .bind(member.as_uuid())
            .bind(key)
            .fetch_optional(&mut *tx)
            .await
            .map_err(other)?;
        if let Some(row) = found {
            let stored: String = row.try_get("source_text").map_err(other)?;
            if stored != text {
                return Err(TaskError::IntakeConflict);
            }
            let task = TaskId::from_uuid(row.try_get("task_id").map_err(other)?);
            return receipt(&mut tx, TaskScope { project, task }).await;
        }
        let now = self.clock.now();
        let actor = Actor::Owner(member);
        let title = provisional_title(&text);
        let draft = Draft {
            title: &title,
            brief: Brief::default(),
            actor: &actor,
            at: now,
        };
        let task = insert_draft(&mut tx, project, draft).await?;
        let scope = TaskScope {
            project,
            task: task.id,
        };
        sqlx::query("INSERT INTO olympus.task_intake (task_id,project_id,member_id,source_text,idempotency_key,request,created_at) VALUES ($1,$2,$3,$4,$5,$6,$7)")
            .bind(task.id.as_uuid())
            .bind(project.as_uuid())
            .bind(member.as_uuid())
            .bind(&text)
            .bind(key)
            .bind(serde_json::json!({"text": text, "locale": locale}))
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(other)?;
        let job = NewJob {
            scope,
            reply_id: None,
            cutoff: 0,
            at: now,
        };
        intake_jobs::insert(&mut tx, job).await?;
        let receipt = receipt(&mut tx, scope).await?;
        // The audit append is the last statement of the transaction.
        audit_draft(&mut tx, project, task.id, &actor, now).await?;
        tx.commit().await.map_err(other)?;
        Ok(receipt)
    }

    async fn reply_to_thread(
        &self,
        owner: OwnerScope,
        thread: Uuid,
        key: Uuid,
        text: String,
    ) -> Result<ReplyReceipt, TaskError> {
        if !is_valid_reply_text(&text) {
            return Err(TaskError::Validation(vec![invalid("text")]));
        }
        let scope = owner.scope;
        let mut tx = self.pool.begin().await.map_err(other)?;
        lock_owned(&mut tx, owner).await?;
        // A replay answers before the state of the thread and the jobs is checked.
        let replay = sqlx::query("SELECT m.id,m.body,j.id AS job_id FROM olympus.task_intake_message m JOIN olympus.task_intake_job j ON j.reply_id=m.id WHERE m.task_id=$1 AND m.thread_id=$2 AND m.actor_id=$3 AND m.reply_key=$4")
            .bind(scope.task.as_uuid())
            .bind(thread)
            .bind(owner.member.as_uuid())
            .bind(key)
            .fetch_optional(&mut *tx)
            .await
            .map_err(other)?;
        if let Some(row) = replay {
            if row.try_get::<String, _>("body").map_err(other)? != text {
                return Err(TaskError::IntakeConflict);
            }
            let id = row.try_get("id").map_err(other)?;
            return Ok(ReplyReceipt {
                message: intake_view::message(&mut tx, id).await?,
                job_id: row.try_get("job_id").map_err(other)?,
            });
        }
        let state: Option<String> = sqlx::query_scalar(
            "SELECT state FROM olympus.task_intake_thread WHERE id=$1 AND task_id=$2",
        )
        .bind(thread)
        .bind(scope.task.as_uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(other)?;
        let state = state.ok_or(TaskError::TaskNotFound)?;
        let task = read::view(&mut tx, scope.project, scope.task).await?;
        let busy: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM olympus.task_intake_job WHERE task_id=$1 AND state IN ('queued','running')) OR EXISTS(SELECT 1 FROM olympus.task_intake_change WHERE task_id=$1 AND review='pending')")
            .bind(scope.task.as_uuid())
            .fetch_one(&mut *tx)
            .await
            .map_err(other)?;
        if busy || state != ThreadState::Open.as_str() || task.state != TaskState::Draft {
            return Err(TaskError::IntakeConflict);
        }
        let now = self.clock.now();
        let id = new_id();
        let cutoff: i64 = sqlx::query_scalar("INSERT INTO olympus.task_intake_message (id,project_id,task_id,thread_id,source,actor_id,body,reply_key,created_at) VALUES ($1,$2,$3,$4,'owner',$5,$6,$7,$8) RETURNING seq")
            .bind(id)
            .bind(scope.project.as_uuid())
            .bind(scope.task.as_uuid())
            .bind(thread)
            .bind(owner.member.as_uuid())
            .bind(&text)
            .bind(key)
            .bind(now)
            .fetch_one(&mut *tx)
            .await
            .map_err(other)?;
        let job = NewJob {
            scope,
            reply_id: Some(id),
            cutoff,
            at: now,
        };
        let job_id = intake_jobs::insert(&mut tx, job).await?;
        let message = intake_view::message(&mut tx, id).await?;
        tx.commit().await.map_err(other)?;
        Ok(ReplyReceipt { message, job_id })
    }
}

/// The task and its intake as the running transaction sees them.
pub(super) async fn receipt(
    conn: &mut PgConnection,
    scope: TaskScope,
) -> Result<IntakeReceipt, TaskError> {
    Ok(IntakeReceipt {
        task: read::view(conn, scope.project, scope.task).await?,
        intake: intake_view::load(conn, scope).await?,
    })
}

/// Locks the task row and requires that the member submitted its intake.
pub(super) async fn lock_owned(
    conn: &mut PgConnection,
    owner: OwnerScope,
) -> Result<(), TaskError> {
    let OwnerScope { scope, member } = owner;
    lock_task(conn, scope.project, scope.task).await?;
    require_submitter(conn, scope, member).await
}

pub(super) async fn require_submitter(
    conn: &mut PgConnection,
    scope: TaskScope,
    member: MemberId,
) -> Result<(), TaskError> {
    let found: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM olympus.task_intake WHERE task_id=$1 AND project_id=$2 AND member_id=$3)")
        .bind(scope.task.as_uuid())
        .bind(scope.project.as_uuid())
        .bind(member.as_uuid())
        .fetch_one(conn)
        .await
        .map_err(other)?;
    found.then_some(()).ok_or(TaskError::TaskNotFound)
}

#[async_trait]
impl TaskIntakeStore for PgTaskIntakeStore {
    async fn submit(
        &self,
        project: ProjectId,
        member: MemberId,
        key: Uuid,
        text: String,
        locale: String,
    ) -> Result<IntakeReceipt, TaskError> {
        self.submit_text(project, member, key, text, locale).await
    }

    async fn read(&self, owner: OwnerScope) -> Result<IntakeView, TaskError> {
        self.read_intake(owner).await
    }

    async fn reply(
        &self,
        owner: OwnerScope,
        thread: Uuid,
        key: Uuid,
        text: String,
    ) -> Result<ReplyReceipt, TaskError> {
        self.reply_to_thread(owner, thread, key, text).await
    }

    async fn retry(
        &self,
        owner: OwnerScope,
        job: Uuid,
        expected_attempt: u8,
    ) -> Result<JobAttempt, TaskError> {
        self.retry_job(owner, job, expected_attempt).await
    }

    async fn resolve_proposal(
        &self,
        owner: OwnerScope,
        proposal: Uuid,
        action: ProposalAction,
        expected_revision: i32,
    ) -> Result<IntakeReceipt, TaskError> {
        self.resolve(owner, proposal, action, expected_revision)
            .await
    }

    async fn unread_mentions(
        &self,
        project: ProjectId,
        member: MemberId,
    ) -> Result<Vec<MentionView>, TaskError> {
        self.unread(project, member).await
    }

    async fn read_mention(
        &self,
        project: ProjectId,
        member: MemberId,
        mention: Uuid,
    ) -> Result<(), TaskError> {
        self.mark_read(project, member, mention).await
    }

    async fn claim_next(&self) -> Result<Option<ClaimedAnalysis>, TaskError> {
        self.claim_job().await
    }

    async fn expire_leases(&self) -> Result<u64, TaskError> {
        self.expire_jobs().await
    }

    async fn complete(
        &self,
        scope: TaskScope,
        attempt: JobAttempt,
        lease: Uuid,
        output: AnalystOutput,
    ) -> Result<(), TaskError> {
        self.complete_job(scope, attempt, lease, output).await
    }

    async fn fail(
        &self,
        scope: TaskScope,
        attempt: JobAttempt,
        lease: Uuid,
        code: FailureCode,
    ) -> Result<(), TaskError> {
        self.fail_job(scope, attempt, lease, code).await
    }
}
