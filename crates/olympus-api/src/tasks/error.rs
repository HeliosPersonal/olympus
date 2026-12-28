//! The one mapping from a task refusal to an HTTP answer.

use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
};
use olympus_app::tasks::TaskError;
use serde_json::json;

use crate::{error::ApiError, routes::runs::start_failure};

pub(super) fn invalid(field: &str, reason: &str) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request")
        .message("invalid request")
        .with("fields", json!([{"field":field,"reason":reason}]))
}

fn conflict(code: &'static str, message: &'static str) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, code).message(message)
}

fn missing(code: &'static str, message: &'static str) -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, code).message(message)
}

pub(super) fn response(error: TaskError) -> Response {
    let error = match error {
        TaskError::Validation(fields) => {
            ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request")
                .message("invalid request")
                .with("fields", json!(fields))
        }
        TaskError::InvalidReason => invalid("reason", "must be 1 to 500 characters"),
        TaskError::BriefIncomplete => {
            ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "brief_incomplete")
                .message("the brief needs an expected result and an acceptance criterion")
        }
        TaskError::ProjectNotFound => missing("project_not_found", "project not found"),
        TaskError::TaskNotFound => missing("task_not_found", "task not found"),
        TaskError::RunNotFound => missing("run_not_found", "run not found"),
        TaskError::StaleRevision { current } => {
            conflict("stale_task_revision", "stale task revision").with("current_revision", current)
        }
        TaskError::TaskCancelled => conflict("task_cancelled", "task cancelled"),
        TaskError::InvalidState(state) => ApiError::new(StatusCode::CONFLICT, "invalid_state")
            .message(format!("not allowed in the state {state}")),
        TaskError::RunActive { run_id } => {
            conflict("run_already_active", "a run of the task is live")
                .with("run_id", json!(run_id))
        }
        TaskError::IntakeConflict => conflict("intake_conflict", "the intake refuses the request"),
        TaskError::AlreadyTerminal => conflict("already_terminal", "the run has already ended"),
        TaskError::NotRerunnable => conflict("not_rerunnable", "the step cannot be rerun"),
        TaskError::Start(error) => return start_failure(error),
        TaskError::Other(_) => ApiError::internal(),
    };
    error.into_response()
}
