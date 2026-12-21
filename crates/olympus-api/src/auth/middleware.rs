use crate::{
    app::AppState,
    auth::{
        config::AuthConfig,
        principal::{HumanPrincipal, MemberRole, Principal},
    },
};
use axum::{
    Json,
    extract::{Request, State},
    http::{Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
};
use sha2::{Digest, Sha256};
use sqlx::Row;
use subtle::ConstantTimeEq;
fn error(status: StatusCode, code: &str) -> Response {
    (
        status,
        Json(serde_json::json!({"error":{"code":code,"message":code}})),
    )
        .into_response()
}
pub async fn resolve(
    State((state, config)): State<(AppState, AuthConfig)>,
    mut request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path();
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
                let valid:Result<bool,_>=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM session s JOIN member m ON m.id=s.member_id WHERE s.token_hash=$1 AND s.revoked_at IS NULL AND s.expires_at>$2 AND m.status='active')").bind(hash).bind(state.clock.now()).fetch_one(&state.pool).await;
                match valid {
                    Ok(true) => return error(StatusCode::FORBIDDEN, "machine_credential_required"),
                    Ok(false) => {}
                    Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
                }
            }
        }
        return next.run(request).await;
    }
    if path != "/api/v1/projects" && !path.starts_with("/api/v1/projects/") {
        return next.run(request).await;
    }
    request
        .extensions_mut()
        .remove::<olympus_core::domain::actor::Actor>();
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
    let result=sqlx::query("SELECT s.id,s.auth_time,s.csrf_token,m.id AS member_id,m.role::text AS role FROM session s LEFT JOIN member m ON m.id=s.member_id WHERE s.token_hash=$1 AND s.revoked_at IS NULL AND s.expires_at>$2 AND (m.status='active' OR s.member_id IS NULL)").bind(hash).bind(state.clock.now()).fetch_optional(&state.pool).await;
    let row = match result {
        Ok(Some(row)) => row,
        Ok(None) => return error(StatusCode::UNAUTHORIZED, "unauthenticated"),
        Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    };
    if row
        .try_get::<Option<uuid::Uuid>, _>("member_id")
        .ok()
        .flatten()
        .is_none()
    {
        return error(StatusCode::FORBIDDEN, "no_membership");
    }
    if request.method() != Method::GET && request.method() != Method::HEAD {
        let origin = config.public_origin.as_deref().is_some_and(|origin| {
            Some(origin)
                == request
                    .headers()
                    .get("origin")
                    .and_then(|v| v.to_str().ok())
        });
        let csrf: String = row.get("csrf_token");
        let valid = request
            .headers()
            .get("x-csrf-token")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| bool::from(csrf.as_bytes().ct_eq(v.as_bytes())));
        if !origin || !valid {
            return error(StatusCode::FORBIDDEN, "csrf_failed");
        }
    }
    let member_id = olympus_core::ids::MemberId::from_uuid(row.get("member_id"));
    let role: String = row.get("role");
    let role = if role == "owner" {
        MemberRole::Owner
    } else {
        MemberRole::Observer
    };
    let project_ids = if role == MemberRole::Observer {
        match sqlx::query_scalar(
            "SELECT project_id FROM project_grant WHERE member_id=$1 AND revoked_at IS NULL",
        )
        .bind(member_id.as_uuid())
        .fetch_all(&state.pool)
        .await
        {
            Ok(ids) => ids
                .into_iter()
                .map(olympus_core::ids::ProjectId::from_uuid)
                .collect(),
            Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
        }
    } else {
        vec![]
    };
    let principal = Principal::Human(HumanPrincipal {
        member_id,
        role,
        project_ids,
        session_id: row.get("id"),
        auth_time: row.get("auth_time"),
    });
    request.extensions_mut().insert(principal.actor());
    request.extensions_mut().insert(principal);
    next.run(request).await
}
