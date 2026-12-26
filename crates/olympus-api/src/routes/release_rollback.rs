//! The owner's compatibility statement and the read of a run's rollback.

use axum::{
    Extension, Json,
    body::Bytes,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use olympus_app::release::approval::{RollbackStatement, StatementError, StatementOutcome};
use olympus_domain::{domain::actor::Actor, ids::RunId};
use serde_json::json;

use super::reads::authorize;
use crate::{
    app::AppState,
    auth::principal::{MemberRole, Principal},
    error::{ApiError, error},
};

fn invalid() -> Response {
    error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request")
}

pub async fn record(
    State(state): State<AppState>,
    Path((project, target)): Path<(String, String)>,
    principal: Option<Extension<Principal>>,
    body: Bytes,
) -> Response {
    let Some(Extension(Principal::Human(human))) = principal else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    if human.role != MemberRole::Owner {
        return error(StatusCode::FORBIDDEN, "forbidden");
    }
    let Ok(project) = project.parse() else {
        return error(StatusCode::NOT_FOUND, "target_not_found");
    };
    let Ok(statement) = serde_json::from_slice::<RollbackStatement>(&body) else {
        return invalid();
    };
    let actor = Actor::Owner(human.member_id);
    match state
        .approval
        .record_statement(&actor, project, &target, statement)
        .await
    {
        Ok(StatementOutcome::Recorded { id }) => {
            (StatusCode::CREATED, Json(json!({ "id": id }))).into_response()
        }
        Ok(StatementOutcome::Duplicate) => Json(json!({"status":"duplicate"})).into_response(),
        Err(StatementError::TargetNotFound) => error(StatusCode::NOT_FOUND, "target_not_found"),
        Err(StatementError::Invalid) => invalid(),
        Err(StatementError::Conflict) => error(StatusCode::CONFLICT, "statement_conflict"),
        Err(StatementError::Storage(_)) => ApiError::internal().into_response(),
    }
}

pub async fn read(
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
    match state.approval.rollback_status(project, run).await {
        Ok(Some(view)) => Json(json!({ "rollback": view })).into_response(),
        Ok(None) => error(StatusCode::NOT_FOUND, "run_not_found"),
        Err(_) => ApiError::internal().into_response(),
    }
}
