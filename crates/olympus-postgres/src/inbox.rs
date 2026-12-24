//! PostgreSQL adapter of the decision inbox. It reads the `decision_inbox_item` view only.

use async_trait::async_trait;
use olympus_app::{
    inbox::{DecisionInbox, InboxFilter, InboxPage},
    reads::{ProjectScope, ReadError},
};
use olympus_domain::{
    ids::{ProjectId, RunId, StepId, TaskId},
    inbox::{InboxItem, InboxKind, actions_for, deep_link},
};
use sqlx::{PgConnection, PgPool, Row, postgres::PgRow};
use uuid::Uuid;

/// Implements [`DecisionInbox`] on one pool.
pub struct PgInbox {
    pool: PgPool,
}

impl PgInbox {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl DecisionInbox for PgInbox {
    async fn list(
        &self,
        scope: &ProjectScope,
        filter: &InboxFilter,
    ) -> Result<InboxPage, ReadError> {
        let mut conn = self.pool.acquire().await.map_err(ReadError::new)?;
        list_on(&mut conn, scope, filter)
            .await
            .map_err(ReadError::new)
    }

    async fn get(
        &self,
        scope: &ProjectScope,
        item_id: &str,
    ) -> Result<Option<InboxItem>, ReadError> {
        let (all, ids) = scope_params(scope);
        sqlx::query(
            "SELECT * FROM decision_inbox_item WHERE item_id=$1 AND ($2 OR project_id = ANY($3))",
        )
        .bind(item_id)
        .bind(all)
        .bind(ids)
        .fetch_optional(&self.pool)
        .await
        .and_then(|row| row.as_ref().map(item).transpose())
        .map_err(ReadError::new)
    }
}

/// The query of `list` on a caller's connection or transaction.
pub async fn list_on(
    conn: &mut PgConnection,
    scope: &ProjectScope,
    filter: &InboxFilter,
) -> Result<InboxPage, sqlx::Error> {
    let (all, ids) = scope_params(scope);
    let kinds: Vec<&str> = filter.kinds.iter().map(|kind| kind.as_str()).collect();
    let rows = sqlx::query("SELECT *, count(*) OVER () AS total FROM decision_inbox_item WHERE ($1 OR project_id = ANY($2)) AND ($3 OR kind = ANY($4)) AND ($5::uuid IS NULL OR project_id = $5) ORDER BY since, item_id LIMIT $6")
        .bind(all)
        .bind(ids)
        .bind(kinds.is_empty())
        .bind(kinds)
        .bind(filter.project_id.map(|id| id.as_uuid()))
        .bind(filter.limit)
        .fetch_all(conn)
        .await?;
    // Every row carries the same count, and no row means no match: the limit is at least 1.
    let total = match rows.first() {
        Some(row) => row.try_get("total")?,
        None => 0,
    };
    let items = rows.iter().map(item).collect::<Result<_, _>>()?;
    Ok(InboxPage { items, total })
}

fn scope_params(scope: &ProjectScope) -> (bool, Vec<Uuid>) {
    match scope {
        ProjectScope::All => (true, Vec::new()),
        ProjectScope::Only(ids) => (false, ids.iter().map(|id| id.as_uuid()).collect()),
    }
}

fn item(row: &PgRow) -> Result<InboxItem, sqlx::Error> {
    let id: String = row.try_get("item_id")?;
    let kind: InboxKind = row
        .try_get::<&str, _>("kind")?
        .parse()
        .map_err(|error| sqlx::Error::Decode(Box::new(error)))?;
    let reason: Option<String> = row.try_get("reason")?;
    Ok(InboxItem {
        actions: actions_for(kind, reason.as_deref()),
        deep_link: deep_link(&id),
        id,
        kind,
        project_id: ProjectId::from_uuid(row.try_get("project_id")?),
        project_slug: row.try_get("project_slug")?,
        task_id: TaskId::from_uuid(row.try_get("task_id")?),
        task_key: row.try_get("task_key")?,
        task_title: row.try_get("task_title")?,
        run_id: RunId::from_uuid(row.try_get("run_id")?),
        step_id: row
            .try_get::<Option<Uuid>, _>("step_id")?
            .map(StepId::from_uuid),
        node_key: row.try_get("node_key")?,
        iteration: row.try_get("iteration")?,
        approval_scope: row.try_get("approval_scope")?,
        reason,
        since: row.try_get("since")?,
        deadline: row.try_get("deadline")?,
        redacted: false,
    })
}
