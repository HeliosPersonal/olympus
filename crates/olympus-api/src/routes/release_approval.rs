//! The view and revoke routes of a production approval.

use axum::{
    Extension, Json,
    body::Bytes,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use olympus_app::release::approval::{ApprovalError, RevokeOutcome};
use olympus_domain::{
    domain::actor::Actor,
    ids::{ProjectId, RunId},
};
use serde_json::json;

use super::reads::authorize;
use crate::{
    app::AppState,
    auth::principal::{MemberRole, Principal},
    error::{ApiError, error},
};

fn refusal(failure: &ApprovalError) -> Response {
    match failure {
        ApprovalError::RunNotFound => error(StatusCode::NOT_FOUND, "run_not_found"),
        ApprovalError::ApprovalNotFound => error(StatusCode::NOT_FOUND, "approval_not_found"),
        ApprovalError::AlreadyConsumed => error(StatusCode::CONFLICT, "already_consumed"),
        ApprovalError::Storage(_) => ApiError::internal().into_response(),
    }
}

pub async fn view(
    State(state): State<AppState>,
    Path((project, run, node)): Path<(String, String, String)>,
    principal: Option<Extension<Principal>>,
) -> Response {
    let (_, project) = match authorize(principal, project.parse().ok(), "project_not_found") {
        Ok(v) => v,
        Err(response) => return response,
    };
    let Ok(run) = run.parse::<RunId>() else {
        return error(StatusCode::NOT_FOUND, "run_not_found");
    };
    match state.approval.view(project, run, &node).await {
        Ok(view) => Json(json!({ "approval": view })).into_response(),
        Err(failure) => refusal(&failure),
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RevokeBody {
    reason: String,
}

pub async fn revoke(
    State(state): State<AppState>,
    Path((project, run, node)): Path<(ProjectId, RunId, String)>,
    principal: Option<Extension<Principal>>,
    body: Bytes,
) -> Response {
    let Some(Extension(Principal::Human(human))) = principal else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    if human.role != MemberRole::Owner {
        return error(StatusCode::FORBIDDEN, "forbidden");
    }
    let reason = serde_json::from_slice::<RevokeBody>(&body)
        .ok()
        .map(|body| body.reason)
        .filter(|reason| (1..=500).contains(&reason.chars().count()) && !reason.contains('\0'));
    let Some(reason) = reason else {
        return error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request");
    };
    let actor = Actor::Owner(human.member_id);
    match state
        .approval
        .revoke(&actor, project, run, &node, &reason)
        .await
    {
        Ok(RevokeOutcome::Revoked) => Json(json!({"status":"revoked"})).into_response(),
        Ok(RevokeOutcome::Duplicate) => Json(json!({"status":"duplicate"})).into_response(),
        Err(failure) => refusal(&failure),
    }
}
