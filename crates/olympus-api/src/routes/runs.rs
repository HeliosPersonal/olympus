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
use olympus_core::{
    domain::actor::Actor,
    ids::{ProjectId, TaskId},
    workflow::{
        run_input::{Budget, RolePolicy, Route},
        start_run::{RequestKey, StartRunCommand, StartRunError, start_run},
    },
};
use serde::Deserialize;
use serde_json::json;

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
    match start_run(&state.pool, state.clock.as_ref(), cmd).await {
        Ok(result) => (
            if result.replayed {
                StatusCode::OK
            } else {
                StatusCode::CREATED
            },
            Json(result),
        )
            .into_response(),
        Err(StartRunError::Validation(fields)) => {
            ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request")
                .message("invalid request")
                .with("fields", json!(fields))
                .into_response()
        }
        Err(StartRunError::TaskNotFound) => ApiError::new(StatusCode::NOT_FOUND, "task_not_found")
            .message("task not found")
            .into_response(),
        Err(StartRunError::WorkflowNotFound) => {
            ApiError::new(StatusCode::NOT_FOUND, "workflow_not_found")
                .message("workflow not found")
                .into_response()
        }
        Err(StartRunError::StaleTaskRevision { current }) => {
            ApiError::new(StatusCode::CONFLICT, "stale_task_revision")
                .message("stale task revision")
                .with("current_revision", current)
                .into_response()
        }
        Err(StartRunError::StaleWorkflowRevision { current }) => {
            ApiError::new(StatusCode::CONFLICT, "stale_workflow_revision")
                .message("stale workflow revision")
                .with("current_revision", current)
                .into_response()
        }
        Err(StartRunError::KeyConflict) => {
            ApiError::new(StatusCode::CONFLICT, "idempotency_key_conflict")
                .message("idempotency key conflict")
                .into_response()
        }
        Err(StartRunError::Database(
            sqlx::Error::PoolTimedOut
            | sqlx::Error::PoolClosed
            | sqlx::Error::Io(_)
            | sqlx::Error::Tls(_),
        )) => ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "database_unavailable")
            .message("database unavailable")
            .into_response(),
        Err(_) => ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal")
            .message("internal error")
            .into_response(),
    }
}

pub async fn read(
    State(state): State<AppState>,
    Path((project, run)): Path<(ProjectId, olympus_core::ids::RunId)>,
    principal: Option<Extension<crate::auth::principal::Principal>>,
) -> Response {
    let Some(Extension(principal)) = principal else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    if !principal.can_read_project(project) {
        return error(StatusCode::NOT_FOUND, "project_not_found");
    }
    let result: Result<Option<serde_json::Value>,_> = sqlx::query_scalar("SELECT json_build_object('id',r.id,'project_id',r.project_id,'task_id',r.task_id,'task_revision',r.task_revision,'workflow_key',w.workflow_key,'workflow_revision',w.revision,'workflow_revision_id',r.workflow_revision_id,'source_revision',r.source_revision,'semantics_version',r.semantics_version,'status',r.status,'status_reason',r.status_reason,'created_at',r.created_at,'updated_at',r.updated_at) FROM run r JOIN workflow_revision w ON w.id=r.workflow_revision_id WHERE r.id=$1 AND r.project_id=$2").bind(run.as_uuid()).bind(project.as_uuid()).fetch_optional(&state.pool).await;
    let run_value = match result {
        Ok(Some(run)) => run,
        Ok(None) => return error(StatusCode::NOT_FOUND, "run_not_found"),
        Err(_) => {
            return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error");
        }
    };
    let steps: Result<Vec<serde_json::Value>,_> = sqlx::query_scalar("SELECT json_build_object('id',id,'node_key',node_key,'node_kind',node_kind,'iteration',iteration,'status',status,'status_reason',status_reason) FROM step WHERE run_id=$1 AND project_id=$2 ORDER BY created_at,id").bind(run.as_uuid()).bind(project.as_uuid()).fetch_all(&state.pool).await;
    match steps {
        Ok(steps) => Json(json!({"run":run_value,"steps":steps})).into_response(),
        Err(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    }
}
