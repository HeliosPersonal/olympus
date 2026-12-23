//! The pull request records: written by succeeded calls, verified webhooks and reconciliation.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_app::tools::{
    DuePullRequest, PullRequestInfo, PullRequestRecords, ToolCall, ToolLedgerError,
};
use olympus_domain::{
    clock::SharedClock,
    domain::actor::Actor,
    ids::{ProjectId, RunId},
    tools::{GithubEvent, PrState, PullRequestChange, PullRequestStatus, apply_change},
};
use serde_json::json;
use sqlx::{PgConnection, PgPool, Row, postgres::PgRow};
use uuid::Uuid;

use super::{grants::word, ledger};
use crate::{
    ids::new_id,
    storage::{
        StorageError,
        history::{self, NewHistory},
    },
};

const COLUMNS: &str = "SELECT id,project_id,run_id,head_sha,base_ref,state,check_state,\
    review_state,provider_updated_at FROM olympus.pull_request";

/// The row of the run and role, after a push moved its branch.
pub(super) async fn pushed(
    conn: &mut PgConnection,
    call: &ToolCall,
    head_sha: &str,
    flagged: &[String],
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE olympus.pull_request SET head_sha=$3,flagged_paths=$4,flagged_head_sha=$3,\
         check_state='pending',reconcile_after=$5,updated_at=$5,revision=revision+1 \
         WHERE run_id=$1 AND role=$2 AND repository=$6",
    )
    .bind(call.run_id.as_uuid())
    .bind(call.request.role.as_str())
    .bind(head_sha)
    .bind(flagged)
    .bind(now)
    .bind(&call.request.repository)
    .execute(conn)
    .await?;
    Ok(())
}

/// A new row. The flagged paths are those of the last push of the branch.
pub(super) async fn opened(
    conn: &mut PgConnection,
    actor: &Actor,
    call: &ToolCall,
    info: &PullRequestInfo,
    now: DateTime<Utc>,
) -> Result<(), StorageError> {
    let (flagged, flagged_head): (sqlx::types::Json<Vec<String>>, String) = sqlx::query_as(
        "SELECT result->'flagged',result->>'sha' FROM olympus.tool_call \
         WHERE run_id=$1 AND role=$2 AND repository=$3 AND operation='git_push' \
         AND state='succeeded' ORDER BY finished_at DESC,id DESC LIMIT 1",
    )
    .bind(call.run_id.as_uuid())
    .bind(call.request.role.as_str())
    .bind(&call.request.repository)
    .fetch_one(&mut *conn)
    .await?;
    let id = new_id();
    let inserted = sqlx::query(
        "INSERT INTO olympus.pull_request (id,project_id,run_id,role,repository,number,url,\
         head_ref,base_ref,head_sha,state,check_state,review_state,flagged_paths,\
         flagged_head_sha,provider_updated_at,reconcile_after,created_at,updated_at) \
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,'none','none',$12,$13,$14,$15,$15,$15) \
         ON CONFLICT DO NOTHING",
    )
    .bind(id)
    .bind(call.project_id.as_uuid())
    .bind(call.run_id.as_uuid())
    .bind(call.request.role.as_str())
    .bind(&call.request.repository)
    .bind(info.number)
    .bind(&info.url)
    .bind(&info.head_ref)
    .bind(&info.base_ref)
    .bind(&info.head_sha)
    .bind(info.state.as_str())
    .bind(flagged.0)
    .bind(flagged_head)
    .bind(info.updated_at)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    // A row of the run and role is there already, so the history of its opening is too.
    if inserted.rows_affected() == 0 {
        return Ok(());
    }
    let event = NewHistory {
        project_id: call.project_id,
        run_id: call.run_id,
        step_id: Some(call.step_id),
        attempt_id: Some(call.attempt_id),
        event_name: "delivery.pull_request.opened",
        from_status: None,
        to_status: None,
        cause: None,
        actor: actor.clone(),
        payload: json!({
            "schema_version": 1,
            "pull_request_id": id,
            "number": info.number,
            "role": call.request.role.as_str(),
        }),
        occurred_at: now,
    };
    history::append(conn, &event).await?;
    Ok(())
}

