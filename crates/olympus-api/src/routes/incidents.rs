//! The incidents that release observation recorded for a project.

use axum::{
    Extension, Json,
    extract::{Path, State},
    response::{IntoResponse, Response},
};
use serde_json::json;

use super::reads::{authorize, existing};
use crate::{app::AppState, auth::principal::Principal, error::ApiError};

pub async fn read(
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
    match state.observations.incidents(project).await {
        Ok(incidents) => Json(json!({ "incidents": incidents })).into_response(),
        Err(_) => ApiError::internal().into_response(),
    }
}
