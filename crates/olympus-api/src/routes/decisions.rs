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
use olympus_app::runs::{NewSignal, SignalError};
use olympus_domain::{
    ids::{ProjectId, RunId},
    release::approval::ApprovalDenial,
    workflow::signals::{SignalKind, SignalOutcome},
};
use serde::Deserialize;
pub fn requires_fresh_auth(approval_scope: Option<&str>) -> bool {
    matches!(approval_scope, Some("production" | "rollback"))
}
#[derive(Deserialize)]
pub struct Decision {
    decision: String,
    subject: serde_json::Value,
    comment: Option<String>,
}
/// The answer for an approval that is not bound to the current candidate.
fn denied(denial: &ApprovalDenial) -> Response {
    let status = match denial {
        ApprovalDenial::InvalidSubject => StatusCode::UNPROCESSABLE_ENTITY,
        _ => StatusCode::CONFLICT,
    };
    let answer = ApiError::new(status, denial.code());
    match denial {
        ApprovalDenial::NotQualified(reasons) => answer.with("reasons", serde_json::json!(reasons)),
        _ => answer,
    }
    .into_response()
}
pub async fn decide(
    State(state): State<AppState>,
    Path((project, run, node)): Path<(ProjectId, RunId, String)>,
    principal: Option<Extension<Principal>>,
    request: axum::extract::Request,
) -> Response {
    let Some(Extension(Principal::Human(human))) = principal else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    if human.role != MemberRole::Owner {
        return error(StatusCode::FORBIDDEN, "forbidden");
    }
    let body: Decision = match axum::body::to_bytes(request.into_body(), 16_384).await {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(body) => body,
            Err(_) => return error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request"),
        },
        Err(_) => return error(StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large"),
    };
    if !matches!(body.decision.as_str(), "approved" | "rejected")
        || !body.subject.is_object()
        || body
            .comment
            .as_ref()
            .is_some_and(|s| s.chars().count() > 500)
    {
        return error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request");
    }
    let graph = match state.runs.workflow_graph(project, run).await {
        Ok(Some(graph)) => graph,
        Ok(None) => return error(StatusCode::NOT_FOUND, "unknown_correlation"),
        Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    };
    let scope = graph
        .nodes
        .iter()
        .find(|n| n.key == node)
        .and_then(|n| n.config.get("approval_scope"))
        .and_then(|v| v.as_str());
    if requires_fresh_auth(scope)
        && (human.auth_time < state.clock.now() - chrono::Duration::seconds(600)
            || human.auth_time > state.clock.now() + chrono::Duration::seconds(60))
    {
        return ApiError::new(StatusCode::UNAUTHORIZED, "reauth_required")
            .with("reauth_url", "/api/v1/auth/login?reauth=1")
            .into_response();
    }
    let signal = NewSignal {
        project_id: project,
        run_id: run,
        node_key: node,
        iteration: None,
        correlation_id: "decision".into(),
        kind: SignalKind::Approval,
        source: olympus_domain::domain::actor::Actor::Owner(human.member_id),
        payload: serde_json::json!({"decision":body.decision,"subject":body.subject,"comment":body.comment,"auth_time":human.auth_time}),
    };
    match state.runs.record_signal(signal).await {
        Ok(SignalOutcome::Recorded { .. }) => {
            Json(serde_json::json!({"status":"recorded"})).into_response()
        }
        Ok(SignalOutcome::Duplicate { .. }) => {
            Json(serde_json::json!({"status":"duplicate"})).into_response()
        }
        Ok(SignalOutcome::AlreadySettled) => {
            Json(serde_json::json!({"status":"already_settled"})).into_response()
        }
        Err(SignalError::PayloadTooLarge) => {
            error(StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large")
        }
        Err(SignalError::Rejected(_)) => error(StatusCode::NOT_FOUND, "unknown_correlation"),
        Err(SignalError::Denied(denial)) => denied(&denial),
        Err(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    }
}
