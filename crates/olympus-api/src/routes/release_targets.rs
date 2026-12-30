//! The release targets of a project: members read them, the owner registers and edits them.

use axum::{
    Extension, Json,
    body::to_bytes,
    extract::{Path, Request, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use olympus_app::release::{EvidenceError, NewReleaseTarget, TargetUse};
use serde_json::json;

use super::reads::{authorize, existing};
use crate::{
    app::AppState,
    auth::principal::{MemberRole, Principal},
    error::{ApiError, error},
};

const BODY_LIMIT: usize = 16_384;

pub async fn list(
    State(state): State<AppState>,
    Path(project): Path<String>,
    principal: Option<Extension<Principal>>,
) -> Response {
    let (_, project) = match authorize(principal, project.parse().ok(), "project_not_found") {
        Ok(v) => v,
        Err(response) => return response,
    };
    if let Err(response) = existing(&state, project).await {
        return response;
    }
    match state.release.release_targets(project).await {
        Ok(targets) => Json(json!({ "targets": targets })).into_response(),
        Err(_) => ApiError::internal().into_response(),
    }
}

fn in_use_code(used: TargetUse) -> &'static str {
    match used {
        TargetUse::DeployInFlight => "target_deploy_in_flight",
        TargetUse::ApprovalOpen => "target_approval_open",
        TargetUse::ReleasePending => "target_release_pending",
    }
}

pub async fn save(
    State(state): State<AppState>,
    Path(project): Path<String>,
    principal: Option<Extension<Principal>>,
    request: Request,
) -> Response {
    let (principal, project) = match authorize(principal, project.parse().ok(), "project_not_found")
    {
        Ok(v) => v,
        Err(response) => return response,
    };
    if !matches!(&principal, Principal::Human(human) if human.role == MemberRole::Owner) {
        return error(StatusCode::FORBIDDEN, "forbidden");
    }
    if let Err(response) = existing(&state, project).await {
        return response;
    }
    let Ok(bytes) = to_bytes(request.into_body(), BODY_LIMIT).await else {
        return error(StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large");
    };
    let Ok(target) = serde_json::from_slice::<NewReleaseTarget>(&bytes) else {
        return error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request");
    };
    match state
        .release
        .save_release_target(&principal.actor(), project, target)
        .await
    {
        Ok((target, created)) => {
            let status = if created {
                StatusCode::CREATED
            } else {
                StatusCode::OK
            };
            (status, Json(json!({ "target": target }))).into_response()
        }
        Err(EvidenceError::InvalidTarget) => {
            error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_target")
        }
        Err(EvidenceError::BaseDigestFixed) => error(StatusCode::CONFLICT, "base_digest_fixed"),
        Err(EvidenceError::TargetInUse(used)) => error(StatusCode::CONFLICT, in_use_code(used)),
        Err(_) => ApiError::internal().into_response(),
    }
}