pub(super) async fn updated(
    conn: &mut PgConnection,
    call: &ToolCall,
    info: &PullRequestInfo,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE olympus.pull_request SET provider_updated_at=$4,updated_at=$5,revision=revision+1 \
         WHERE run_id=$1 AND role=$2 AND number=$3 AND provider_updated_at<$4",
    )
    .bind(call.run_id.as_uuid())
    .bind(call.request.role.as_str())
    .bind(info.number)
    .bind(info.updated_at)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

/// A locked row and what it says.
struct Record {
    id: Uuid,
    project_id: ProjectId,
    run_id: RunId,
    status: PullRequestStatus,
}

fn decode(row: &PgRow) -> Result<Record, sqlx::Error> {
    Ok(Record {
        id: row.try_get("id")?,
        project_id: ProjectId(row.try_get("project_id")?),
        run_id: RunId(row.try_get("run_id")?),
        status: PullRequestStatus {
            head_sha: row.try_get("head_sha")?,
            base_ref: row.try_get("base_ref")?,
            state: word(row.try_get("state")?)?,
            check_state: word(row.try_get("check_state")?)?,
            review_state: word(row.try_get("review_state")?)?,
            provider_updated_at: row.try_get("provider_updated_at")?,
        },
    })
}

/// The names of the columns that differ, sorted.
fn changed_fields(before: &PullRequestStatus, after: &PullRequestStatus) -> Vec<&'static str> {
    [
        ("base_ref", before.base_ref != after.base_ref),
        ("check_state", before.check_state != after.check_state),
        ("head_sha", before.head_sha != after.head_sha),
        (
            "provider_updated_at",
            before.provider_updated_at != after.provider_updated_at,
        ),
        ("review_state", before.review_state != after.review_state),
        ("state", before.state != after.state),
    ]
    .into_iter()
    .filter_map(|(name, differs)| differs.then_some(name))
    .collect()
}

/// One update of a locked row: its status, when it is next read and its revision. A status
/// that differs also writes a history event. Returns whether it differed.
async fn write(
    conn: &mut PgConnection,
    record: &Record,
    status: &PullRequestStatus,
    reconcile_after: Option<DateTime<Utc>>,
    source: &'static str,
    actor: &Actor,
    now: DateTime<Utc>,
) -> Result<bool, StorageError> {
    let fields = changed_fields(&record.status, status);
    let changed = !fields.is_empty();
    sqlx::query(
        "UPDATE olympus.pull_request SET head_sha=$2,base_ref=$3,state=$4,check_state=$5,\
         review_state=$6,provider_updated_at=$7,reconcile_after=$8,revision=revision+1,\
         updated_at=CASE WHEN $9 THEN $10 ELSE updated_at END WHERE id=$1",
    )
    .bind(record.id)
    .bind(&status.head_sha)
    .bind(&status.base_ref)
    .bind(status.state.as_str())
    .bind(status.check_state.as_str())
    .bind(status.review_state.as_str())
    .bind(status.provider_updated_at)
    .bind(reconcile_after)
    .bind(changed)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    if !changed {
        return Ok(false);
    }
    let event = NewHistory {
        project_id: record.project_id,
        run_id: record.run_id,
        step_id: None,
        attempt_id: None,
        event_name: "tool.pull_request.updated",
        from_status: None,
        to_status: None,
        cause: None,
        actor: actor.clone(),
        payload: json!({
            "schema_version": 1,
            "pull_request_id": record.id,
            "source": source,
            "fields": fields,
        }),
        occurred_at: now,
    };
    history::append(conn, &event).await?;
    Ok(true)
}

