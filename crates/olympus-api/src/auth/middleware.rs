use crate::{
    app::AppState,
    auth::{
        config::AuthConfig,
        principal::{HumanPrincipal, MachinePrincipal, MemberRole, Principal},
    },
    error::error,
    owner_channel::is_gateway_path,
};
use axum::{
    extract::{Request, State},
    http::{HeaderMap, Method, StatusCode},
    middleware::Next,
    response::Response,
};
use chrono::{DateTime, Utc};
use olympus_domain::owner_channel::token::verify_owner_channel_token;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

/// The principal of a valid owner-channel bearer token.
pub(crate) fn owner_channel_principal(
    config: &AuthConfig,
    headers: &HeaderMap,
    now: DateTime<Utc>,
) -> Option<MachinePrincipal> {
    let key = config.owner_channel_key.as_deref()?;
    let token = headers
        .get("authorization")?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")?;
    verify_owner_channel_token(key, token, now).then_some(MachinePrincipal::OwnerChannel)
}
pub async fn resolve(
    State((state, config)): State<(AppState, AuthConfig)>,
    mut request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path();
    // The owner-channel credential opens only the routes that name it.
    if !is_gateway_path(path)
        && owner_channel_principal(&config, request.headers(), state.clock.now()).is_some()
    {
        return error(StatusCode::FORBIDDEN, "forbidden");
    }
    let machine = crate::routes::request_class(&request) == crate::routes::RouteClass::Machine;
    if machine {
        let credential = request.headers().contains_key("authorization")
            || request.headers().contains_key("x-hub-signature-256");
        if !credential {
            let cookie = request
                .headers()
                .get("cookie")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| {
                    v.split(';')
                        .filter_map(|s| s.trim().split_once('='))
                        .find(|(k, _)| *k == "olympus_session")
                        .map(|(_, v)| v)
                });
            if let Some(cookie) = cookie {
                let hash = Sha256::digest(cookie.as_bytes()).to_vec();
                match state.identity.session(&hash, state.clock.now()).await {
                    Ok(session) => {
                        if session.is_some_and(|s| s.member.is_some_and(|m| m.active)) {
                            return error(StatusCode::FORBIDDEN, "machine_credential_required");
                        }
                    }
                    Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
                }
            }
        }
        return next.run(request).await;
    }
    let human_tree = [
        "/api/v1/projects",
        "/api/v1/inbox",
        "/api/v1/integrations",
        "/api/v1/owner-channel/binding",
        "/api/v1/owner-channel/preferences",
        "/api/v1/owner-channel/pause",
        "/api/v1/owner-channel/resume",
    ]
    .iter()
    .any(|root| {
        path.strip_prefix(root)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    });
    if !human_tree {
        return next.run(request).await;
    }
    request
        .extensions_mut()
        .remove::<olympus_domain::domain::actor::Actor>();
    let value = request
        .headers()
        .get("cookie")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            v.split(';')
                .filter_map(|s| s.trim().split_once('='))
                .find(|(k, _)| *k == "olympus_session")
                .map(|(_, v)| v)
        });
    let Some(value) = value else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    let hash = Sha256::digest(value.as_bytes()).to_vec();
    let session = match state.identity.session(&hash, state.clock.now()).await {
        Ok(Some(session)) => session,
        Ok(None) => return error(StatusCode::UNAUTHORIZED, "unauthenticated"),
        Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    };
    let member = match session.member {
        Some(member) if member.active => member,
        Some(_) => return error(StatusCode::UNAUTHORIZED, "unauthenticated"),
        None => return error(StatusCode::FORBIDDEN, "no_membership"),
    };
    if request.method() != Method::GET && request.method() != Method::HEAD {
        let origin = config.public_origin.as_deref().is_some_and(|origin| {
            Some(origin)
                == request
                    .headers()
                    .get("origin")
                    .and_then(|v| v.to_str().ok())
        });
        let valid = request
            .headers()
            .get("x-csrf-token")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| bool::from(session.csrf_token.as_bytes().ct_eq(v.as_bytes())));
        if !origin || !valid {
            return error(StatusCode::FORBIDDEN, "csrf_failed");
        }
    }
    let project_ids = if member.role == MemberRole::Observer {
        match state.identity.project_grants(member.id).await {
            Ok(ids) => ids,
            Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
        }
    } else {
        vec![]
    };
    let principal = Principal::Human(HumanPrincipal {
        member_id: member.id,
        role: member.role,
        project_ids,
        session_id: session.id,
        auth_time: session.auth_time,
    });
    request.extensions_mut().insert(principal.actor());
    request.extensions_mut().insert(principal);
    next.run(request).await
}
