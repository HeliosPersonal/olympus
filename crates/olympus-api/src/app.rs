use axum::Router;
use olympus_domain::clock::SharedClock;

use crate::{error::ApiError, routes};

/// Shared state handed to every route. Later cards add fields here.
#[derive(Clone)]
pub struct AppState {
    pub source_revision:
        Option<std::sync::Arc<dyn olympus_app::worktrees::mirror::SourceRevisionResolver>>,
    pub clock: SharedClock,
    pub identity: std::sync::Arc<dyn olympus_app::identity::IdentityStore>,
    pub runs: std::sync::Arc<dyn olympus_app::runs::RunCommands>,
    pub tasks: std::sync::Arc<dyn olympus_app::tasks::TaskBoard>,
    pub intake: std::sync::Arc<dyn olympus_app::tasks::TaskIntakeStore>,
    pub work_queue: std::sync::Arc<dyn olympus_app::execution::WorkQueue>,
    pub members: std::sync::Arc<dyn olympus_app::members::MemberAdmin>,
    pub reads: std::sync::Arc<dyn olympus_app::reads::PortalReads>,
    pub projects: std::sync::Arc<dyn olympus_app::projects::ProjectRegistry>,
    pub workflows: std::sync::Arc<dyn olympus_app::workflow::revisions::WorkflowRevisions>,
    pub profiles: std::sync::Arc<dyn olympus_app::profiles::ProfileEditor>,
    pub webhooks: std::sync::Arc<dyn olympus_app::webhooks::WebhookLedger>,
    pub artifacts: std::sync::Arc<dyn olympus_app::artifacts::store::ArtifactStore>,
    pub artifact_max_bytes: u64,
    pub artifact_catalog: std::sync::Arc<dyn olympus_app::artifacts::ArtifactCatalog>,
    pub attempt_directory: std::sync::Arc<dyn olympus_app::artifacts::AttemptDirectory>,
    pub run_directory: std::sync::Arc<dyn olympus_app::artifacts::RunDirectory>,
    pub job_inputs: std::sync::Arc<dyn olympus_app::agent_jobs::ports::JobInputs>,
    pub cost: std::sync::Arc<dyn olympus_app::cost::CostSource>,
    /// The directory of the built portal.
    pub portal_root: std::sync::Arc<std::path::Path>,
    pub inbox: std::sync::Arc<dyn olympus_app::inbox::DecisionInbox>,
    pub telegram_binding: std::sync::Arc<dyn olympus_app::owner_channel::TelegramBinding>,
    pub commands: std::sync::Arc<dyn olympus_app::owner_channel::CommandDispatcher>,
    pub outbox: std::sync::Arc<dyn olympus_app::owner_channel::OwnerOutbox>,
    pub redactor: olympus_domain::redact::Redactor,
    pub owner_control: std::sync::Arc<olympus_app::owner_channel::OwnerControl>,
    pub preferences: std::sync::Arc<dyn olympus_app::owner_channel::OwnerPreferences>,
    pub release: std::sync::Arc<dyn olympus_app::release::ReleaseEvidence>,
    pub approval: std::sync::Arc<dyn olympus_app::release::approval::ReleaseApproval>,
    pub observations: std::sync::Arc<dyn olympus_app::release::observe::ReleaseObservations>,
    /// Which integrations the settings of this process cover.
    pub integrations: crate::routes::integrations::Integrations,
}

impl AppState {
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

    /// Serves the built portal from another directory than the image's.
    #[must_use]
    pub fn with_portal_root(mut self, root: impl Into<std::sync::Arc<std::path::Path>>) -> Self {
        self.portal_root = root.into();
        self
    }

    /// Installs the integration states read from the environment.
    #[must_use]
    pub fn with_integrations(
        mut self,
        integrations: crate::routes::integrations::Integrations,
    ) -> Self {
        self.integrations = integrations;
        self
    }

    /// Installs the source of usage cost.
    #[must_use]
    pub fn with_cost(mut self, cost: std::sync::Arc<dyn olympus_app::cost::CostSource>) -> Self {
        self.cost = cost;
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
    let host_config = config.clone();
    layered_router(routes::router(), state, config)
        .layer(axum::middleware::from_fn_with_state(
            host_config,
            host_check,
        ))
        .layer(axum::middleware::from_fn(crate::observe::observe))
}

async fn host_check(
    config: axum::extract::State<crate::auth::config::AuthConfig>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::{http::StatusCode, response::IntoResponse};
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
fn layered_router(
    router: Router<AppState>,
    state: AppState,
    config: crate::auth::config::AuthConfig,
) -> Router {
    use axum::middleware;
    let middleware_state = (state.clone(), config.clone());
    router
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
}

/// Router exposed only to agent Jobs. Forwarded addresses are never trusted here.
pub fn build_agent_router(state: AppState, mut config: crate::auth::config::AuthConfig) -> Router {
    config.trusted_proxy_cidrs.clear();
    async fn boundary(
        request: axum::extract::Request,
        next: axum::middleware::Next,
    ) -> axum::response::Response {
        use axum::response::IntoResponse;
        if request
            .extensions()
            .get::<axum::extract::MatchedPath>()
            .is_none()
        {
            return axum::http::StatusCode::NOT_FOUND.into_response();
        }
        if request.method() == axum::http::Method::POST
            && request
                .extensions()
                .get::<axum::extract::MatchedPath>()
                .is_some_and(|p| p.as_str() == "/api/v1/projects/{project_id}/artifacts")
            && !request
                .headers()
                .get(axum::http::header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.starts_with("Bearer v1."))
        {
            return axum::http::StatusCode::UNAUTHORIZED.into_response();
        }
        next.run(request).await
    }
    // Reject absent routes before the production human authentication boundary.
    let host_config = config.clone();
    layered_router(routes::agent_router(), state, config)
        .layer(axum::middleware::from_fn(boundary))
        .layer(axum::middleware::from_fn_with_state(
            host_config,
            host_check,
        ))
        .layer(axum::middleware::from_fn(crate::observe::observe))
}

/// Enforces the split before authentication or portal fallback.
pub fn build_split_main_router(state: AppState, config: crate::auth::config::AuthConfig) -> Router {
    async fn boundary(
        request: axum::extract::Request,
        next: axum::middleware::Next,
    ) -> axum::response::Response {
        use axum::response::IntoResponse;
        let path = request.uri().path();
        if path.starts_with("/api/v1/agent/") {
            return axum::http::StatusCode::NOT_FOUND.into_response();
        }
        if request.method() == axum::http::Method::POST
            && request
                .extensions()
                .get::<axum::extract::MatchedPath>()
                .is_some_and(|p| p.as_str() == "/api/v1/projects/{project_id}/artifacts")
            && request
                .headers()
                .get(axum::http::header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.starts_with("Bearer v1."))
        {
            return axum::http::StatusCode::UNAUTHORIZED.into_response();
        }
        next.run(request).await
    }
    let host_config = config.clone();
    layered_router(routes::router(), state, config)
        .layer(axum::middleware::from_fn(boundary))
        .layer(axum::middleware::from_fn_with_state(
            host_config,
            host_check,
        ))
        .layer(axum::middleware::from_fn(crate::observe::observe))
}
