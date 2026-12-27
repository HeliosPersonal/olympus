//! PostgreSQL adapter of [`MirrorProjects`].

use async_trait::async_trait;
use olympus_app::{
    execution::AdapterError,
    worktrees::mirror::{MirrorLock, MirrorProjects},
};
use sqlx::{PgPool, Postgres, Transaction};

/// Implements [`MirrorProjects`] on one pool, with a transaction-scoped advisory lock.
pub struct PgMirrorProjects {
    pool: PgPool,
}

impl PgMirrorProjects {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

struct PgMirrorLock {
    tx: Transaction<'static, Postgres>,
    repository: String,
}

fn adapter(error: sqlx::Error) -> AdapterError {
    Box::new(error)
}

#[async_trait]
impl MirrorProjects for PgMirrorProjects {
    async fn slugs(&self) -> Result<Vec<String>, AdapterError> {
        sqlx::query_scalar::<_, String>("SELECT p.slug FROM olympus.project p JOIN olympus.project_repository r ON r.project_id=p.id")
            .fetch_all(&self.pool)
            .await
            .map_err(adapter)
    }

    async fn lock(&self, slug: &str) -> Result<Option<Box<dyn MirrorLock>>, AdapterError> {
        let mut tx = self.pool.begin().await.map_err(adapter)?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(format!("mirror:{slug}"))
            .execute(&mut *tx)
            .await
            .map_err(adapter)?;
        let repository = sqlx::query_scalar::<_, String>("SELECT r.repository FROM olympus.project p JOIN olympus.project_repository r ON r.project_id=p.id WHERE p.slug=$1 FOR SHARE OF r")
            .bind(slug)
            .fetch_optional(&mut *tx)
            .await;
        let Ok(Some(repository)) = repository else {
            return Ok(None);
        };
        Ok(Some(Box::new(PgMirrorLock { tx, repository })))
    }
}

#[async_trait]
impl MirrorLock for PgMirrorLock {
    fn repository(&self) -> &str {
        &self.repository
    }

    async fn release(self: Box<Self>) -> Result<(), AdapterError> {
        self.tx.commit().await.map_err(adapter)
    }
}
