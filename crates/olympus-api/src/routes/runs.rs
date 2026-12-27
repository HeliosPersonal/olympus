use crate::{
    app::AppState,
    error::{ApiError, error},
};
use axum::{
    Extension, Json,
    body::to_bytes,
    extract::{Path, Request, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use olympus_app::runs::{StartRunCommand, StartRunError, StartRunOutput};
use olympus_domain::{
    domain::actor::Actor,
    ids::{ProjectId, TaskId},
    workflow::{
        request_key::RequestKey,
        run_input::{Budget, RolePolicy, Route},
    },
};
use serde::Deserialize;
use serde_json::json;

pub async fn source_revision(
    State(state): State<AppState>,
    Path(project): Path<ProjectId>,
    principal: Option<Extension<crate::auth::principal::Principal>>,
) -> Response {
    let Some(Extension(principal)) = principal else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    if !principal.can_read_project(project) {
        return error(StatusCode::NOT_FOUND, "project_not_found");
    }
    let Some(resolver) = state.source_revision else {
        return error(
            StatusCode::SERVICE_UNAVAILABLE,
            "source_revision_unavailable",
        );
    };
    match resolver.resolve(project).await {
        Ok(Some(sha)) => Json(json!({"source_revision": sha})).into_response(),
        Ok(None) | Err(_) => error(
            StatusCode::SERVICE_UNAVAILABLE,
            "source_revision_unavailable",
        ),
    }
}

#[derive(Deserialize)]
struct Body {
    task_id: TaskId,
    expected_task_revision: i32,
    #[serde(default = "default_workflow")]
    workflow_key: String,
    expected_workflow_revision: Option<i32>,
    source_revision: String,
    role_policy: RolePolicy,
    budget: Budget,
    route: Route,
}
fn default_workflow() -> String {
    "default".into()
}
fn invalid(field: &str, reason: &str) -> Response {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request")
        .message("invalid request")
        .with("fields", json!([{"field":field,"reason":reason}]))
        .into_response()
}
pub async fn start(
    State(state): State<AppState>,
    Path(project): Path<String>,
    actor: Option<Extension<Actor>>,
    headers: HeaderMap,
    request: Request,
) -> Response {
    let actor = match actor {
        None => {
            return ApiError::code_only(StatusCode::UNAUTHORIZED, "unauthenticated")
                .into_response();
        }
        Some(Extension(actor @ Actor::Owner(_))) => actor,
        _ => {
            return ApiError::code_only(StatusCode::FORBIDDEN, "forbidden").into_response();
        }
    };
    let project_id: ProjectId = match project.parse() {
        Ok(id) => id,
        Err(_) => return invalid("project_id", "invalid UUID"),
    };
    let key = match headers
        .get("Idempotency-Key")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| RequestKey::try_from(v).ok())
    {
        Some(key) => key,
        None => return invalid("Idempotency-Key", "missing or invalid key"),
    };
    let body = match to_bytes(request.into_body(), 2 * 1024 * 1024).await {
        Ok(body) => body,
        Err(_) => return invalid("body", "body is unreadable or too large"),
    };
    let body: Body = match serde_json::from_slice(&body) {
        Ok(body) => body,
        Err(_) => return invalid("body", "invalid JSON body"),
    };
    let cmd = StartRunCommand {
        project_id,
        request_key: key,
        task_id: body.task_id,
        expected_task_revision: body.expected_task_revision,
        workflow_key: body.workflow_key,
        expected_workflow_revision: body.expected_workflow_revision,
        source_revision: body.source_revision,
        role_policy: body.role_policy,
        budget: body.budget,
        route: body.route,
        actor,
    };
    match state.runs.start(cmd).await {
        Ok(result) => started(result),
        Err(error) => start_failure(error),
    }
}

/// `201` for a new run, `200` for a replay.
pub(crate) fn started(result: StartRunOutput) -> Response {
    let status = if result.replayed {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    (status, Json(result)).into_response()
}

pub(crate) fn start_failure(error: StartRunError) -> Response {
    match error {
        StartRunError::Validation(fields) => {
            ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request")
                .message("invalid request")
                .with("fields", json!(fields))
                .into_response()
        }
        StartRunError::TaskNotFound => ApiError::new(StatusCode::NOT_FOUND, "task_not_found")
            .message("task not found")
            .into_response(),
        StartRunError::WorkflowNotFound => {
            ApiError::new(StatusCode::NOT_FOUND, "workflow_not_found")
                .message("workflow not found")
                .into_response()
        }
        StartRunError::StaleTaskRevision { current } => {
            ApiError::new(StatusCode::CONFLICT, "stale_task_revision")
                .message("stale task revision")
                .with("current_revision", current)
                .into_response()
        }
        StartRunError::StaleWorkflowRevision { current } => {
            ApiError::new(StatusCode::CONFLICT, "stale_workflow_revision")
                .message("stale workflow revision")
                .with("current_revision", current)
                .into_response()
        }
        StartRunError::KeyConflict => {
            ApiError::new(StatusCode::CONFLICT, "idempotency_key_conflict")
                .message("idempotency key conflict")
                .into_response()
        }
        StartRunError::TaskCancelled => ApiError::new(StatusCode::CONFLICT, "task_cancelled")
            .message("task cancelled")
            .into_response(),
        StartRunError::RunActive { run_id } => {
            ApiError::new(StatusCode::CONFLICT, "run_already_active")
                .message("a run of the task is live")
                .with("run_id", json!(run_id))
                .into_response()
        }
        StartRunError::Unavailable => {
            ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "database_unavailable")
                .message("database unavailable")
                .into_response()
        }
        StartRunError::SourceUnavailable => crate::error::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "source_revision_unavailable",
        ),
        StartRunError::SourceMismatch => {
            crate::error::error(StatusCode::CONFLICT, "source_revision_mismatch")
        }
        _ => ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal")
            .message("internal error")
            .into_response(),
    }
}

pub async fn read(
    State(state): State<AppState>,
    Path((project, run)): Path<(ProjectId, olympus_domain::ids::RunId)>,
    principal: Option<Extension<crate::auth::principal::Principal>>,
) -> Response {
    let Some(Extension(principal)) = principal else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    if !principal.can_read_project(project) {
        return error(StatusCode::NOT_FOUND, "project_not_found");
    }
    let run_value = match state.reads.run(project, run).await {
        Ok(Some(run)) => run,
        Ok(None) => return error(StatusCode::NOT_FOUND, "run_not_found"),
        Err(_) => {
            return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error");
        }
    };
    match state.reads.steps(project, run).await {
        Ok(steps) => Json(json!({"run":run_value,"steps":steps})).into_response(),
        Err(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    }
}
