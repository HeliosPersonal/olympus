//! The owner channel routes: the portal's Telegram binding and the gateway's updates.

mod binding_routes;
mod update_route;

use axum::{
    Router,
    routing::{get, post},
};

use crate::app::AppState;

pub(crate) const UPDATES_PATH: &str = "/api/v1/owner-channel/updates";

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
        .route(UPDATES_PATH, post(update_route::receive))
}
