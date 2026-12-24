//! The cost of a run as the owner channel shows it (ARCH-34).

use async_trait::async_trait;
use olympus_app::owner_channel::RunUsage;
use olympus_domain::ids::{ProjectId, RunId};
use sqlx::PgPool;

/// Implements [`RunUsage`] on one pool.
pub struct PgRunUsage {
    pool: PgPool,
}

impl PgRunUsage {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl RunUsage for PgRunUsage {
    async fn run_usd_micros(&self, project: ProjectId, run: RunId) -> Option<u64> {
        match crate::usage::run_usd_micros(&self.pool, project, run).await {
            Ok(found) => found.and_then(|micros| u64::try_from(micros).ok()),
            Err(error) => {
                tracing::warn!(%error, "the usage of a run could not be read");
                None
            }
        }
    }
}
