use crate::{
    app::AppState,
    auth::principal::{MemberRole, Principal},
};
use axum::{
    Extension, Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use olympus_core::ids::{ProjectId, RunId, TaskId};
use serde_json::{Value, json};

fn error(status: StatusCode, code: &str) -> Response {
    (status, Json(json!({"error":{"code":code,"message":code}}))).into_response()
}

fn internal() -> Response {
    error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error")
}

/// Returns the principal when the caller may read the project. Bearer-only callers never reach
/// these Human routes: the middleware answers 401 first.
fn authorize(
    principal: Option<Extension<Principal>>,
    project: Option<ProjectId>,
    not_found: &str,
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
    let all = human.role == MemberRole::Owner;
    let rows: Result<Vec<Value>, _> = sqlx::query_scalar(
        "SELECT json_build_object('id',id,'slug',slug,'name',name) FROM project WHERE ($1 OR id = ANY($2)) ORDER BY slug",
    )
    .bind(all)
    .bind(human.project_ids.iter().map(|id| id.as_uuid()).collect::<Vec<_>>())
    .fetch_all(&state.pool)
    .await;
    match rows {
        Ok(projects) => Json(json!({ "projects": projects })).into_response(),
        Err(_) => internal(),
    }
}

const TASK_VIEW: &str = "json_build_object('id',t.id,'project_id',t.project_id,'task_key',t.task_key,'revision',t.revision,'title',t.title,'brief',t.brief,'latest_run',(SELECT json_build_object('id',r.id,'status',r.status,'status_reason',r.status_reason,'workflow_revision',w.revision) FROM run r JOIN workflow_revision w ON w.id=r.workflow_revision_id WHERE r.task_id=t.id AND r.project_id=t.project_id ORDER BY r.created_at DESC, r.id DESC LIMIT 1))";

pub async fn tasks(
    State(state): State<AppState>,
    Path(project): Path<String>,
    principal: Option<Extension<Principal>>,
) -> Response {
    let (_, project) = match authorize(principal, project.parse().ok(), "project_not_found") {
        Ok(v) => v,
        Err(response) => return response,
    };
    match sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM project WHERE id=$1)")
        .bind(project.as_uuid())
        .fetch_one(&state.pool)
        .await
    {
        Ok(true) => {}
        Ok(false) => return error(StatusCode::NOT_FOUND, "project_not_found"),
        Err(_) => return internal(),
    }
    let sql = format!(
        "SELECT {TASK_VIEW} FROM task t WHERE t.project_id=$1 ORDER BY t.task_key LIMIT 100"
    );
    let rows: Result<Vec<Value>, _> = sqlx::query_scalar(&sql)
        .bind(project.as_uuid())
        .fetch_all(&state.pool)
        .await;
    match rows {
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
    let sql = format!("SELECT {TASK_VIEW} FROM task t WHERE t.id=$1 AND t.project_id=$2");
    let row: Result<Option<Value>, _> = sqlx::query_scalar(&sql)
        .bind(task.as_uuid())
        .bind(project.as_uuid())
        .fetch_optional(&state.pool)
        .await;
    match row {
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
    let exists: Result<bool, _> =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM run WHERE id=$1 AND project_id=$2)")
            .bind(run.as_uuid())
            .bind(project.as_uuid())
            .fetch_one(&state.pool)
            .await;
    match exists {
        Ok(true) => {}
        Ok(false) => return error(StatusCode::NOT_FOUND, "run_not_found"),
        Err(_) => return internal(),
    }
    let rows: Result<Vec<Value>, _> = sqlx::query_scalar(
        "SELECT json_build_object('id',a.id,'step_id',a.step_id,'node_key',s.node_key,'attempt_no',a.attempt_no,'iteration',a.iteration,'status',a.status,'failure_class',a.failure_class,'worker_id',a.worker_id,'started_at',a.started_at,'finished_at',a.finished_at) FROM attempt a JOIN step s ON s.id=a.step_id AND s.project_id=a.project_id WHERE a.run_id=$1 AND a.project_id=$2 ORDER BY a.started_at, a.id",
    )
    .bind(run.as_uuid())
    .bind(project.as_uuid())
    .fetch_all(&state.pool)
    .await;
    match rows {
        Ok(attempts) => Json(json!({ "attempts": attempts })).into_response(),
        Err(_) => internal(),
    }
}
