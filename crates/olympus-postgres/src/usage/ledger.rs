//! PostgreSQL adapter of [`UsageLedger`].

use async_trait::async_trait;
use olympus_app::usage::{AttemptUsage, TokenGate, UsageError, UsageLedger};
use olympus_domain::{
    agent_contract::Usage,
    agent_jobs::JobIds,
    clock::SharedClock,
    domain::actor::Actor,
    profiles::ProfileBudget,
    usage::{PriceList, bound_usage, estimate_usd_micros},
};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use crate::{
    ids::new_id,
    storage::audit::{self, NewAudit},
};

/// Implements [`UsageLedger`] on one pool.
pub struct PgUsageLedger {
    pool: PgPool,
    clock: SharedClock,
}

impl PgUsageLedger {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self { pool, clock }
    }
}

fn other<E: std::error::Error + Send + Sync + 'static>(error: E) -> UsageError {
    UsageError(Box::new(error))
}

/// Who paid for an attempt and in which role, and the token limit of its profile.
struct Attribution {
    role: Option<String>,
    billing_mode: String,
    max_tokens: Option<u64>,
}

/// From the Job and its account. An attempt without a Job is `api_key` in the role of its
/// pinned profile.
async fn attribution(conn: &mut PgConnection, ids: &JobIds) -> Result<Attribution, UsageError> {
    let job: Option<(String, String)> = sqlx::query_as(
        "SELECT j.role,a.billing_mode FROM olympus.agent_job j \
         JOIN olympus.provider_account a ON a.id=j.account_id \
         WHERE j.attempt_id=$1 AND j.project_id=$2",
    )
    .bind(ids.attempt_id.as_uuid())
    .bind(ids.project_id.as_uuid())
    .fetch_optional(&mut *conn)
    .await
    .map_err(other)?;
    let pinned: Option<(String, Value)> = sqlx::query_as(
        "SELECT r.role,r.budget FROM olympus.attempt_pin p \
         JOIN olympus.role_profile_revision r ON r.id=p.profile_id \
         AND r.project_id=p.project_id AND r.revision=p.profile_revision \
         WHERE p.attempt_id=$1 AND p.project_id=$2",
    )
    .bind(ids.attempt_id.as_uuid())
    .bind(ids.project_id.as_uuid())
    .fetch_optional(conn)
    .await
    .map_err(other)?;
    let (pinned_role, max_tokens) = match pinned {
        Some((role, budget)) => {
            let budget: ProfileBudget = serde_json::from_value(budget).map_err(other)?;
            (Some(role), budget.max_tokens)
        }
        None => (None, None),
    };
    let (role, billing_mode) = match job {
        Some((role, billing_mode)) => (Some(role), billing_mode),
        None => (pinned_role, "api_key".to_owned()),
    };
    Ok(Attribution {
        role,
        billing_mode,
        max_tokens,
    })
}

/// The revision and estimate from the newest prices, unless they do not list the model.
async fn priced(
    conn: &mut PgConnection,
    ids: &JobIds,
    usage: &AttemptUsage,
) -> Result<Option<(i32, i64)>, UsageError> {
    let newest: Option<(i32, Value)> = sqlx::query_as(
        "SELECT revision,models FROM olympus.pricing_revision WHERE project_id=$1 \
         ORDER BY revision DESC LIMIT 1",
    )
    .bind(ids.project_id.as_uuid())
    .fetch_optional(conn)
    .await
    .map_err(other)?;
    let Some((revision, models)) = newest else {
        return Ok(None);
    };
    let prices: PriceList = serde_json::from_value(models).map_err(other)?;
    let estimate = prices
        .0
        .get(&usage.model)
        .and_then(|rates| estimate_usd_micros(&usage.usage, rates));
    // An estimate is at most `i64::MAX`.
    Ok(estimate.map(|estimate| (revision, estimate.cast_signed())))
}

#[async_trait]
impl UsageLedger for PgUsageLedger {
    async fn record(&self, ids: &JobIds, usage: &AttemptUsage) -> Result<bool, UsageError> {
        let (bounded, cut) = bound_usage(&usage.usage);
        let usage = AttemptUsage {
            model: usage.model.clone(),
            usage: bounded,
            turn_count: usage.turn_count,
            complete: usage.complete && !cut,
        };
        let (input, output, cache_read, cache_write) = match usage.usage {
            Usage::Reported {
                input_tokens,
                output_tokens,
                cache_read_tokens,
                cache_write_tokens,
            } => (
                Some(input_tokens),
                Some(output_tokens),
                cache_read_tokens,
                cache_write_tokens,
            ),
            Usage::Unknown => (None, None, None, None),
        };
        let mut tx = self.pool.begin().await.map_err(other)?;
        let paid = attribution(&mut tx, ids).await?;
        let (revision, estimate) = priced(&mut tx, ids, &usage).await?.unzip();
        let over_limit = paid
            .max_tokens
            .zip(input.zip(output))
            .is_some_and(|(limit, (input, output))| input.saturating_add(output) > limit);
        // Bounded counts fit the column.
        let stored = |count: Option<u64>| count.map(u64::cast_signed);
        let inserted = sqlx::query(
            "INSERT INTO olympus.attempt_usage (attempt_id,project_id,run_id,role,billing_mode,\
             model,turn_count,complete,input_tokens,output_tokens,cache_read_tokens,\
             cache_write_tokens,pricing_revision,estimate_usd_micros,exhaustion,recorded_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16) \
             ON CONFLICT (attempt_id) DO NOTHING",
        )
        .bind(ids.attempt_id.as_uuid())
        .bind(ids.project_id.as_uuid())
        .bind(ids.run_id.as_uuid())
        .bind(paid.role)
        .bind(paid.billing_mode)
        .bind(&usage.model)
        .bind(i32::try_from(usage.turn_count).unwrap_or(i32::MAX))
        .bind(usage.complete)
        .bind(stored(input))
        .bind(stored(output))
        .bind(stored(cache_read))
        .bind(stored(cache_write))
        .bind(revision)
        .bind(estimate)
        .bind(over_limit.then_some("tokens"))
        .bind(self.clock.now())
        .execute(&mut *tx)
        .await
        .map_err(other)?
        .rows_affected()
            == 1;
        tx.commit().await.map_err(other)?;
        Ok(inserted)
    }

