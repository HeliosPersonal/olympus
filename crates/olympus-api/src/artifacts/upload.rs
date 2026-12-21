use axum::{
    Extension, Json,
    extract::{Path, Request, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use futures::StreamExt;
use olympus_core::{
    artifacts::{
        service::{self, ArtifactError, NewArtifact},
        store::{ByteStream, PutLimits},
    },
    domain::actor::Actor,
    ids::{AttemptId, ProjectId, RunId, StepId},
};
use serde_json::json;
use sqlx::Row;

use super::{error, internal, percent_decode, view_json};
use crate::{
    app::AppState,
    auth::{
        config::AuthConfig,
        principal::{MemberRole, Principal},
    },
};

const RATE_PER_MINUTE: f64 = 600.0;
const RATE_BURST: f64 = 60.0;

enum Caller {
    Owner(Actor),
    Agent { attempt: AttemptId, fence: i64 },
}

struct Headers {
    run: RunId,
    step: Option<StepId>,
    attempt: Option<AttemptId>,
    name: String,
    media_type: String,
    sha256: Option<[u8; 32]>,
}

fn text<'a>(headers: &'a HeaderMap, name: &str) -> Result<Option<&'a str>, Response> {
    match headers.get(name) {
        None => Ok(None),
        Some(value) => value
            .to_str()
            .map(Some)
            .map_err(|_| error(StatusCode::BAD_REQUEST, "invalid_header")),
    }
}

fn uuid_header<T: std::str::FromStr>(
    headers: &HeaderMap,
    name: &str,
) -> Result<Option<T>, Response> {
    match text(headers, name)? {
        None => Ok(None),
        Some(value) => value
            .parse()
            .map(Some)
            .map_err(|_| error(StatusCode::BAD_REQUEST, "invalid_header")),
    }
}

fn parse_headers(headers: &HeaderMap) -> Result<Headers, Response> {
    let missing = || error(StatusCode::BAD_REQUEST, "missing_header");
    if !headers.contains_key("x-olympus-run-id") || !headers.contains_key("x-olympus-artifact-name")
    {
        return Err(missing());
    }
    let run = uuid_header(headers, "x-olympus-run-id")?.ok_or_else(missing)?;
    let step = uuid_header(headers, "x-olympus-step-id")?;
    let attempt = uuid_header(headers, "x-olympus-attempt-id")?;
    let sha256 = match text(headers, "x-olympus-sha256")? {
        None => None,
        Some(value) => {
            let valid = value.len() == 64
                && value
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
            let bytes = hex::decode(value)
                .ok()
                .filter(|_| valid)
                .and_then(|v| <[u8; 32]>::try_from(v).ok())
                .ok_or_else(|| error(StatusCode::BAD_REQUEST, "invalid_header"))?;
            Some(bytes)
        }
    };
    let media_type = text(headers, "x-olympus-media-type")?
        .unwrap_or("application/octet-stream")
        .to_owned();
    let raw_name = text(headers, "x-olympus-artifact-name")?.ok_or_else(missing)?;
    // Header-format errors (400) win over name errors (422); the service validates the name.
    let name = percent_decode(raw_name).unwrap_or_default();
    Ok(Headers {
        run,
        step,
        attempt,
        name,
        media_type,
        sha256,
    })
}

fn rate_limited(retry: u64) -> Response {
    (
        StatusCode::TOO_MANY_REQUESTS,
        [(header::RETRY_AFTER, retry.to_string())],
        Json(json!({"error":{"code":"rate_limited","message":"rate_limited"}})),
    )
        .into_response()
}

