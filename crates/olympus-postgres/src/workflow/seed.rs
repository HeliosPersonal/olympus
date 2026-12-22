use super::graph::WorkflowGraph;
use crate::{
    clock::Clock,
    domain::actor::Actor,
    ids::{ProjectId, new_id},
};
use sqlx::PgPool;
#[derive(Debug, thiserror::Error)]
pub enum SeedError {
    #[error("invalid slug")]
    InvalidSlug,
    #[error("slug already taken")]
    SlugTaken,
    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),
}
pub async fn create_project_with_default_workflow(
    pool: &PgPool,
    clock: &dyn Clock,
    slug: &str,
    name: &str,
    actor: &Actor,
) -> Result<ProjectId, SeedError> {
    let bytes = slug.as_bytes();
    if bytes.is_empty()
        || bytes.len() > 63
        || !bytes[0].is_ascii_lowercase() && !bytes[0].is_ascii_digit()
        || !bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
    {
        return Err(SeedError::InvalidSlug);
    }
    let mut tx = pool.begin().await?;
    let project = ProjectId(new_id());
    let now = clock.now();
    let result =
        sqlx::query("INSERT INTO olympus.project (id,slug,name,created_at) VALUES ($1,$2,$3,$4)")
            .bind(project.0)
            .bind(slug)
            .bind(name)
            .bind(now)
            .execute(&mut *tx)
            .await;
    if let Err(error) = result {
        if error.as_database_error().and_then(|e| e.code()).as_deref() == Some("23505") {
            return Err(SeedError::SlugTaken);
        }
        return Err(SeedError::Database(error));
    }
    let graph = WorkflowGraph::default_graph();
    sqlx::query("INSERT INTO olympus.workflow_revision (id,project_id,workflow_key,revision,schema_version,graph,graph_sha256,published_by,published_at) VALUES ($1,$2,'default',1,1,$3,$4,$5,$6)")
        .bind(new_id()).bind(project.0).bind(sqlx::types::Json(&graph)).bind(graph.sha256().as_slice()).bind(actor.as_history_string()).bind(now).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(project)
}
