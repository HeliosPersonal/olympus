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
use olympus_core::{
    ids::{ProjectId, RunId},
    workflow::{
        graph::WorkflowGraph,
        signals::{NewSignal, SignalError, SignalKind, SignalOutcome, record_signal},
    },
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
fn error(status: StatusCode, code: &str) -> Response {
    (
        status,
        Json(serde_json::json!({"error":{"code":code,"message":code}})),
    )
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
    let graph:Result<Option<serde_json::Value>,_>=sqlx::query_scalar("SELECT w.graph FROM run r JOIN workflow_revision w ON w.id=r.workflow_revision_id WHERE r.id=$1 AND r.project_id=$2").bind(run.as_uuid()).bind(project.as_uuid()).fetch_optional(&state.pool).await;
    let graph: WorkflowGraph = match graph {
        Ok(Some(graph)) => match serde_json::from_value(graph) {
            Ok(graph) => graph,
            Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
        },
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
        return (StatusCode::UNAUTHORIZED,Json(serde_json::json!({"error":{"code":"reauth_required","message":"reauth_required","reauth_url":"/api/v1/auth/login?reauth=1"}}))).into_response();
    }
    let signal = NewSignal {
        project_id: project,
        run_id: run,
        node_key: node,
        iteration: None,
        correlation_id: "decision".into(),
        kind: SignalKind::Approval,
        source: olympus_core::domain::actor::Actor::Owner(human.member_id),
        payload: serde_json::json!({"decision":body.decision,"subject":body.subject,"comment":body.comment,"auth_time":human.auth_time}),
    };
    match record_signal(&state.pool, state.clock.as_ref(), signal).await {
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
        Err(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    }
}