    async fn check_run_tokens(
        &self,
        actor: &Actor,
        ids: &JobIds,
        max_run_tokens: u64,
    ) -> Result<TokenGate, UsageError> {
        let mut tx = self.pool.begin().await.map_err(other)?;
        let reported: i64 = sqlx::query_scalar(
            "SELECT LEAST(COALESCE(SUM(input_tokens::numeric+output_tokens::numeric),0),\
             9223372036854775807)::bigint FROM olympus.attempt_usage \
             WHERE run_id=$1 AND project_id=$2",
        )
        .bind(ids.run_id.as_uuid())
        .bind(ids.project_id.as_uuid())
        .fetch_one(&mut *tx)
        .await
        .map_err(other)?;
        let reported_tokens = reported.unsigned_abs();
        let gate = if reported_tokens >= max_run_tokens {
            let event = NewAudit {
                project_id: Some(ids.project_id),
                actor: actor.clone(),
                event_name: "usage.budget.exhausted",
                payload: json!({
                    "schema_version": 1,
                    "run_id": ids.run_id.as_uuid(),
                    "attempt_id": ids.attempt_id.as_uuid(),
                    "limit": "tokens",
                    "reported_tokens": reported_tokens,
                    "max_run_tokens": max_run_tokens,
                }),
                occurred_at: self.clock.now(),
            };
            audit::append(&mut tx, &event).await.map_err(other)?;
            TokenGate::Exhausted { reported_tokens }
        } else {
            if has_unverified_job(&mut tx, ids).await? {
                self.note_unverified(&mut tx, ids).await?;
            }
            TokenGate::Within
        };
        tx.commit().await.map_err(other)?;
        Ok(gate)
    }
}

/// Whether a charged Job of the run has no complete usage. A Job whose step is still claimed
/// may not have written it yet, and a cluster-quota deferral ran no agent.
async fn has_unverified_job(conn: &mut PgConnection, ids: &JobIds) -> Result<bool, UsageError> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM olympus.job_charge c \
         JOIN olympus.attempt a ON a.id=c.attempt_id \
         LEFT JOIN olympus.attempt_usage u ON u.attempt_id=c.attempt_id \
         WHERE c.run_id=$1 AND c.project_id=$2 AND a.status<>'started' \
         AND u.complete IS NOT TRUE \
         AND NOT EXISTS (SELECT 1 FROM olympus.execution_history h \
         WHERE h.run_id=c.run_id AND h.attempt_id=c.attempt_id \
         AND h.event_name='workflow.step.deferred' AND h.cause='cluster_quota'))",
    )
    .bind(ids.run_id.as_uuid())
    .bind(ids.project_id.as_uuid())
    .fetch_one(conn)
    .await
    .map_err(other)
}

impl PgUsageLedger {
    /// Writes the warning of the run, unless it has one. The lock on the run makes the
    /// roles that check together take turns.
    async fn note_unverified(
        &self,
        conn: &mut PgConnection,
        ids: &JobIds,
    ) -> Result<(), UsageError> {
        sqlx::query("SELECT 1 FROM olympus.run WHERE id=$1 AND project_id=$2 FOR UPDATE")
            .bind(ids.run_id.as_uuid())
            .bind(ids.project_id.as_uuid())
            .execute(&mut *conn)
            .await
            .map_err(other)?;
        // A finding of an agent with the same kind must not stand in for this one.
        sqlx::query(
            "INSERT INTO olympus.finding (id,project_id,run_id,step_id,attempt_id,kind,severity,\
             summary,created_at) SELECT $1,$2,$3,$4,$5,'usage_unverified','warning',\
             'usage_unverified',$6 WHERE NOT EXISTS (SELECT 1 FROM olympus.finding \
             WHERE run_id=$3 AND kind='usage_unverified' AND NOT detail ? 'agent')",
        )
        .bind(new_id())
        .bind(ids.project_id.as_uuid())
        .bind(ids.run_id.as_uuid())
        .bind(ids.step_id.as_uuid())
        .bind(ids.attempt_id.as_uuid())
        .bind(self.clock.now())
        .execute(conn)
        .await
        .map_err(other)?;
        Ok(())
    }
}
