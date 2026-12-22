//! PostgreSQL adapter of project registration.

use async_trait::async_trait;
use olympus_app::projects::{ProjectError, ProjectRegistry};
use olympus_domain::{
    clock::SharedClock,
    domain::actor::Actor,
    ids::ProjectId,
    project::{is_valid_project_name, is_valid_slug},
};
use sqlx::PgPool;

use crate::workflow::seed::{SeedError, create_project_with_default_workflow};

fn other<E: std::error::Error + Send + Sync + 'static>(error: E) -> ProjectError {
    ProjectError::Other(Box::new(error))
}

/// Implements [`ProjectRegistry`] on one pool.
pub struct PgProjectRegistry {
    pool: PgPool,
    clock: SharedClock,
}

impl PgProjectRegistry {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self { pool, clock }
    }

    async fn find(&self, slug: &str) -> Result<Option<ProjectId>, ProjectError> {
        let id: Option<uuid::Uuid> =
            sqlx::query_scalar("SELECT id FROM olympus.project WHERE slug=$1")
                .bind(slug)
                .fetch_optional(&self.pool)
                .await
                .map_err(other)?;
        Ok(id.map(ProjectId::from_uuid))
    }
}

#[async_trait]
impl ProjectRegistry for PgProjectRegistry {
    async fn register(
        &self,
        slug: &str,
        name: &str,
        actor: &Actor,
    ) -> Result<(ProjectId, bool), ProjectError> {
        if !is_valid_slug(slug) {
            return Err(ProjectError::InvalidSlug);
        }
        if !is_valid_project_name(name) {
            return Err(ProjectError::InvalidName);
        }
        if let Some(id) = self.find(slug).await? {
            return Ok((id, false));
        }
        let created = create_project_with_default_workflow(
            &self.pool,
            self.clock.as_ref(),
            slug,
            name,
            actor,
        )
        .await;
        match created {
            Ok(id) => Ok((id, true)),
            // Another registration won the slug.
            Err(error @ SeedError::SlugTaken) => {
                let id = self.find(slug).await?.ok_or_else(|| other(error))?;
                Ok((id, false))
            }
            Err(SeedError::InvalidSlug) => Err(ProjectError::InvalidSlug),
            Err(error @ SeedError::Database(_)) => Err(other(error)),
        }
    }
}
