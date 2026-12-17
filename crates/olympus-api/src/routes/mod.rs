use axum::Router;
use axum::routing::get;

use crate::app::AppState;

mod health;

/// Routes owned by this crate. Every path must stay under `/healthz`, `/readyz` or `/api/v1/`.
pub fn router() -> Router<AppState> {
    Router::new().route("/healthz", get(health::healthz))
}
