//! Worker instances and the hold of runs that no live worker can continue.

use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use olympus_app::capacity::{CapacityError, HoldReport, Instance, InstanceRegistry};
use olympus_domain::{
    domain::{actor::Actor, status::RunStatus},
    ids::{ProjectId, RunId},
    workflow::semantics::{
        HoldAction, INSTANCE_LIVE_WINDOW_MS, UNSUPPORTED_SEMANTICS_REASON, hold_action,
    },
};
use sqlx::{PgConnection, Row};

use super::{PgCapacity, other};
use crate::{
    ids::new_id,
    storage::history::{self, NewHistory},
    workflow::reevaluate::{self, RunContext},
};

#[async_trait]
impl InstanceRegistry for PgCapacity {
    async fn heartbeat(&self, instance: &Instance) -> Result<(), CapacityError> {
        sqlx::query("INSERT INTO olympus.orchestrator_instance (worker_id, supported_semantics, current_semantics, started_at, last_seen_at) VALUES ($1,$2,$3,$4,$4) ON CONFLICT (worker_id) DO UPDATE SET supported_semantics = $2, current_semantics = $3, last_seen_at = $4, stopped_at = NULL")
            .bind(&instance.worker_id)
            .bind(&instance.supported_semantics)
            .bind(instance.current_semantics)
            .bind(self.clock.now())
            .execute(&self.pool)
            .await
            .map_err(other)?;
        Ok(())
    }

    async fn stop(&self, worker_id: &str) -> Result<(), CapacityError> {
        sqlx::query(
            "UPDATE olympus.orchestrator_instance SET stopped_at = $2 WHERE worker_id = $1",
        )
        .bind(worker_id)
        .bind(self.clock.now())
        .execute(&self.pool)
        .await
        .map_err(other)?;
        Ok(())
    }

    async fn hold_unsupported_runs(&self, actor: &Actor) -> Result<HoldReport, CapacityError> {
        let now = self.clock.now();
        let seen_after = now - Duration::milliseconds(INSTANCE_LIVE_WINDOW_MS);
        let mut tx = self.pool.begin().await.map_err(other)?;
        let live: Vec<i32> = sqlx::query_scalar("SELECT DISTINCT unnest(supported_semantics) FROM olympus.orchestrator_instance WHERE stopped_at IS NULL AND last_seen_at > $1")
            .bind(seen_after)
            .fetch_all(&mut *tx)
            .await
            .map_err(other)?;
        // Only runs whose version could change their state are locked, so a tick does not
        // contend with claims and commits of the other runs.
        let candidates: Vec<uuid::Uuid> = sqlx::query_scalar("SELECT id FROM olympus.run WHERE (status='running' AND NOT semantics_version = ANY($1)) OR (status='blocked' AND status_reason=$2 AND semantics_version = ANY($1)) ORDER BY id")
            .bind(&live)
            .bind(UNSUPPORTED_SEMANTICS_REASON)
            .fetch_all(&mut *tx)
            .await
            .map_err(other)?;
        let mut report = HoldReport::default();
        for id in candidates {
            let Some(run) = lock_run(&mut tx, id).await.map_err(other)? else {
                continue;
            };
            let action = hold_action(
                run.status,
                run.status_reason.as_deref(),
                run.semantics_version,
                &live,
                run.has_claimed_step,
            );
            match action {
                Some(HoldAction::Hold) => {
                    hold(&mut tx, &run, actor, now).await?;
                    report.held += 1;
                }
                Some(HoldAction::Resume) => {
                    resume(&mut tx, &run, actor, now).await?;
                    report.resumed += 1;
                }
                None => {}
            }
        }
        tx.commit().await.map_err(other)?;
        Ok(report)
    }
}

struct LockedRun {
    id: RunId,
    project_id: ProjectId,
    status: RunStatus,
    status_reason: Option<String>,
    semantics_version: i32,
    has_claimed_step: bool,
}

