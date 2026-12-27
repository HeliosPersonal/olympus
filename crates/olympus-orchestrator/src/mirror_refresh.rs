//! Refresh configured project mirrors with repository-scoped read-only tokens.
use std::{sync::Arc, time::Duration};

use olympus_app::tools::GithubApi;
use olympus_domain::tools::Permissions;
use olympus_integrations::{
    github::{GithubEndpoints, HttpGithub, TokenMinter},
    mirror::GitMirror,
    settings::WorktreeSettings,
};
use olympus_platform::clock::SystemClock;
use olympus_postgres::storage::{pool, settings::DbSettings};

// reason: the caller owns the returned handle and aborts it at shutdown
#[allow(clippy::disallowed_methods)]
pub fn start(
    get: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<tokio::task::JoinHandle<()>>, olympus_orchestrator::release::ReleaseConfigError>
{
    if get("OLYMPUS_GITHUB_REPOSITORIES").is_none() {
        return Ok(None);
    }
    let settings =
        WorktreeSettings::from_lookup(get).map_err(crate::delivery_runtime::integration_error)?;
    let db = DbSettings::from_lookup(get).map_err(crate::delivery_runtime::database_error)?;
    let pool = pool::connect_lazy(&db).map_err(|_| {
        olympus_orchestrator::release::ReleaseConfigError::Invalid("OLYMPUS_DATABASE_URL")
    })?;
    let minter = TokenMinter::from_lookup(get, Arc::new(SystemClock))
        .map_err(crate::delivery_runtime::integration_error)?;
    #[cfg(feature = "delivery-fixture-dispatch")]
    let endpoints = GithubEndpoints::fixture_from_lookup(get)
        .map_err(crate::delivery_runtime::integration_error)?;
    #[cfg(not(feature = "delivery-fixture-dispatch"))]
    let endpoints =
        GithubEndpoints::from_lookup(get).map_err(crate::delivery_runtime::integration_error)?;
    let github = HttpGithub::new(endpoints.clone(), minter).map_err(|_| {
        olympus_orchestrator::release::ReleaseConfigError::Invalid("OLYMPUS_GITHUB_API_URL")
    })?;
    let mirror = GitMirror::new(&settings);
    Ok(Some(tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(60));
        loop {
            interval.tick().await;
            let projects = sqlx::query_scalar::<_, String>("SELECT p.slug FROM olympus.project p JOIN olympus.project_repository r ON r.project_id=p.id")
                .fetch_all(&pool).await;
            let Ok(projects) = projects else {
                tracing::warn!("cannot list mirror repositories");
                continue;
            };
            for slug in projects {
                let Ok(mut tx) = pool.begin().await else {
                    tracing::warn!("cannot lock mirror repository");
                    continue;
                };
                if sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
                    .bind(format!("mirror:{slug}"))
                    .execute(&mut *tx)
                    .await
                    .is_err()
                {
                    tracing::warn!("cannot lock mirror repository");
                    continue;
                }
                let repository = sqlx::query_scalar::<_, String>("SELECT r.repository FROM olympus.project p JOIN olympus.project_repository r ON r.project_id=p.id WHERE p.slug=$1 FOR SHARE OF r")
                    .bind(&slug).fetch_optional(&mut *tx).await;
                let Ok(Some(repository)) = repository else {
                    continue;
                };
                let permissions = Permissions::from([("contents", "read")]);
                match github.installation_token(&repository, &permissions).await {
                    Ok(token) => {
                        if mirror
                            .fetch_github(&slug, &endpoints, &token)
                            .await
                            .is_err()
                        {
                            tracing::warn!("mirror refresh failed");
                        }
                    }
                    Err(_) => tracing::warn!("mirror token unavailable"),
                }
                if tx.commit().await.is_err() {
                    tracing::warn!("cannot finish mirror refresh");
                }
            }
        }
    })))
}
