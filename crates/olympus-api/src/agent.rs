//! What an agent Job may read: the inputs that its attempt was reserved with.

use axum::{
    Extension, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::Response,
    routing::get,
};
use olympus_domain::ids::{ArtifactId, AttemptId};

use crate::{
    app::AppState,
    artifacts::{internal, send_artifact},
    auth::{config::AuthConfig, machine::agent_token},
    error::{error, rate_limited},
};

const RATE_PER_MINUTE: f64 = 120.0;
const RATE_BURST: f64 = 60.0;

pub fn router() -> Router<AppState> {
    Router::new().route(
        "/api/v1/agent/attempts/{attempt_id}/inputs/{artifact_id}",
        get(input),
    )
}

/// The fencing token of a bearer token for this attempt.
fn fence(
    state: &AppState,
    config: &AuthConfig,
    headers: &HeaderMap,
    attempt: AttemptId,
) -> Option<i64> {
    let token = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let key = config.agent_token_key.as_deref()?;
    agent_token::verify(
        key,
        token.strip_prefix("Bearer ")?,
        attempt,
        state.clock.now(),
    )
}

async fn input(
    State(state): State<AppState>,
    config: Option<Extension<AuthConfig>>,
    Path((attempt, artifact)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    let unauthenticated = || error(StatusCode::UNAUTHORIZED, "unauthenticated");
    let (Some(Extension(config)), Ok(attempt)) = (config, attempt.parse::<AttemptId>()) else {
        return unauthenticated();
    };
    let Some(fence) = fence(&state, &config, &headers, attempt) else {
        return unauthenticated();
    };
    if let Err(retry) =
        config
            .rate_limits
            .consume(&format!("input:{attempt}"), RATE_PER_MINUTE, RATE_BURST)
    {
        return rate_limited(retry);
    }
    let project = match state.attempt_directory.find(attempt).await {
        Ok(Some(row))
            if row.fencing_token == fence
                && row.attempt_fencing_token == fence
                && row.attempt_status == "started"
                && row.status == "claimed" =>
        {
            row.project_id
        }
        Ok(_) => return error(StatusCode::CONFLICT, "stale_fence"),
        Err(err) => return internal("attempt lookup failed", &err),
    };
    // Every cause has the same answer, so that a Job cannot ask which artifacts exist.
    let not_found = || error(StatusCode::NOT_FOUND, "artifact_not_found");
    let Ok(artifact) = artifact.parse::<ArtifactId>() else {
        return not_found();
    };
    match state.job_inputs.declared(attempt, artifact).await {
        Ok(true) => send_artifact(&state, project, artifact).await,
        Ok(false) => not_found(),
        Err(err) => internal("input lookup failed", &err),
    }
}
