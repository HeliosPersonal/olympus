use crate::{
    app::AppState,
    auth::principal::{MemberRole, Principal},
    error::{ApiError, error},
};
use axum::{
    Extension, Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use olympus_app::reads::ProjectScope;
use olympus_domain::ids::{ProjectId, RunId, TaskId};
use serde_json::json;

fn internal() -> Response {
    ApiError::internal().into_response()
}

/// Returns the principal when the caller may read the project. Bearer-only callers never reach
/// these Human routes: the middleware answers 401 first.
fn authorize(
    principal: Option<Extension<Principal>>,
    project: Option<ProjectId>,
    not_found: &'static str,
) -> Result<(Principal, ProjectId), Response> {
    let Some(Extension(principal)) = principal else {
        return Err(error(StatusCode::UNAUTHORIZED, "unauthenticated"));
    };
    let Some(project) = project else {
        return Err(error(StatusCode::NOT_FOUND, not_found));
    };
    if !principal.can_read_project(project) {
        return Err(error(StatusCode::NOT_FOUND, "project_not_found"));
    }
    Ok((principal, project))
}

pub async fn projects(
    State(state): State<AppState>,
    principal: Option<Extension<Principal>>,
) -> Response {
    let Some(Extension(Principal::Human(human))) = principal else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    let visible = if human.role == MemberRole::Owner {
        ProjectScope::All
    } else {
        ProjectScope::Only(human.project_ids)
    };
    match state.reads.projects(visible).await {
        Ok(projects) => Json(json!({ "projects": projects })).into_response(),
        Err(_) => internal(),
    }
}

pub async fn tasks(
    State(state): State<AppState>,
    Path(project): Path<String>,
    principal: Option<Extension<Principal>>,
) -> Response {
    let (_, project) = match authorize(principal, project.parse().ok(), "project_not_found") {
        Ok(v) => v,
        Err(response) => return response,
    };
    match state.reads.project_exists(project).await {
        Ok(true) => {}
        Ok(false) => return error(StatusCode::NOT_FOUND, "project_not_found"),
        Err(_) => return internal(),
    }
    match state.reads.tasks(project).await {
        Ok(tasks) => Json(json!({ "tasks": tasks })).into_response(),
        Err(_) => internal(),
    }
}

pub async fn task(
    State(state): State<AppState>,
    Path((project, task)): Path<(String, String)>,
    principal: Option<Extension<Principal>>,
) -> Response {
    let (_, project) = match authorize(principal, project.parse().ok(), "project_not_found") {
        Ok(v) => v,
        Err(response) => return response,
    };
    let Ok(task) = task.parse::<TaskId>() else {
        return error(StatusCode::NOT_FOUND, "task_not_found");
    };
    match state.reads.task(project, task).await {
        Ok(Some(task)) => Json(json!({ "task": task })).into_response(),
        Ok(None) => error(StatusCode::NOT_FOUND, "task_not_found"),
        Err(_) => internal(),
    }
}

pub async fn attempts(
    State(state): State<AppState>,
    Path((project, run)): Path<(String, String)>,
    principal: Option<Extension<Principal>>,
) -> Response {
    let (_, project) = match authorize(principal, project.parse().ok(), "project_not_found") {
        Ok(v) => v,
        Err(response) => return response,
    };
    let Ok(run) = run.parse::<RunId>() else {
        return error(StatusCode::NOT_FOUND, "run_not_found");
    };
    let exists = state.run_directory.exists(project, run).await;
    match exists {
        Ok(true) => {}
        Ok(false) => return error(StatusCode::NOT_FOUND, "run_not_found"),
        Err(_) => return internal(),
    }
    match state.reads.attempts(project, run).await {
        Ok(attempts) => Json(json!({ "attempts": attempts })).into_response(),
        Err(_) => internal(),
    }
}