pub async fn upload(
    State(state): State<AppState>,
    config: Option<Extension<AuthConfig>>,
    Path(project): Path<String>,
    principal: Option<Extension<Principal>>,
    request: Request,
) -> Response {
    let Ok(project) = project.parse::<ProjectId>() else {
        return error(StatusCode::NOT_FOUND, "project_not_found");
    };
    let headers = request.headers().clone();

    // Who is calling. Agent tokens are verified here: the machine route class skips the
    // session middleware.
    let bearer = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .filter(|v| v.starts_with("v1."));
    let caller = if let Some(token) = bearer {
        let Some(Extension(config)) = config.as_ref() else {
            return error(StatusCode::UNAUTHORIZED, "unauthenticated");
        };
        let attempt = token
            .split('.')
            .nth(1)
            .and_then(|v| v.parse::<AttemptId>().ok());
        let (Some(key), Some(attempt)) = (config.agent_token_key.as_deref(), attempt) else {
            return error(StatusCode::UNAUTHORIZED, "unauthenticated");
        };
        let Some(fence) =
            crate::auth::machine::agent_token::verify(key, token, attempt, state.clock.now())
        else {
            return error(StatusCode::UNAUTHORIZED, "unauthenticated");
        };
        Caller::Agent { attempt, fence }
    } else {
        match principal {
            Some(Extension(principal @ Principal::Human(_))) => {
                let owner =
                    matches!(&principal, Principal::Human(h) if h.role == MemberRole::Owner);
                if !owner || !principal.can_write_project(project) {
                    return error(StatusCode::FORBIDDEN, "forbidden");
                }
                Caller::Owner(principal.actor())
            }
            _ => return error(StatusCode::UNAUTHORIZED, "unauthenticated"),
        }
    };

    let parsed = match parse_headers(&headers) {
        Ok(parsed) => parsed,
        Err(response) => return response,
    };

    let meta = match caller {
        Caller::Owner(actor) => NewArtifact {
            project_id: project,
            run_id: parsed.run,
            step_id: parsed.step,
            attempt_id: parsed.attempt,
            name: parsed.name,
            media_type: parsed.media_type,
            created_by: actor,
        },
        Caller::Agent { attempt, fence } => {
            if let Some(Extension(config)) = config.as_ref()
                && let Err(retry) = config.rate_limits.consume(
                    &format!("artifact:{attempt}"),
                    RATE_PER_MINUTE,
                    RATE_BURST,
                )
            {
                return rate_limited(retry);
            }
            let row = sqlx::query(
                "SELECT a.project_id, a.run_id, a.step_id, s.fencing_token, s.status::text AS status \
                 FROM attempt a JOIN step s ON s.id = a.step_id AND s.project_id = a.project_id \
                 WHERE a.id = $1",
            )
            .bind(attempt.as_uuid())
            .fetch_optional(&state.pool)
            .await;
            let row = match row {
                Ok(Some(row)) => row,
                Ok(None) => return error(StatusCode::UNAUTHORIZED, "unauthenticated"),
                Err(err) => return internal("attempt lookup failed", &err),
            };
            let columns = (
                row.try_get::<uuid::Uuid, _>("project_id")
                    .map(ProjectId::from_uuid),
                row.try_get::<uuid::Uuid, _>("run_id").map(RunId::from_uuid),
                row.try_get::<uuid::Uuid, _>("step_id")
                    .map(StepId::from_uuid),
                row.try_get::<i64, _>("fencing_token"),
                row.try_get::<String, _>("status"),
            );
            let (Ok(row_project), Ok(row_run), Ok(row_step), Ok(row_fence), Ok(status)) = columns
            else {
                return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error");
            };
            if row_project != project
                || row_run != parsed.run
                || parsed.step.is_some_and(|s| s != row_step)
                || parsed.attempt.is_some_and(|a| a != attempt)
            {
                return error(StatusCode::FORBIDDEN, "forbidden");
            }
            if row_fence != fence || status != "claimed" {
                return error(StatusCode::CONFLICT, "stale_fence");
            }
            NewArtifact {
                project_id: project,
                run_id: row_run,
                step_id: Some(row_step),
                attempt_id: Some(attempt),
                name: parsed.name,
                media_type: parsed.media_type,
                created_by: Actor::Machine(format!("agent:{attempt}")),
            }
        }
    };

    let max_bytes = state.artifact_max_bytes;
    let declared = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    if declared.is_some_and(|length| length > max_bytes) {
        return error(StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large");
    }

    let body: ByteStream = Box::pin(
        request
            .into_body()
            .into_data_stream()
            .map(|chunk| chunk.map_err(std::io::Error::other)),
    );
    let limits = PutLimits {
        max_bytes,
        expected_sha256: parsed.sha256,
    };
    match service::upload(
        &state.pool,
        state.artifacts.as_ref(),
        state.clock.as_ref(),
        meta,
        body,
        limits,
    )
    .await
    {
        Ok(view) => (
            StatusCode::CREATED,
            Json(json!({ "artifact": view_json(&view) })),
        )
            .into_response(),
        Err(ArtifactError::InvalidName) => error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_name"),
        Err(ArtifactError::InvalidMediaType) => {
            error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_media_type")
        }
        Err(ArtifactError::RunNotFound) => error(StatusCode::NOT_FOUND, "run_not_found"),
        Err(ArtifactError::TooLarge) => error(StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large"),
        Err(ArtifactError::ChecksumMismatch) => {
            error(StatusCode::UNPROCESSABLE_ENTITY, "checksum_mismatch")
        }
        Err(err) => internal("artifact upload failed", &err),
    }
}
