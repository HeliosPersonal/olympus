use axum::Router;
use olympus_core::clock::SharedClock;

use crate::routes;

/// Shared state handed to every route. Later cards add fields here.
#[derive(Clone)]
pub struct AppState {
    pub clock: SharedClock,
    pub pool: sqlx::PgPool,
}

impl AppState {
    pub fn new(pool: sqlx::PgPool, clock: SharedClock) -> Self {
        Self { pool, clock }
    }
}

/// Builds the HTTP router. Paths outside the registered routes answer 404 with an empty body.
pub fn build_router(state: AppState) -> Router {
    routes::router().with_state(state)
}
