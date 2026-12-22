use axum::Router;
use olympus_core::clock::SharedClock;

use crate::{error::ApiError, routes};

/// Shared state handed to every route. Later cards add fields here.
#[derive(Clone)]
pub struct AppState {
    pub clock: SharedClock,
    pub identity: std::sync::Arc<dyn olympus_app::identity::IdentityStore>,
    pub pool: sqlx::PgPool,
    pub members: std::sync::Arc<dyn olympus_app::members::MemberAdmin>,
    pub reads: std::sync::Arc<dyn olympus_app::reads::PortalReads>,
    pub webhooks: std::sync::Arc<dyn olympus_app::webhooks::WebhookLedger>,
    pub artifacts: std::sync::Arc<dyn olympus_app::artifacts::store::ArtifactStore>,
    pub artifact_max_bytes: u64,
    pub artifact_catalog: std::sync::Arc<dyn olympus_app::artifacts::ArtifactCatalog>,
    pub attempt_directory: std::sync::Arc<dyn olympus_app::artifacts::AttemptDirectory>,
    pub run_directory: std::sync::Arc<dyn olympus_app::artifacts::RunDirectory>,
}

impl AppState {
    pub fn new(pool: sqlx::PgPool, clock: SharedClock) -> Self {
        Self {
            identity: crate::wiring::identity(&pool),
            artifact_catalog: crate::wiring::artifact_catalog(&pool),
            attempt_directory: crate::wiring::attempt_directory(&pool),
            run_directory: crate::wiring::run_directory(&pool),
            reads: crate::wiring::reads(&pool),
            webhooks: crate::wiring::webhooks(&pool),
            members: crate::wiring::members(&pool),
            pool,
            clock,
            artifacts: std::sync::Arc::new(crate::artifacts::UnconfiguredStore),
            artifact_max_bytes: 268_435_456,
        }
    }

    /// Installs the artifact store and the upload size limit.
    #[must_use]
    pub fn with_artifacts(
        mut self,
        store: std::sync::Arc<dyn olympus_app::artifacts::store::ArtifactStore>,
        max_bytes: u64,
    ) -> Self {
        self.artifacts = store;
        self.artifact_max_bytes = max_bytes;
        self
    }
}

/// Builds the HTTP router. Paths outside the registered routes answer 404 with an empty body.
pub fn build_router(state: AppState) -> Router {
    use axum::{
        extract::Request,
        http::StatusCode,
        middleware::{self, Next},
        response::{IntoResponse, Response},
    };
    async fn deny_api(request: Request, next: Next) -> Response {
        if request.uri().path().starts_with("/api/v1/") {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        next.run(request).await
    }
    routes::router()
        .with_state(state)
        .layer(middleware::from_fn(deny_api))
        .layer(middleware::from_fn(crate::observe::observe))
}

pub fn build_router_with_auth(state: AppState, config: crate::auth::config::AuthConfig) -> Router {
    use axum::{
        extract::Request,
        http::StatusCode,
        middleware::{self, Next},
        response::{IntoResponse, Response},
    };
    async fn host_check(
        config: axum::extract::State<crate::auth::config::AuthConfig>,
        request: Request,
        next: Next,
    ) -> Response {
        let allowed = request
            .headers()
            .get(axum::http::header::HOST)
            .and_then(|host| host.to_str().ok())
            .is_some_and(|host| config.allowed_hosts.iter().any(|allowed| allowed == host));
        if !allowed {
            return ApiError::new(StatusCode::MISDIRECTED_REQUEST, "misdirected_request")
                .message("Host is not allowed")
                .into_response();
        }
        next.run(request).await
    }
    let middleware_state = (state.clone(), config.clone());
    routes::router()
        .with_state(state)
        .layer(middleware::from_fn_with_state(
            middleware_state,
            crate::auth::middleware::resolve,
        ))
        .layer(axum::Extension(config.clone()))
        .layer(middleware::from_fn_with_state(
            config.clone(),
            crate::auth::access::verify,
        ))
        .layer(middleware::from_fn(crate::auth::limits::body_limit))
        .layer(middleware::from_fn_with_state(
            config.clone(),
            crate::routes::machine::ingress_limit,
        ))
        .layer(middleware::from_fn_with_state(config, host_check))
        .layer(middleware::from_fn(crate::observe::observe))
}
