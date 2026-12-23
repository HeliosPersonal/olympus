//! PostgreSQL adapter of [`ProviderAdmin`].

use async_trait::async_trait;
use olympus_app::usage::{
    DisabledAccount, NewProviderAccount, ProviderAdmin, ProviderAdminError, Reactivated, Registered,
};
use olympus_domain::{
    clock::SharedClock,
    domain::actor::Actor,
    ids::{ProjectId, RunId},
    usage::PriceList,
};
use serde_json::json;
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::{
    ids::new_id,
    storage::audit::{self, NewAudit},
    workflow::retry::resume_auth_expired,
};

/// Implements [`ProviderAdmin`] on one pool.
pub struct PgProviderAccounts {
    pool: PgPool,
    clock: SharedClock,
}

impl PgProviderAccounts {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self { pool, clock }
    }

    fn event(
        &self,
        project: ProjectId,
        actor: &Actor,
        event_name: &'static str,
        payload: serde_json::Value,
    ) -> NewAudit {
        NewAudit {
            project_id: Some(project),
            actor: actor.clone(),
            event_name,
            payload,
            occurred_at: self.clock.now(),
        }
    }
}

fn other<E: std::error::Error + Send + Sync + 'static>(error: E) -> ProviderAdminError {
    ProviderAdminError::Adapter(Box::new(error))
}

/// The field of a value that a check of the account table refused.
fn refused_value(error: sqlx::Error) -> ProviderAdminError {
    let constraint = error
        .as_database_error()
        .and_then(|error| error.constraint());
    match constraint {
        Some("provider_account_name_check") => ProviderAdminError::Invalid("name"),
        Some("provider_account_secret_ref_check") => ProviderAdminError::Invalid("secret_ref"),
        Some("provider_account_monthly_fee_usd_micros_check") => {
            ProviderAdminError::Invalid("monthly_fee_usd_micros")
        }
        _ => other(error),
    }
}

async fn project(conn: &mut PgConnection, slug: &str) -> Result<ProjectId, ProviderAdminError> {
    sqlx::query_scalar("SELECT id FROM olympus.project WHERE slug=$1")
        .bind(slug)
        .fetch_optional(conn)
        .await
        .map_err(other)?
        .map(ProjectId::from_uuid)
        .ok_or(ProviderAdminError::UnknownProject)
}

/// The id and status of an account, its row locked.
async fn locked_account(
    conn: &mut PgConnection,
    project: ProjectId,
    name: &str,
) -> Result<(Uuid, String), ProviderAdminError> {
    sqlx::query_as(
        "SELECT id,status FROM olympus.provider_account \
         WHERE project_id=$1 AND name=$2 FOR UPDATE",
    )
    .bind(project.as_uuid())
    .bind(name)
    .fetch_optional(conn)
    .await
    .map_err(other)?
    .ok_or(ProviderAdminError::UnknownAccount)
}

async fn set_status(
    conn: &mut PgConnection,
    account: Uuid,
    status: &str,
    clock: &SharedClock,
) -> Result<(), ProviderAdminError> {
    sqlx::query("UPDATE olympus.provider_account SET status=$2,updated_at=$3 WHERE id=$1")
        .bind(account)
        .bind(status)
        .bind(clock.now())
        .execute(conn)
        .await
        .map_err(other)?;
    Ok(())
}

#[async_trait]
impl ProviderAdmin for PgProviderAccounts {
    async fn register(
        &self,
        actor: &Actor,
        slug: &str,
        new: NewProviderAccount,
    ) -> Result<Registered, ProviderAdminError> {
        let fee = new
            .monthly_fee_usd_micros
            .map(i64::try_from)
            .transpose()
            .map_err(|_| ProviderAdminError::Invalid("monthly_fee_usd_micros"))?;
        let mut tx = self.pool.begin().await.map_err(other)?;
        let project_id = project(&mut tx, slug).await?;
        let id = new_id();
        let inserted = sqlx::query(
            "INSERT INTO olympus.provider_account (id,project_id,name,client,billing_mode,\
             concurrency_limit,secret_ref,monthly_fee_usd_micros,created_at,updated_at) \
             VALUES ($1,$2,$3,'claude_code','subscription',1,$4,$5,$6,$6) \
             ON CONFLICT DO NOTHING",
        )
        .bind(id)
        .bind(project_id.as_uuid())
        .bind(&new.name)
        .bind(&new.secret_ref)
        .bind(fee)
        .bind(self.clock.now())
        .execute(&mut *tx)
        .await
        .map_err(refused_value)?
        .rows_affected();
        if inserted == 0 {
            // The name or the Secret is taken. The same values again are not a conflict.
            let same: Option<Uuid> = sqlx::query_scalar(
                "SELECT id FROM olympus.provider_account WHERE project_id=$1 AND name=$2 \
                 AND secret_ref=$3 AND monthly_fee_usd_micros IS NOT DISTINCT FROM $4",
            )
            .bind(project_id.as_uuid())
            .bind(&new.name)
            .bind(&new.secret_ref)
            .bind(fee)
            .fetch_optional(&mut *tx)
            .await
            .map_err(other)?;
            return Ok(Registered {
                project_id,
                account_id: same.ok_or(ProviderAdminError::Conflict)?,
                created: false,
            });
        }
        let payload = json!({"schema_version":1,"account_id":id,"name":new.name});
        let event = self.event(project_id, actor, "agent.account.registered", payload);
        audit::append(&mut tx, &event).await.map_err(other)?;
        tx.commit().await.map_err(other)?;
        Ok(Registered {
            project_id,
            account_id: id,
            created: true,
        })
    }

