//! The gateway's updates. The route verifies the owner-channel token itself.

use axum::{
    Extension, Json,
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use olympus_app::owner_channel::{InboundOutcome, UpdateHandler};
use olympus_domain::owner_channel::InboundUpdate;
use serde_json::json;

use crate::{
    app::AppState,
    auth::{config::AuthConfig, middleware::owner_channel_principal, principal::Principal},
    error::{ApiError, error, rate_limited},
};

const MAX_CHAT_TYPE_CHARS: usize = 20;
const MAX_TEXT_CHARS: usize = 4_096;

pub(super) async fn receive(
    State(state): State<AppState>,
    config: Option<Extension<AuthConfig>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some(Extension(config)) = config else {
        return error(StatusCode::UNAUTHORIZED, "invalid_token");
    };
    if config.owner_channel_key.is_none() {
        return error(
            StatusCode::SERVICE_UNAVAILABLE,
            "owner_channel_not_configured",
        );
    }
    let Some(machine) = owner_channel_principal(&config, &headers, state.clock.now()) else {
        return error(StatusCode::UNAUTHORIZED, "invalid_token");
    };
    let actor = Principal::Machine(machine).actor().as_history_string();
    if let Err(retry) = config.rate_limits.consume(&actor, 600.0, 60.0) {
        return rate_limited(retry);
    }
    let Some(update) = parse(&body) else {
        return error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request");
    };
    let handler = UpdateHandler {
        binding: state.telegram_binding,
        commands: state.commands,
    };
    let (outcome, replies) = match handler.handle_update(&update).await {
        Ok(InboundOutcome::Ignored) => ("ignored", Vec::new()),
        Ok(InboundOutcome::Handled(replies)) => ("handled", replies),
        Err(_) => return ApiError::internal().into_response(),
    };
    Json(json!({ "update_id": update.update_id, "outcome": outcome, "replies": replies }))
        .into_response()
}

fn parse(body: &[u8]) -> Option<InboundUpdate> {
    let update: InboundUpdate = serde_json::from_slice(body).ok()?;
    let too_long = update.chat_type.chars().count() > MAX_CHAT_TYPE_CHARS
        || update
            .text
            .as_ref()
            .is_some_and(|text| text.chars().count() > MAX_TEXT_CHARS);
    (!too_long).then_some(update)
}
