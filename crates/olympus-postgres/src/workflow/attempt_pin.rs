//! PostgreSQL record of the brief and context pack each role attempt pins.

use async_trait::async_trait;
use olympus_app::{
    execution::Claim,
    workflow::attempt_pin::{AttemptInputPin, AttemptInputs, CurrentBriefError, PinError},
};
use olympus_domain::{
    clock::SharedClock,
    domain::actor::Actor,
    ids::{AttemptId, RunId},
    workflow::{
        analyst_brief::BriefError,
        attempt_pin::{PinRejection, decide_pin},
        roles::Role,
    },
};
use serde_json::json;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use super::{analyst_brief, context_pack::lock_run};
use crate::storage::history::{self, NewHistory};

pub struct PgAttemptInputs {
    pool: PgPool,
    clock: SharedClock,
}

impl PgAttemptInputs {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self { pool, clock }
    }
}

fn adapter(error: impl std::error::Error + Send + Sync + 'static) -> PinError {
    PinError::Adapter(Box::new(error))
}

fn read_failed(error: sqlx::Error) -> CurrentBriefError {
    CurrentBriefError::Adapter(Box::new(error))
}

#[async_trait]
impl AttemptInputs for PgAttemptInputs {
    async fn pin_attempt_inputs(
        &self,
        claim: &Claim,
        role: Role,
        source_revision: &str,
    ) -> Result<AttemptInputPin, PinError> {
        let mut tx = self.pool.begin().await.map_err(adapter)?;
        lock_run(&mut tx, claim.project_id, claim.run_id)
            .await
            .map_err(adapter)?;
        let brief = analyst_brief::current(&mut tx, claim.project_id, claim.run_id)
            .await
            .map_err(adapter)?;
        let brief_pack: Option<(Uuid, String)> = sqlx::query_as(
            "SELECT id,source_revision FROM olympus.context_pack WHERE id=$1 AND project_id=$2",
        )
        .bind(brief.as_ref().map(|brief| brief.context_pack_id))
        .bind(claim.project_id.as_uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(adapter)?;
        let pack_for_source: Option<Uuid> = sqlx::query_scalar("SELECT id FROM olympus.context_pack WHERE run_id=$1 AND project_id=$2 AND source_revision=$3 ORDER BY revision DESC LIMIT 1")
            .bind(claim.run_id.as_uuid())
            .bind(claim.project_id.as_uuid())
            .bind(source_revision)
            .fetch_optional(&mut *tx)
            .await
            .map_err(adapter)?;
        decide_pin(
            role,
            brief_pack
                .as_ref()
                .map(|(id, source)| (*id, source.as_str())),
            pack_for_source,
            source_revision,
        )?;
        let brief = brief.ok_or(PinRejection::NoBrief)?;
        let now = self.clock.now();
        let inserted = sqlx::query("INSERT INTO olympus.attempt_input_pin (attempt_id,project_id,run_id,role,brief_id,context_pack_id,source_revision,pinned_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT (attempt_id) DO NOTHING")
            .bind(claim.attempt_id.as_uuid())
            .bind(claim.project_id.as_uuid())
            .bind(claim.run_id.as_uuid())
            .bind(role.as_str())
            .bind(brief.id)
            .bind(brief.context_pack_id)
            .bind(source_revision)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(adapter)?
            .rows_affected();
        if inserted == 1 {
            let event = NewHistory {
                project_id: claim.project_id,
                run_id: claim.run_id,
                step_id: Some(claim.step_id),
                attempt_id: Some(claim.attempt_id),
                event_name: "workflow.attempt.inputs_pinned",
                from_status: None,
                to_status: None,
                cause: None,
                actor: Actor::Orchestrator(claim.worker_id.clone()),
                payload: json!({
                    "schema_version": 1,
                    "role": role,
                    "brief_id": brief.id,
                    "context_pack_id": brief.context_pack_id,
                }),
                occurred_at: now,
            };
            history::append(&mut tx, &event).await.map_err(adapter)?;
        }
        let row = sqlx::query("SELECT attempt_id,run_id,role,brief_id,context_pack_id,source_revision FROM olympus.attempt_input_pin WHERE attempt_id=$1")
            .bind(claim.attempt_id.as_uuid())
            .fetch_one(&mut *tx)
            .await
            .map_err(adapter)?;
        let stored = AttemptInputPin {
            attempt_id: AttemptId::from_uuid(row.try_get("attempt_id").map_err(adapter)?),
            run_id: RunId::from_uuid(row.try_get("run_id").map_err(adapter)?),
            role: row
                .try_get::<String, _>("role")
                .map_err(adapter)?
                .parse()
                .map_err(adapter)?,
            brief_id: row.try_get("brief_id").map_err(adapter)?,
            context_pack_id: row.try_get("context_pack_id").map_err(adapter)?,
            source_revision: row.try_get("source_revision").map_err(adapter)?,
        };
        tx.commit().await.map_err(adapter)?;
        Ok(stored)
    }

    async fn require_current(&self, run: RunId, brief_id: Uuid) -> Result<(), CurrentBriefError> {
        // The highest revision of the run, and whether `brief_id` is one of its revisions.
        let current: Option<(Uuid, i32, bool)> = sqlx::query_as("SELECT id,revision,EXISTS (SELECT 1 FROM olympus.analyst_brief WHERE run_id=$1 AND id=$2) FROM olympus.analyst_brief WHERE run_id=$1 ORDER BY revision DESC LIMIT 1")
            .bind(run.as_uuid())
            .bind(brief_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(read_failed)?;
        match current {
            Some((current_id, _, _)) if current_id == brief_id => Ok(()),
            Some((current_id, current_revision, true)) => Err(BriefError::Superseded {
                current_revision,
                current_id,
            }
            .into()),
            _ => Err(BriefError::NotFound.into()),
        }
    }
}
