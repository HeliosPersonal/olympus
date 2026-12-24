//! The owner's Telegram binding in the portal. The session and CSRF checks are the middleware's.

use axum::{
    Extension, Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use olympus_app::owner_channel::BindingError;
use olympus_domain::owner_channel::{BindingId, RevokeSource, link_code, link_code_hash};
use rand::RngCore;
use serde_json::json;

use crate::{
    app::AppState,
    auth::{
        config::AuthConfig,
        principal::{HumanPrincipal, MemberRole, Principal},
    },
    error::{ApiError, error},
};

pub(super) fn owner(principal: Option<Extension<Principal>>) -> Result<HumanPrincipal, ApiError> {
    match principal {
        Some(Extension(Principal::Human(human))) if human.role == MemberRole::Owner => Ok(human),
        Some(_) => Err(ApiError::new(StatusCode::FORBIDDEN, "forbidden")),
        None => Err(ApiError::new(StatusCode::UNAUTHORIZED, "unauthenticated")),
    }
}

pub(super) async fn issue_code(
    State(state): State<AppState>,
    config: Option<Extension<AuthConfig>>,
    principal: Option<Extension<Principal>>,
) -> Response {
    let human = match owner(principal) {
        Ok(human) => human,
        Err(rejected) => return rejected.into_response(),
    };
    let mut bytes = [0_u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let code = link_code(bytes);
    let issued = state
        .telegram_binding
        .issue_code(human.member_id, link_code_hash(&code))
        .await;
    match issued {
        Ok(expires_at) => {
            let start_url = config
                .and_then(|Extension(config)| config.telegram_bot_username)
                .map(|bot| format!("https://t.me/{bot}?start={code}"));
            let body = json!({ "code": code, "expires_at": expires_at, "start_url": start_url });
            (StatusCode::CREATED, Json(body)).into_response()
        }
        Err(failure) => binding_error(&failure),
    }
}

pub(super) async fn read(
    State(state): State<AppState>,
    principal: Option<Extension<Principal>>,
) -> Response {
    if let Err(rejected) = owner(principal) {
        return rejected.into_response();
    }
    let binding = state.telegram_binding.current().await;
    let channel = state.telegram_binding.channel_state().await;
    match (binding, channel) {
        (Ok(binding), Ok(channel)) => {
            Json(json!({ "binding": binding, "channel": channel })).into_response()
        }
        _ => ApiError::internal().into_response(),
    }
}

pub(super) async fn confirm(
    State(state): State<AppState>,
    principal: Option<Extension<Principal>>,
    Path(id): Path<String>,
) -> Response {
    let human = match owner(principal) {
        Ok(human) => human,
        Err(rejected) => return rejected.into_response(),
    };
    let Ok(id) = id.parse().map(BindingId) else {
        return binding_error(&BindingError::NotFound);
    };
    match state.telegram_binding.confirm(human.member_id, id).await {
        Ok(binding) => Json(json!({ "binding": binding })).into_response(),
        Err(failure) => binding_error(&failure),
    }
}

pub(super) async fn revoke(
    State(state): State<AppState>,
    principal: Option<Extension<Principal>>,
    Path(id): Path<String>,
) -> Response {
    let human = match owner(principal) {
        Ok(human) => human,
        Err(rejected) => return rejected.into_response(),
    };
    let Ok(id) = id.parse().map(BindingId) else {
        return binding_error(&BindingError::NotFound);
    };
    let actor = Principal::Human(human).actor();
    match state
        .telegram_binding
        .revoke(&actor, id, RevokeSource::Portal)
        .await
    {
        Ok(binding) => Json(json!({ "binding": binding })).into_response(),
        Err(failure) => binding_error(&failure),
    }
}

fn binding_error(failure: &BindingError) -> Response {
    match failure {
        BindingError::NotFound => error(StatusCode::NOT_FOUND, "binding_not_found"),
        BindingError::NotPending => error(StatusCode::CONFLICT, "binding_not_pending"),
        BindingError::AlreadyRevoked => error(StatusCode::CONFLICT, "binding_already_revoked"),
        BindingError::Other(_) => ApiError::internal().into_response(),
    }
}
