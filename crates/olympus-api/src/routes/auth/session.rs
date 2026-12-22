use super::token;
use crate::{app::AppState, auth::principal::MemberRole, error::error};
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use olympus_app::identity::ClaimOwner;

pub async fn session(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let Some(hash) = token(&headers) else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    match state.identity.session(&hash, state.clock.now()).await {
        Ok(Some(session)) => {
            let csrf = session.csrf_token;
            match session.member {
                Some(member) if member.active => {
                    let id = member.id.to_string();
                    let name = member.display_name;
                    let role = match member.role {
                        MemberRole::Owner => "owner",
                        MemberRole::Observer => "observer",
                    };
                    let auth_time = session.auth_time;
                    let expires_at = session.expires_at;
                    Json(serde_json::json!({"state":"member","member":{"id":id,"display_name":name,"role":role},"csrf_token":csrf,"auth_time":auth_time,"expires_at":expires_at})).into_response()
                }
                Some(_) => error(StatusCode::UNAUTHORIZED, "unauthenticated"),
                None => {
                    Json(serde_json::json!({"state":"unclaimed","csrf_token":csrf})).into_response()
                }
            }
        }
        Ok(None) => error(StatusCode::UNAUTHORIZED, "unauthenticated"),
        Err(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    }
}

pub async fn logout(
    State(state): State<AppState>,
    config: Option<axum::Extension<crate::auth::config::AuthConfig>>,
    headers: HeaderMap,
) -> Response {
    use subtle::ConstantTimeEq;
    let Some(hash) = token(&headers) else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    let csrf = match state.identity.session(&hash, state.clock.now()).await {
        Ok(Some(session)) => session.csrf_token,
        Ok(None) => return error(StatusCode::UNAUTHORIZED, "unauthenticated"),
        Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    };
    let valid_origin = config
        .as_ref()
        .and_then(|c| c.public_origin.as_deref())
        .is_some_and(|origin| Some(origin) == headers.get("origin").and_then(|v| v.to_str().ok()));
    let valid_csrf = headers
        .get("x-csrf-token")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| bool::from(csrf.as_bytes().ct_eq(v.as_bytes())));
    if !valid_origin || !valid_csrf {
        return error(StatusCode::FORBIDDEN, "csrf_failed");
    }
    match state
        .identity
        .revoke_session(&hash, state.clock.now())
        .await
    {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => error(StatusCode::UNAUTHORIZED, "unauthenticated"),
        Err(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    }
}

pub async fn claim_owner(
    State(state): State<AppState>,
    config: Option<axum::Extension<crate::auth::config::AuthConfig>>,
    headers: HeaderMap,
) -> Response {
    use subtle::ConstantTimeEq;
    let Some(hash) = token(&headers) else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    let session = match state.identity.session(&hash, state.clock.now()).await {
        Ok(Some(session)) if session.member.is_none() => session,
        Ok(_) => return error(StatusCode::UNAUTHORIZED, "unauthenticated"),
        Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    };
    let Some(subject) = session.pending_subject else {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error");
    };
    let csrf = session.csrf_token;
    let valid_origin = config
        .as_ref()
        .and_then(|c| c.public_origin.as_deref())
        .is_some_and(|origin| Some(origin) == headers.get("origin").and_then(|v| v.to_str().ok()));
    let valid_csrf = headers
        .get("x-csrf-token")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| bool::from(csrf.as_bytes().ct_eq(v.as_bytes())));
    if !valid_origin || !valid_csrf {
        return error(StatusCode::FORBIDDEN, "csrf_failed");
    }
    if config
        .as_ref()
        .and_then(|c| c.owner_claim_subject.as_deref())
        .is_some_and(|allowed| allowed != subject)
    {
        return error(StatusCode::FORBIDDEN, "claim_not_allowed");
    }
    match state.identity.claim_owner(&hash, state.clock.now()).await {
        Ok(ClaimOwner::Claimed(id)) => (StatusCode::CREATED,Json(serde_json::json!({"member":{"id":id.to_string(),"display_name":"Owner","role":"owner"}}))).into_response(),
        Ok(ClaimOwner::NoPendingSession) => error(StatusCode::UNAUTHORIZED, "unauthenticated"),
        Ok(ClaimOwner::AlreadyClaimed) => error(StatusCode::CONFLICT, "owner_already_claimed"),
        Err(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    }
}