/// Locks the run unless another transaction holds it; the next tick sees it again.
async fn lock_run(
    conn: &mut PgConnection,
    id: uuid::Uuid,
) -> Result<Option<LockedRun>, sqlx::Error> {
    let Some(row) = sqlx::query("SELECT project_id, status::text AS status, status_reason, semantics_version FROM olympus.run WHERE id=$1 FOR UPDATE SKIP LOCKED")
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?
    else {
        return Ok(None);
    };
    let status: String = row.try_get("status")?;
    // A separate statement: it must see claims committed before the run lock was taken.
    let has_claimed_step = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM olympus.step WHERE run_id=$1 AND status='claimed')",
    )
    .bind(id)
    .fetch_one(&mut *conn)
    .await?;
    Ok(Some(LockedRun {
        id: RunId(id),
        project_id: ProjectId(row.try_get("project_id")?),
        status: serde_json::from_value(serde_json::Value::String(status))
            .map_err(|error| sqlx::Error::Decode(Box::new(error)))?,
        status_reason: row.try_get("status_reason")?,
        semantics_version: row.try_get("semantics_version")?,
        has_claimed_step,
    }))
}

async fn hold(
    conn: &mut PgConnection,
    run: &LockedRun,
    actor: &Actor,
    now: DateTime<Utc>,
) -> Result<(), CapacityError> {
    sqlx::query(
        "UPDATE olympus.run SET status='blocked', status_reason=$2, updated_at=$3 WHERE id=$1",
    )
    .bind(run.id.as_uuid())
    .bind(UNSUPPORTED_SEMANTICS_REASON)
    .bind(now)
    .execute(&mut *conn)
    .await
    .map_err(other)?;
    sqlx::query("INSERT INTO olympus.finding (id,project_id,run_id,kind,severity,summary,detail,created_at) VALUES ($1,$2,$3,'semantics_unsupported','blocking',$4,$5,$6)")
        .bind(new_id())
        .bind(run.project_id.as_uuid())
        .bind(run.id.as_uuid())
        .bind(UNSUPPORTED_SEMANTICS_REASON)
        .bind(serde_json::json!({"semantics_version":run.semantics_version}))
        .bind(now)
        .execute(&mut *conn)
        .await
        .map_err(other)?;
    let event = NewHistory {
        cause: Some(UNSUPPORTED_SEMANTICS_REASON.into()),
        ..transition(run, "workflow.run.held", "running", "blocked", actor, now)
    };
    history::append(conn, &event).await.map_err(other)?;
    Ok(())
}

async fn resume(
    conn: &mut PgConnection,
    run: &LockedRun,
    actor: &Actor,
    now: DateTime<Utc>,
) -> Result<(), CapacityError> {
    sqlx::query(
        "UPDATE olympus.run SET status='running', status_reason=NULL, updated_at=$2 WHERE id=$1",
    )
    .bind(run.id.as_uuid())
    .bind(now)
    .execute(&mut *conn)
    .await
    .map_err(other)?;
    let event = transition(
        run,
        "workflow.run.resumed",
        "blocked",
        "running",
        actor,
        now,
    );
    history::append(conn, &event).await.map_err(other)?;
    let resumed = RunContext {
        project_id: run.project_id,
        run_id: run.id,
        actor,
        now,
    };
    reevaluate::settle(conn, &resumed).await.map_err(other)
}

fn transition(
    run: &LockedRun,
    event_name: &'static str,
    from: &str,
    to: &str,
    actor: &Actor,
    now: DateTime<Utc>,
) -> NewHistory {
    NewHistory {
        project_id: run.project_id,
        run_id: run.id,
        step_id: None,
        attempt_id: None,
        event_name,
        from_status: Some(from.into()),
        to_status: Some(to.into()),
        cause: None,
        actor: actor.clone(),
        payload: serde_json::json!({"schema_version":1}),
        occurred_at: now,
    }
}
