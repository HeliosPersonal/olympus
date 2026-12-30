//! The recorded usage of a project's attempts.

use std::collections::HashMap;

use axum::{
    Extension, Json,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use chrono::Duration;
use serde_json::json;

use super::reads::{authorize, existing};
use crate::{
    app::AppState,
    auth::principal::Principal,
    error::{ApiError, error},
};

const MAX_ATTEMPTS: u32 = 1000;

pub async fn read(
    State(state): State<AppState>,
    Path(project): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    principal: Option<Extension<Principal>>,
) -> Response {
    let (_, project) = match authorize(principal, project.parse().ok(), "project_not_found") {
        Ok(v) => v,
        Err(response) => return response,
    };
    if let Err(response) = existing(&state, project).await {
        return response;
    }
    // `0` is all history.
    let days = match query.get("days").map_or("7", String::as_str) {
        "0" => None,
        "1" => Some(1),
        "7" => Some(7),
        _ => return error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request"),
    };
    let since = days.map(|days| state.clock.now() - Duration::days(days));
    match state.reads.usage(project, since, MAX_ATTEMPTS + 1).await {
        Ok(mut attempts) => {
            let truncated = attempts.len() > MAX_ATTEMPTS as usize;
            attempts.truncate(MAX_ATTEMPTS as usize);
            Json(json!({ "attempts": attempts, "truncated": truncated })).into_response()
        }
        Err(_) => ApiError::internal().into_response(),
    }
}
