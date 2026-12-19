use crate::auth::{config::AuthConfig, jwks};
use axum::{
    Json,
    extract::{Request, State},
    http::StatusCode,
    middleware::Next,
    response::{IntoResponse, Response},
};
pub async fn verify(State(config): State<AuthConfig>, request: Request, next: Next) -> Response {
    let path = request.uri().path();
    let matched = request
        .extensions()
        .get::<axum::extract::MatchedPath>()
        .map(axum::extract::MatchedPath::as_str)
        .unwrap_or(path);
    if crate::routes::route_class(matched) == crate::routes::RouteClass::HumanOrAgentToken {
        let bearer = request
            .headers()
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("Bearer v1."));
        let cookie = request
            .headers()
            .get_all(axum::http::header::COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(';'))
            .any(|part| part.trim().starts_with("olympus_session="));
        if bearer && cookie {
            return (StatusCode::BAD_REQUEST, Json(serde_json::json!({"error":{"code":"ambiguous_credentials","message":"ambiguous_credentials"}}))).into_response();
        }
    }
    let machine = crate::routes::request_class(&request) == crate::routes::RouteClass::Machine;
    if !config.production || machine || !path.starts_with("/api/v1/") {
        return next.run(request).await;
    }
    let token = request
        .headers()
        .get("cf-access-jwt-assertion")
        .and_then(|v| v.to_str().ok());
    if let (Some(token), Some(issuer), Some(audience), Some(url)) = (
        token,
        config.cf_access_issuer.as_deref(),
        config.cf_access_aud.as_deref(),
        config.cf_access_jwks_url.as_deref(),
    ) && let Ok(header) = jsonwebtoken::decode_header(token)
        && matches!(
            header.alg,
            jsonwebtoken::Algorithm::RS256 | jsonwebtoken::Algorithm::ES256
        )
        && let Some(kid) = header.kid
        && let Ok(key) = jwks::key(url, &kid).await
    {
        let mut validation = jsonwebtoken::Validation::new(header.alg);
        validation.set_issuer(&[issuer]);
        validation.set_audience(&[audience]);
        validation.leeway = 60;
        validation.validate_nbf = true;
        if jsonwebtoken::decode::<serde_json::Value>(token, &key, &validation).is_ok() {
            return next.run(request).await;
        }
    }
    (StatusCode::UNAUTHORIZED,Json(serde_json::json!({"error":{"code":"access_token_required","message":"access_token_required"}}))).into_response()
}
