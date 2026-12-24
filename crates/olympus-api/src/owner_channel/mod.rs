//! The owner channel routes: the portal's Telegram binding and the gateway's updates.

mod binding_routes;
mod outbox_routes;
mod provenance_routes;
mod settings_routes;
mod update_route;

use axum::{
    Router,
    routing::{get, post},
};

use crate::app::AppState;

pub(crate) const UPDATES_PATH: &str = "/api/v1/owner-channel/updates";
pub(crate) const CLAIM_PATH: &str = "/api/v1/owner-channel/outbox/claim";
pub(crate) const RESULT_PATH: &str = "/api/v1/owner-channel/outbox/{outbox_id}/result";
pub(crate) const CHANNEL_STATE_PATH: &str = "/api/v1/owner-channel/channel-state";

/// Whether a request path belongs to the gateway.
pub(crate) fn is_gateway_path(path: &str) -> bool {
    [UPDATES_PATH, CLAIM_PATH, CHANNEL_STATE_PATH].contains(&path)
        || path
            .strip_prefix("/api/v1/owner-channel/outbox/")
            .and_then(|rest| rest.strip_suffix("/result"))
            .is_some_and(|id| !id.is_empty() && !id.contains('/'))
}

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/owner-channel/binding", get(binding_routes::read))
        .route(
            "/api/v1/owner-channel/binding/code",
            post(binding_routes::issue_code),
        )
        .route(
            "/api/v1/owner-channel/binding/{binding_id}/confirm",
            post(binding_routes::confirm),
        )
        .route(
            "/api/v1/owner-channel/binding/{binding_id}/revoke",
            post(binding_routes::revoke),
        )
        .route(
            "/api/v1/owner-channel/preferences",
            get(settings_routes::read_preferences).post(settings_routes::save_preferences),
        )
        .route("/api/v1/owner-channel/pause", get(settings_routes::pause))
        .route(
            "/api/v1/owner-channel/resume",
            post(settings_routes::resume_all),
        )
        .route(
            "/api/v1/projects/{project_id}/runs/{run_id}/resume",
            post(settings_routes::resume_run),
        )
        .route(
            "/api/v1/projects/{project_id}/runs/{run_id}/provenance",
            get(provenance_routes::read),
        )
        .route(UPDATES_PATH, post(update_route::receive))
        .route(CLAIM_PATH, post(outbox_routes::claim))
        .route(RESULT_PATH, post(outbox_routes::result))
        .route(CHANNEL_STATE_PATH, post(outbox_routes::channel_state))
}
