//! What each agent attempt was given and what its client reported.

use async_trait::async_trait;
use olympus_app::agent::ports::{AttemptRecordError, AttemptRecords};
use olympus_domain::{
    agent_contract::{
        AdapterOutcome, ClientKind, TaskEnvelope, compose_prompt, envelope_sha256,
        instructions_sha256,
    },
    clock::SharedClock,
    ids::{AttemptId, ProjectId},
};
use sqlx::PgPool;

pub struct PgAttemptRecords {
    pool: PgPool,
    clock: SharedClock,
}

impl PgAttemptRecords {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self { pool, clock }
    }

    async fn pinned_digest(
        &self,
        attempt: AttemptId,
    ) -> Result<Option<Vec<u8>>, AttemptRecordError> {
        sqlx::query_scalar("SELECT envelope_sha256 FROM olympus.attempt_pin WHERE attempt_id=$1")
            .bind(attempt.as_uuid())
            .fetch_optional(&self.pool)
            .await
            .map_err(adapter)
    }
}

fn adapter(error: sqlx::Error) -> AttemptRecordError {
    AttemptRecordError::Adapter(Box::new(error))
}

fn same(stored: &[u8], digest: [u8; 32]) -> Result<(), AttemptRecordError> {
    if stored == digest {
        Ok(())
    } else {
        Err(AttemptRecordError::Conflict)
    }
}

#[async_trait]
impl AttemptRecords for PgAttemptRecords {
    async fn pin(&self, env: &TaskEnvelope) -> Result<(), AttemptRecordError> {
        let digest = envelope_sha256(env);
        if let Some(stored) = self.pinned_digest(env.attempt_id).await? {
            return same(&stored, digest);
        }
        let known: Option<i32> = sqlx::query_scalar("SELECT 1 FROM olympus.role_profile_revision WHERE id=$1 AND project_id=$2 AND revision=$3")
            .bind(env.profile.profile_id)
            .bind(env.project_id.as_uuid())
            .bind(env.profile.revision)
            .fetch_optional(&self.pool)
            .await
            .map_err(adapter)?;
        if known.is_none() {
            return Err(AttemptRecordError::UnknownProfile);
        }
        sqlx::query("INSERT INTO olympus.attempt_pin (attempt_id,project_id,run_id,profile_id,profile_revision,agents_md_blob_sha,instructions_sha256,envelope_sha256,pinned_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9) ON CONFLICT (attempt_id) DO NOTHING")
            .bind(env.attempt_id.as_uuid())
            .bind(env.project_id.as_uuid())
            .bind(env.run_id.as_uuid())
            .bind(env.profile.profile_id)
            .bind(env.profile.revision)
            .bind(env.agents_md.as_ref().map(|agents| agents.blob_sha.as_str()))
            .bind(instructions_sha256(&compose_prompt(env)).as_slice())
            .bind(digest.as_slice())
            .bind(self.clock.now())
            .execute(&self.pool)
            .await
            .map_err(adapter)?;
        // A concurrent pin may have won the insert.
        let stored = self.pinned_digest(env.attempt_id).await?;
        same(&stored.unwrap_or_default(), digest)
    }

    async fn record_client(
        &self,
        project: ProjectId,
        attempt: AttemptId,
        client: ClientKind,
        outcome: &AdapterOutcome,
    ) -> Result<(), AttemptRecordError> {
        let turns = i32::try_from(outcome.turns.len()).unwrap_or(i32::MAX);
        sqlx::query("INSERT INTO olympus.attempt_client_record (attempt_id,project_id,client,client_version,resolved_model,resolved_model_source,instructions_sha256,turn_count,outcome,recorded_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10) ON CONFLICT (attempt_id) DO NOTHING")
            .bind(attempt.as_uuid())
            .bind(project.as_uuid())
            .bind(client.as_str())
            .bind(&outcome.client_version)
            .bind(&outcome.resolved_model.name)
            .bind(outcome.resolved_model.source.as_str())
            .bind(outcome.instructions_sha256.as_slice())
            .bind(turns)
            .bind(outcome.label())
            .bind(self.clock.now())
            .execute(&self.pool)
            .await
            .map_err(adapter)?;
        Ok(())
    }
}
