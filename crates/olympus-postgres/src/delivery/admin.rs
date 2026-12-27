//! PostgreSQL adapter of [`DeliveryAdmin`].

use async_trait::async_trait;
use olympus_app::delivery::ports::{AdminError, DeliveryAdmin};
use olympus_domain::{
    agent_jobs::is_pinned_image,
    clock::SharedClock,
    delivery::{is_valid_ci_workflow, is_valid_repository},
    domain::actor::Actor,
    ids::ProjectId,
    workflow::agent_graph::agent_delivery_graph,
};
use sqlx::{PgConnection, PgPool};

use crate::{
    storage::audit::{self, NewAudit},
    workflow::revisions::{insert_revision, lock_publish},
};

/// The key a run is started with when none is named.
const WORKFLOW_KEY: &str = "default";

/// Implements [`DeliveryAdmin`] on one pool.
pub struct PgDeliveryAdmin {
    pool: PgPool,
    clock: SharedClock,
}

impl PgDeliveryAdmin {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self { pool, clock }
    }

    /// Changes a configured repository's automatic merge policy and records the actor.
    pub async fn set_automatic_merge(
        &self,
        actor: &Actor,
        project: ProjectId,
        enabled: bool,
    ) -> Result<(), AdminError> {
        let mut tx = self.pool.begin().await.map_err(other)?;
        let now = self.clock.now();
        let updated = sqlx::query(
            "UPDATE olympus.project_repository SET auto_merge=$2,updated_at=$3 WHERE project_id=$1",
        )
        .bind(project.as_uuid())
        .bind(enabled)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(other)?
        .rows_affected();
        if updated == 0 {
            return Err(AdminError::UnknownProject);
        }
        audit::append(
            &mut tx,
            &NewAudit {
                project_id: Some(project),
                actor: actor.clone(),
                event_name: "delivery.automatic_merge.set",
                payload: serde_json::json!({"schema_version":1,"enabled":enabled}),
                occurred_at: now,
            },
        )
        .await
        .map_err(other)?;
        tx.commit().await.map_err(other)?;
        Ok(())
    }
}

fn other<E: std::error::Error + Send + Sync + 'static>(error: E) -> AdminError {
    AdminError::Adapter(Box::new(error))
}

async fn project(conn: &mut PgConnection, slug: &str) -> Result<ProjectId, AdminError> {
    sqlx::query_scalar("SELECT id FROM olympus.project WHERE slug=$1")
        .bind(slug)
        .fetch_optional(conn)
        .await
        .map_err(other)?
        .map(ProjectId::from_uuid)
        .ok_or(AdminError::UnknownProject)
}

#[async_trait]
impl DeliveryAdmin for PgDeliveryAdmin {
    async fn publish_agent_workflow(
        &self,
        actor: &Actor,
        slug: &str,
    ) -> Result<(ProjectId, i32, bool), AdminError> {
        let graph = agent_delivery_graph();
        let mut tx = self.pool.begin().await.map_err(other)?;
        let project = project(&mut tx, slug).await?;
        lock_publish(&mut tx, project, WORKFLOW_KEY)
            .await
            .map_err(other)?;
        let newest: Option<(i32, Vec<u8>)> = sqlx::query_as("SELECT revision,graph_sha256 FROM olympus.workflow_revision WHERE project_id=$1 AND workflow_key=$2 ORDER BY revision DESC LIMIT 1")
            .bind(project.as_uuid())
            .bind(WORKFLOW_KEY)
            .fetch_optional(&mut *tx)
            .await
            .map_err(other)?;
        if let Some((revision, sha256)) = newest
            && sha256 == graph.sha256()
        {
            return Ok((project, revision, false));
        }
        let row = insert_revision(
            &mut tx,
            self.clock.now(),
            project,
            WORKFLOW_KEY,
            &graph,
            actor,
        )
        .await
        .map_err(other)?;
        tx.commit().await.map_err(other)?;
        Ok((project, row.revision, true))
    }

    async fn set_repository(
        &self,
        actor: &Actor,
        slug: &str,
        repository: &str,
        ci_workflow: &str,
        agent_image: Option<&str>,
    ) -> Result<ProjectId, AdminError> {
        if !is_valid_repository(repository) {
            return Err(AdminError::InvalidRepository);
        }
        if !is_valid_ci_workflow(ci_workflow) {
            return Err(AdminError::InvalidWorkflow);
        }
        if agent_image.is_some_and(|image| !is_pinned_image(image)) {
            return Err(AdminError::InvalidImage);
        }
        let mut tx = self.pool.begin().await.map_err(other)?;
        let project = project(&mut tx, slug).await?;
        let now = self.clock.now();
        sqlx::query("INSERT INTO olympus.project_repository (project_id,repository,ci_workflow,updated_at,agent_image) VALUES ($1,$2,$3,$4,$5) ON CONFLICT (project_id) DO UPDATE SET repository=EXCLUDED.repository,ci_workflow=EXCLUDED.ci_workflow,agent_image=EXCLUDED.agent_image,updated_at=EXCLUDED.updated_at")
            .bind(project.as_uuid())
            .bind(repository)
            .bind(ci_workflow)
            .bind(now)
            .bind(agent_image)
            .execute(&mut *tx)
            .await
            .map_err(other)?;
        // The row keeps no history, so the audit log is what says who pointed the project where.
        let event = NewAudit {
            project_id: Some(project),
            actor: actor.clone(),
            event_name: "delivery.repository.set",
            payload: serde_json::json!({"schema_version":1,"repository":repository,"ci_workflow":ci_workflow,"agent_image":agent_image}),
            occurred_at: now,
        };
        audit::append(&mut tx, &event).await.map_err(other)?;
        tx.commit().await.map_err(other)?;
        Ok(project)
    }
}