    async fn reactivate(
        &self,
        actor: &Actor,
        slug: &str,
        name: &str,
    ) -> Result<Reactivated, ProviderAdminError> {
        let mut tx = self.pool.begin().await.map_err(other)?;
        let project_id = project(&mut tx, slug).await?;
        let (account_id, status) = locked_account(&mut tx, project_id, name).await?;
        if status == "disabled" {
            return Err(ProviderAdminError::Disabled);
        }
        let changed = status == "auth_expired";
        if changed {
            set_status(&mut tx, account_id, "active", &self.clock).await?;
            let payload = json!({"schema_version":1,"account_id":account_id,"name":name});
            let event = self.event(project_id, actor, "agent.account.reactivated", payload);
            audit::append(&mut tx, &event).await.map_err(other)?;
        }
        tx.commit().await.map_err(other)?;

        // Also when nothing changed: an earlier call may have stopped between the two.
        let runs: Vec<Uuid> = sqlx::query_scalar(
            "SELECT id FROM olympus.run WHERE project_id=$1 AND status='blocked' \
             AND status_reason='auth_expired' ORDER BY id",
        )
        .bind(project_id.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(other)?;
        let mut done = Reactivated {
            account_id,
            changed,
            runs_resumed: 0,
            failed_runs: Vec::new(),
        };
        for run in runs.into_iter().map(RunId::from_uuid) {
            match resume_auth_expired(&self.pool, self.clock.as_ref(), run, actor).await {
                Ok(resumed) => done.runs_resumed += usize::from(resumed),
                Err(error) => done.failed_runs.push((run, error.to_string())),
            }
        }
        Ok(done)
    }

    async fn publish_pricing(
        &self,
        actor: &Actor,
        slug: &str,
        prices: PriceList,
    ) -> Result<(ProjectId, i32), ProviderAdminError> {
        let models = serde_json::to_value(prices).map_err(other)?;
        let mut tx = self.pool.begin().await.map_err(other)?;
        let project_id = project(&mut tx, slug).await?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(format!("pricing:{}", project_id.as_uuid()))
            .execute(&mut *tx)
            .await
            .map_err(other)?;
        let revision: i32 = sqlx::query_scalar(
            "INSERT INTO olympus.pricing_revision \
             (id,project_id,revision,models,published_by,published_at) \
             SELECT $1,$2,COALESCE(max(revision),0)+1,$3,$4,$5 \
             FROM olympus.pricing_revision WHERE project_id=$2 RETURNING revision",
        )
        .bind(new_id())
        .bind(project_id.as_uuid())
        .bind(models)
        .bind(actor.as_history_string())
        .bind(self.clock.now())
        .fetch_one(&mut *tx)
        .await
        .map_err(other)?;
        let payload = json!({"schema_version":1,"revision":revision});
        let event = self.event(project_id, actor, "usage.pricing.published", payload);
        audit::append(&mut tx, &event).await.map_err(other)?;
        tx.commit().await.map_err(other)?;
        Ok((project_id, revision))
    }

    async fn disable(
        &self,
        actor: &Actor,
        slug: &str,
        name: &str,
    ) -> Result<DisabledAccount, ProviderAdminError> {
        let mut tx = self.pool.begin().await.map_err(other)?;
        let project_id = project(&mut tx, slug).await?;
        let (account_id, status) = locked_account(&mut tx, project_id, name).await?;
        let changed = status != "disabled";
        if changed {
            set_status(&mut tx, account_id, "disabled", &self.clock).await?;
            let payload = json!({"schema_version":1,"account_id":account_id,"name":name});
            let event = self.event(project_id, actor, "agent.account.disabled", payload);
            audit::append(&mut tx, &event).await.map_err(other)?;
            tx.commit().await.map_err(other)?;
        }
        Ok(DisabledAccount {
            account_id,
            changed,
        })
    }
}
