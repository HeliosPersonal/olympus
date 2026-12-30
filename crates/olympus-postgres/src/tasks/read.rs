//! Task reads: rows are loaded, the state is derived, then filtered and sorted here.

use olympus_app::tasks::{LatestRun, TaskError, TaskFilter, TaskOrder, TaskView};
use olympus_domain::{
    domain::status::RunStatus,
    ids::{ProjectId, RunId, TaskId},
    tasks::{TaskLifecycle, derive, is_queueable, is_startable},
};
use sqlx::{PgConnection, Row, postgres::PgRow};

use super::{
    PgTaskBoard,
    shared::{invalid, other, require_project},
};

const LOAD: &str = "SELECT t.id,t.project_id,t.task_key,t.revision,t.title,t.brief,t.lifecycle::text AS lifecycle,t.priority,t.queue_position,t.budget_usd_micros,t.created_at,t.updated_at,r.id AS run_id,r.status::text AS run_status,r.status_reason AS run_reason,r.workflow_revision,
EXISTS(SELECT 1 FROM olympus.step s CROSS JOIN LATERAL jsonb_array_elements(r.graph->'nodes') n WHERE s.run_id=r.id AND s.node_kind='human' AND s.status='waiting' AND n->>'key'=s.node_key AND n->'config'->>'approval_scope'='production') AS awaiting_approval
FROM olympus.task t
LEFT JOIN LATERAL (SELECT run.id,run.status,run.status_reason,w.revision AS workflow_revision,w.graph FROM olympus.run JOIN olympus.workflow_revision w ON w.id=run.workflow_revision_id WHERE run.task_id=t.id AND run.project_id=t.project_id ORDER BY run.created_at DESC,run.id DESC LIMIT 1) r ON true
WHERE t.project_id=$1 AND ($2::uuid IS NULL OR t.id=$2)";

struct Loaded {
    view: TaskView,
    lifecycle: TaskLifecycle,
}

impl Loaded {
    fn from_row(row: &PgRow) -> Result<Self, TaskError> {
        let lifecycle: String = row.try_get("lifecycle").map_err(other)?;
        let lifecycle: TaskLifecycle = lifecycle.parse().map_err(other)?;
        let latest_run = match row
            .try_get::<Option<uuid::Uuid>, _>("run_id")
            .map_err(other)?
        {
            Some(id) => {
                let status: String = row.try_get("run_status").map_err(other)?;
                Some(LatestRun {
                    id: RunId::from_uuid(id),
                    status: status.parse::<RunStatus>().map_err(other)?,
                    status_reason: row.try_get("run_reason").map_err(other)?,
                    workflow_revision: row.try_get("workflow_revision").map_err(other)?,
                })
            }
            None => None,
        };
        let awaiting = row.try_get("awaiting_approval").map_err(other)?;
        let view = TaskView {
            id: TaskId::from_uuid(row.try_get("id").map_err(other)?),
            project_id: ProjectId::from_uuid(row.try_get("project_id").map_err(other)?),
            task_key: row.try_get("task_key").map_err(other)?,
            revision: row.try_get("revision").map_err(other)?,
            title: row.try_get("title").map_err(other)?,
            brief: row.try_get("brief").map_err(other)?,
            state: derive(
                lifecycle,
                latest_run.as_ref().map(|run| run.status),
                awaiting,
            ),
            queueable: is_queueable(lifecycle),
            priority: row.try_get("priority").map_err(other)?,
            queue_position: row.try_get("queue_position").map_err(other)?,
            latest_run,
            budget_usd_micros: row.try_get("budget_usd_micros").map_err(other)?,
            created_at: row.try_get("created_at").map_err(other)?,
            updated_at: row.try_get("updated_at").map_err(other)?,
        };
        Ok(Self { view, lifecycle })
    }
}

async fn load(
    conn: &mut PgConnection,
    project: ProjectId,
    task: Option<TaskId>,
) -> Result<Vec<Loaded>, TaskError> {
    let rows = sqlx::query(LOAD)
        .bind(project.as_uuid())
        .bind(task.map(|id| id.as_uuid()))
        .fetch_all(conn)
        .await
        .map_err(other)?;
    rows.iter().map(Loaded::from_row).collect()
}

/// The view of a task that the caller's transaction has locked or inserted.
pub(super) async fn view(
    conn: &mut PgConnection,
    project: ProjectId,
    task: TaskId,
) -> Result<TaskView, TaskError> {
    load(conn, project, Some(task))
        .await?
        .pop()
        .map(|loaded| loaded.view)
        .ok_or(TaskError::TaskNotFound)
}

fn sort(tasks: &mut [Loaded], order: TaskOrder) {
    match order {
        TaskOrder::Key => tasks.sort_by(|a, b| a.view.task_key.cmp(&b.view.task_key)),
        TaskOrder::Backlog => tasks.sort_by_key(|task| {
            let view = &task.view;
            (
                view.priority,
                view.queue_position.is_none(),
                view.queue_position,
                view.created_at,
                view.id.as_uuid(),
            )
        }),
    }
}

impl PgTaskBoard {
    pub(super) async fn get_task(
        &self,
        project: ProjectId,
        task: TaskId,
    ) -> Result<Option<TaskView>, TaskError> {
        let mut conn = self.pool.acquire().await.map_err(other)?;
        let found = load(&mut conn, project, Some(task)).await?.pop();
        if found.is_none() {
            require_project(&mut conn, project).await?;
        }
        Ok(found.map(|loaded| loaded.view))
    }

    async fn all(&self, project: ProjectId) -> Result<Vec<Loaded>, TaskError> {
        let mut conn = self.pool.acquire().await.map_err(other)?;
        require_project(&mut conn, project).await?;
        load(&mut conn, project, None).await
    }

    pub(super) async fn list_tasks(
        &self,
        project: ProjectId,
        filter: &TaskFilter,
    ) -> Result<Vec<TaskView>, TaskError> {
        if let Some(q) = &filter.q
            && !(1..=100).contains(&q.chars().count())
        {
            return Err(TaskError::Validation(vec![invalid("q")]));
        }
        let needle = filter.q.as_ref().map(|q| q.to_lowercase());
        let mut tasks = self.all(project).await?;
        tasks.retain(|task| {
            let view = &task.view;
            filter.state.is_none_or(|state| view.state == state)
                && needle.as_ref().is_none_or(|needle| {
                    view.title.to_lowercase().contains(needle)
                        || view.task_key.to_lowercase().contains(needle)
                })
        });
        sort(&mut tasks, filter.order);
        Ok(tasks
            .into_iter()
            .take(filter.limit)
            .map(|task| task.view)
            .collect())
    }

    pub(super) async fn next_ready_task(
        &self,
        project: ProjectId,
    ) -> Result<Option<TaskView>, TaskError> {
        let mut tasks = self.all(project).await?;
        sort(&mut tasks, TaskOrder::Backlog);
        Ok(tasks
            .into_iter()
            .find(|task| {
                let run = task.view.latest_run.as_ref().map(|run| run.status);
                is_startable(task.lifecycle, run)
            })
            .map(|task| task.view))
    }
}
