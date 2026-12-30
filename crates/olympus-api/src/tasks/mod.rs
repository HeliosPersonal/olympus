//! Task intake, the backlog and the owner's control of runs.

mod control;
mod error;
mod intake;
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
            "/api/v1/projects/{project_id}/tasks/free-text",
            post(intake::submit),
        )
        .route(
            "/api/v1/projects/{project_id}/tasks/intake-mentions",
            get(intake::mentions),
        )
        .route(
            "/api/v1/projects/{project_id}/tasks/intake-mentions/{mention_id}/read",
            post(intake::read_mention),
        )
        .route(
            "/api/v1/projects/{project_id}/tasks/{task_id}/intake",
            get(intake::read),
        )
        .route(
            "/api/v1/projects/{project_id}/tasks/{task_id}/intake/threads/{thread_id}/replies",
            post(intake::reply),
        )
        .route(
            "/api/v1/projects/{project_id}/tasks/{task_id}/intake/jobs/{job_id}/retry",
            post(intake::retry),
        )
        .route(
            "/api/v1/projects/{project_id}/tasks/{task_id}/intake/proposals/{proposal_id}/resolve",
            post(intake::resolve),
        )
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
            "/api/v1/projects/{project_id}/tasks/{task_id}/budget",
            post(write::budget),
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
