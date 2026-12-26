//! How Telegram steered a run, for everyone who may read the run.

use axum::{
    Extension, Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use olympus_domain::ids::{ProjectId, RunId};
use serde_json::json;

use crate::{
    app::AppState,
    auth::principal::Principal,
    error::{ApiError, error},
};

const EVENTS: i64 = 50;

pub(super) async fn read(
    State(state): State<AppState>,
    principal: Option<Extension<Principal>>,
    Path((project, run)): Path<(String, String)>,
) -> Response {
    let Some(Extension(principal)) = principal else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    let project = project.parse::<ProjectId>().ok();
    let Some(project) = project.filter(|project| principal.can_read_project(*project)) else {
        return error(StatusCode::NOT_FOUND, "project_not_found");
    };
    let Ok(run) = run.parse::<RunId>() else {
        return error(StatusCode::NOT_FOUND, "run_not_found");
    };
    match state.run_directory.exists(project, run).await {
        Ok(true) => {}
        Ok(false) => return error(StatusCode::NOT_FOUND, "run_not_found"),
        Err(_) => return ApiError::internal().into_response(),
    }
    match state.owner_control.store.steering(run, EVENTS).await {
        Ok(found) => {
            let events: Vec<_> = found
                .iter()
                .map(|event| json!({"at":event.at,"channel":"telegram","action":event.action,"update_id":event.update_id}))
                .collect();
            Json(json!({"steered_from_telegram": !events.is_empty(), "events": events}))
                .into_response()
        }
        Err(cause) => {
            tracing::warn!(%cause, "the provenance read failed");
            ApiError::internal().into_response()
        }
    }
}