/// Applies a verified event to every row that it concerns and makes each due.
pub(crate) async fn apply_event(
    conn: &mut PgConnection,
    event: &GithubEvent,
    now: DateTime<Utc>,
) -> Result<(), StorageError> {
    let repository = "lower(repository)=lower($1)";
    let rows = match &event.change {
        PullRequestChange::Changed { number, .. } | PullRequestChange::Reviewed { number, .. } => {
            sqlx::query(&format!(
                "{COLUMNS} WHERE {repository} AND number=$2 ORDER BY id FOR UPDATE"
            ))
            .bind(&event.repository)
            .bind(number)
            .fetch_all(&mut *conn)
            .await?
        }
        PullRequestChange::Checked { head_sha, .. } => {
            sqlx::query(&format!(
                "{COLUMNS} WHERE {repository} AND head_sha=$2 AND state='open' \
                 ORDER BY id FOR UPDATE"
            ))
            .bind(&event.repository)
            .bind(head_sha)
            .fetch_all(&mut *conn)
            .await?
        }
    };
    let actor = Actor::Machine("github-webhook".to_owned());
    for row in &rows {
        let record = decode(row)?;
        let status = apply_change(&record.status, &event.change);
        let status = status.as_ref().unwrap_or(&record.status);
        write(conn, &record, status, Some(now), "webhook", &actor, now).await?;
    }
    Ok(())
}

/// Implements [`PullRequestRecords`] on one pool.
pub struct PgPullRequests {
    pool: PgPool,
    clock: SharedClock,
}

impl PgPullRequests {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self { pool, clock }
    }

    async fn apply_read(
        &self,
        id: Uuid,
        revision: i64,
        status: &PullRequestStatus,
        next: DateTime<Utc>,
    ) -> Result<bool, StorageError> {
        let mut tx = self.pool.begin().await?;
        let row = sqlx::query(&format!("{COLUMNS} WHERE id=$1 AND revision=$2 FOR UPDATE"))
            .bind(id)
            .bind(revision)
            .fetch_optional(&mut *tx)
            .await?;
        // Someone wrote the row during the read, and what they wrote is newer.
        let Some(row) = row else {
            return Ok(false);
        };
        let record = decode(&row)?;
        let older = status.provider_updated_at < record.status.provider_updated_at;
        let status = if older { &record.status } else { status };
        let open = status.state == PrState::Open;
        let reconcile_after = (older || open).then_some(next);
        let actor = Actor::Orchestrator("reconciliation".to_owned());
        let now = self.clock.now();
        let source = "reconciliation";
        let changed = write(
            &mut tx,
            &record,
            status,
            reconcile_after,
            source,
            &actor,
            now,
        )
        .await?;
        tx.commit().await?;
        Ok(changed)
    }
}

#[async_trait]
impl PullRequestRecords for PgPullRequests {
    async fn due(&self, limit: i64) -> Result<Vec<DuePullRequest>, ToolLedgerError> {
        let rows: Vec<(Uuid, String, i32, i64)> = sqlx::query_as(
            "SELECT id,repository,number,revision FROM olympus.pull_request \
             WHERE reconcile_after<=$1 ORDER BY reconcile_after,id LIMIT $2",
        )
        .bind(self.clock.now())
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(ledger)?;
        Ok(rows
            .into_iter()
            .map(|(id, repository, number, revision)| DuePullRequest {
                id,
                repository,
                number,
                revision,
            })
            .collect())
    }

    async fn store(
        &self,
        id: Uuid,
        revision: i64,
        status: &PullRequestStatus,
        next: DateTime<Utc>,
    ) -> Result<bool, ToolLedgerError> {
        self.apply_read(id, revision, status, next)
            .await
            .map_err(ledger)
    }

    async fn postpone(
        &self,
        id: Uuid,
        revision: i64,
        next: DateTime<Utc>,
    ) -> Result<bool, ToolLedgerError> {
        let postponed = sqlx::query(
            "UPDATE olympus.pull_request SET reconcile_after=$3,revision=revision+1 \
             WHERE id=$1 AND revision=$2",
        )
        .bind(id)
        .bind(revision)
        .bind(next)
        .execute(&self.pool)
        .await
        .map_err(ledger)?;
        Ok(postponed.rows_affected() == 1)
    }
}
