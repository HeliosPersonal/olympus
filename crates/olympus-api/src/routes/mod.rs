use axum::Router;
use axum::routing::get;

use crate::app::AppState;

mod health;
mod runs;

/// Routes owned by this crate. Every path must stay under `/healthz`, `/readyz` or `/api/v1/`.
pub fn router() -> Router<AppState> {
    Router::new().route("/healthz", get(health::healthz)).route(
        "/api/v1/projects/{project_id}/runs",
        axum::routing::post(runs::start),
    )
}
