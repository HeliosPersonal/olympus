//! The gateway's updates. The route verifies the owner-channel token itself.

use axum::{
    Extension, Json,
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use olympus_app::owner_channel::{self, UpdateHandler};
use olympus_domain::owner_channel::InboundUpdate;

use crate::{
    app::AppState,
    auth::{config::AuthConfig, middleware::owner_channel_principal, principal::Principal},
    error::{ApiError, error, rate_limited},
};

const MAX_CHAT_TYPE_CHARS: usize = 20;
const MAX_TEXT_CHARS: usize = 4_096;

/// The refusal of a request without a valid owner-channel token or over its rate limit.
pub(super) fn authorize(
    state: &AppState,
    config: Option<Extension<AuthConfig>>,
    headers: &HeaderMap,
) -> Result<AuthConfig, Box<Response>> {
    let refuse = |status, code| Box::new(error(status, code));
    let Some(Extension(config)) = config else {
        return Err(refuse(StatusCode::UNAUTHORIZED, "invalid_token"));
    };
    if config.owner_channel_key.is_none() {
        return Err(refuse(
            StatusCode::SERVICE_UNAVAILABLE,
            "owner_channel_not_configured",
        ));
    }
    let Some(machine) = owner_channel_principal(&config, headers, state.clock.now()) else {
        return Err(refuse(StatusCode::UNAUTHORIZED, "invalid_token"));
    };
    let actor = Principal::Machine(machine).actor().as_history_string();
    if let Err(retry) = config.rate_limits.consume(&actor, 600.0, 60.0) {
        return Err(Box::new(rate_limited(retry)));
    }
    Ok(config)
}

pub(super) async fn receive(
    State(state): State<AppState>,
    config: Option<Extension<AuthConfig>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let config = match authorize(&state, config, &headers) {
        Ok(config) => config,
        Err(refusal) => return *refusal,
    };
    let Some(update) = parse(&body) else {
        return error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request");
    };
    let handler = UpdateHandler {
        binding: state.telegram_binding,
        commands: state.commands,
    };
    match owner_channel::receive(&handler, state.outbox.as_ref(), &update).await {
        Ok(mut result) => {
            let origin = config.public_origin.as_deref();
            result.replies = result
                .replies
                .into_iter()
                .map(|reply| match origin {
                    Some(origin) => reply.with_origin(origin),
                    None => reply.without_links(),
                })
                .collect();
            Json(result).into_response()
        }
        Err(_) => ApiError::internal().into_response(),
    }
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
