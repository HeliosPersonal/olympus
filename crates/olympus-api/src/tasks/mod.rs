//! Task intake, the backlog and the owner's control of runs.

mod control;
mod error;
mod read;
mod request;
mod write;

use axum::{
    Router,
    routing::{get, post},
};

use crate::app::AppState;

/// The task routes of one project.
pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/projects/{project_id}/tasks",
            get(read::list).post(write::create),
        )
        .route("/api/v1/projects/{project_id}/tasks/next", get(read::next))
        .route(
            "/api/v1/projects/{project_id}/tasks/{task_id}",
            get(read::get),
        )
        .route(
            "/api/v1/projects/{project_id}/tasks/{task_id}/edit",
            post(write::edit),
        )
        .route(
            "/api/v1/projects/{project_id}/tasks/{task_id}/queue",
            post(write::queue),
        )
        .route(
            "/api/v1/projects/{project_id}/tasks/{task_id}/start",
            post(control::start),
        )
        .route(
            "/api/v1/projects/{project_id}/tasks/{task_id}/cancel",
            post(write::cancel),
        )
        .route(
            "/api/v1/projects/{project_id}/runs/{run_id}/cancel",
            post(control::cancel_run),
        )
        .route(
            "/api/v1/projects/{project_id}/runs/{run_id}/rerun",
            post(control::rerun),
        )
}
