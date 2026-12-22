//! PostgreSQL adapter of the capacity ports.

mod instances;
mod settle;

use async_trait::async_trait;
use olympus_app::capacity::{AgentCap, CapacityControl, CapacityError};
use olympus_domain::{clock::SharedClock, domain::actor::Actor};
use sqlx::PgPool;

use crate::storage::{
    audit::{self, NewAudit},
    claims,
};

const MAX_ACTIVE_SQL: &str = "SELECT max_active FROM olympus.capacity WHERE scope = 'agent_jobs'";

fn other<E: std::error::Error + Send + Sync + 'static>(error: E) -> CapacityError {
    CapacityError::Other(Box::new(error))
}

/// Implements [`CapacityControl`] and the instance registry on one pool.
pub struct PgCapacity {
    pool: PgPool,
    clock: SharedClock,
}

impl PgCapacity {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self { pool, clock }
    }
}

#[async_trait]
impl CapacityControl for PgCapacity {
    async fn agent_cap(&self) -> Result<AgentCap, CapacityError> {
        let max_active = sqlx::query_scalar(MAX_ACTIVE_SQL)
            .fetch_one(&self.pool)
            .await
            .map_err(other)?;
        let active = claims::active_agent_slots(&self.pool)
            .await
            .map_err(other)?;
        Ok(AgentCap { max_active, active })
    }

    async fn set_max_active(&self, actor: &Actor, value: i32) -> Result<i32, CapacityError> {
        if !(0..=1000).contains(&value) {
            return Err(CapacityError::OutOfRange(value));
        }
        let mut tx = self.pool.begin().await.map_err(other)?;
        let previous: i32 = sqlx::query_scalar(
            "SELECT max_active FROM olympus.capacity WHERE scope = 'agent_jobs' FOR UPDATE",
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(other)?;
        let now = self.clock.now();
        sqlx::query("UPDATE olympus.capacity SET max_active = $1, updated_by = $2, updated_at = $3 WHERE scope = 'agent_jobs'")
            .bind(value)
            .bind(actor.as_history_string())
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(other)?;
        let event = NewAudit {
            project_id: None,
            actor: actor.clone(),
            event_name: "capacity.agent_jobs.changed",
            payload: serde_json::json!({"schema_version":1,"old":previous,"new":value}),
            occurred_at: now,
        };
        audit::append(&mut tx, &event).await.map_err(other)?;
        tx.commit().await.map_err(other)?;
        Ok(previous)
    }
}
