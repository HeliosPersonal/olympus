//! PostgreSQL adapter of [`ReleaseEvidence`].

pub(crate) mod approval;
mod claim;
mod deploy;
mod evidence;
pub mod observe;
mod pair;
mod projection;
mod rollback;
mod target;
mod view;

use async_trait::async_trait;
use olympus_app::{
    reads::ReadError,
    release::{
        CandidateView, EvidenceError, EvidenceOutcome, NewEvidence, NewReleaseTarget, PairEvidence,
        ReleaseEvidence,
    },
};
use olympus_domain::{
    clock::SharedClock,
    domain::actor::Actor,
    ids::{ProjectId, RunId},
};
use sqlx::{PgConnection, PgPool};

pub use approval::PgReleaseApproval;

/// Implements [`ReleaseEvidence`] on one pool.
pub struct PgReleaseEvidence {
    pool: PgPool,
    clock: SharedClock,
}

impl PgReleaseEvidence {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self { pool, clock }
    }
}

fn storage<E: std::error::Error + Send + Sync + 'static>(error: E) -> EvidenceError {
    EvidenceError::Storage(ReadError::new(error))
}

/// Locks the run row against removal; `UnknownRun` when the project has no such run.
async fn lock_run(
    conn: &mut PgConnection,
    project: ProjectId,
    run: RunId,
) -> Result<(), EvidenceError> {
    sqlx::query("SELECT 1 FROM olympus.run WHERE id = $1 AND project_id = $2 FOR SHARE")
        .bind(run.as_uuid())
        .bind(project.as_uuid())
        .fetch_optional(conn)
        .await
        .map_err(storage)?
        .map(|_| ())
        .ok_or(EvidenceError::UnknownRun)
}

/// Serialises the writers of one release target until the transaction ends.
async fn lock_target(
    conn: &mut PgConnection,
    project: ProjectId,
    target: &str,
) -> Result<(), EvidenceError> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1 || ':release:' || $2, 0))")
        .bind(project.to_string())
        .bind(target)
        .execute(conn)
        .await
        .map_err(storage)?;
    Ok(())
}

#[async_trait]
impl ReleaseEvidence for PgReleaseEvidence {
    async fn record_evidence(
        &self,
        evidence: NewEvidence,
    ) -> Result<EvidenceOutcome, EvidenceError> {
        self.record(evidence).await
    }

    async fn record_pair_evidence(
        &self,
        actor: &Actor,
        pair: PairEvidence,
    ) -> Result<EvidenceOutcome, EvidenceError> {
        self.record_pair(actor, pair).await
    }

    async fn register_release_target(
        &self,
        actor: &Actor,
        slug: &str,
        target: NewReleaseTarget,
    ) -> Result<(ProjectId, bool), EvidenceError> {
        self.register(actor, slug, target).await
    }

    async fn release_targets(
        &self,
        project: ProjectId,
    ) -> Result<Vec<NewReleaseTarget>, EvidenceError> {
        self.targets(project).await
    }

    async fn save_release_target(
        &self,
        actor: &Actor,
        project: ProjectId,
        target: NewReleaseTarget,
    ) -> Result<(NewReleaseTarget, bool), EvidenceError> {
        self.save(actor, project, target).await
    }

    async fn run_candidate(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Option<CandidateView>, EvidenceError> {
        Ok(self.views(project, Some(run), None, 1).await?.pop())
    }

    async fn candidates(
        &self,
        project: ProjectId,
        target: Option<&str>,
        limit: u32,
    ) -> Result<Vec<CandidateView>, EvidenceError> {
        self.views(project, None, target, limit).await
    }
}
