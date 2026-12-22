use crate::{app::AppState, error::error};
use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use olympus_app::identity::{LoginAttempt, NewSession};
use sha2::{Digest, Sha256};

#[derive(serde::Deserialize)]
pub struct CallbackQuery {
    code: String,
    state: String,
}
pub async fn callback(
    State(state): State<AppState>,
    config: Option<axum::Extension<crate::auth::config::AuthConfig>>,
    axum::extract::Query(query): axum::extract::Query<CallbackQuery>,
    headers: HeaderMap,
) -> Response {
    let cookie_state = headers
        .get_all(axum::http::header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|part| part.trim().strip_prefix("olympus_login_state="))
        .collect::<Vec<_>>();
    if cookie_state.len() != 1 || cookie_state[0] != query.state {
        return reject_login(&state, "invalid_state").await;
    }
    let attempt = state
        .identity
        .consume_login(&query.state, state.clock.now())
        .await;
    let attempt = match attempt {
        Ok(Some(attempt)) => attempt,
        Ok(None) => return reject_login(&state, "invalid_state").await,
        Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    };
    let Some(config) = config else {
        return reject_login(&state, "invalid_token").await;
    };
    let (
        Some(issuer),
        Some(client_id),
        Some(secret),
        Some(token_url),
        Some(jwks_url),
        Some(origin),
    ) = (
        &config.oidc_issuer,
        &config.oidc_client_id,
        &config.oidc_client_secret,
        &config.oidc_token_url,
        &config.oidc_jwks_url,
        &config.public_origin,
    )
    else {
        return reject_login(&state, "invalid_token").await;
    };
    let LoginAttempt {
        nonce,
        code_verifier: verifier,
        return_to,
    } = attempt;
    let client = match reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(5))
        .build()
    {
        Ok(client) => client,
        Err(_) => return reject_login(&state, "invalid_token").await,
    };
    let redirect = format!("{origin}/api/v1/auth/callback");
    let response = client
        .post(token_url)
        .form(&[
            ("grant_type", "authorization_code"),
            ("code", query.code.as_str()),
            ("redirect_uri", redirect.as_str()),
            ("client_id", client_id.as_str()),
            ("client_secret", secret.as_str()),
            ("code_verifier", verifier.as_str()),
        ])
        .send()
        .await;
    let token: serde_json::Value = match response {
        Ok(response) => match response.error_for_status() {
            Ok(response) => match response.json().await {
                Ok(value) => value,
                Err(_) => return reject_login(&state, "invalid_token").await,
            },
            Err(_) => return reject_login(&state, "invalid_token").await,
        },
        Err(_) => return reject_login(&state, "invalid_token").await,
    };
    let Some(token) = token.get("id_token").and_then(|v| v.as_str()) else {
        return reject_login(&state, "invalid_token").await;
    };
    let header = match jsonwebtoken::decode_header(token) {
        Ok(header)
            if matches!(
                header.alg,
                jsonwebtoken::Algorithm::RS256 | jsonwebtoken::Algorithm::ES256
            ) =>
        {
            header
        }
        _ => return reject_login(&state, "invalid_token").await,
    };
    let Some(kid) = header.kid else {
        return reject_login(&state, "invalid_token").await;
    };
    let key = match crate::auth::jwks::key(jwks_url, &kid).await {
        Ok(key) => key,
        Err(_) => return reject_login(&state, "invalid_token").await,
    };
    let mut validation = jsonwebtoken::Validation::new(header.alg);
    validation.set_issuer(&[issuer]);
    validation.set_audience(&[client_id]);
    validation.leeway = 60;
    validation.validate_nbf = true;
    let claims: serde_json::Value =
        match jsonwebtoken::decode::<serde_json::Value>(token, &key, &validation) {
            Ok(data) => data.claims,
            Err(_) => return reject_login(&state, "invalid_token").await,
        };
    let (Some(subject), Some(token_nonce), Some(auth_time)) = (
        claims.get("sub").and_then(|v| v.as_str()),
        claims.get("nonce").and_then(|v| v.as_str()),
        claims.get("auth_time").and_then(|v| v.as_i64()),
    ) else {
        return reject_login(&state, "invalid_token").await;
    };
    if subject.is_empty() || token_nonce != nonce {
        return reject_login(&state, "invalid_token").await;
    }
    let Some(auth_time) = chrono::DateTime::from_timestamp(auth_time, 0) else {
        return reject_login(&state, "invalid_token").await;
    };
    if auth_time > state.clock.now() + chrono::Duration::seconds(60) {
        return reject_login(&state, "invalid_token").await;
    }
    let member = match state.identity.member_by_subject(issuer, subject).await {
        Ok(member) => member,
        Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    };
    if member.is_some_and(|member| !member.active) {
        return error(StatusCode::FORBIDDEN, "membership_revoked");
    }
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use rand::RngCore;
    let random = || {
        let mut bytes = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut bytes);
        URL_SAFE_NO_PAD.encode(bytes)
    };
    let cookie = random();
    let csrf = random();
    let hash = Sha256::digest(cookie.as_bytes()).to_vec();
    let now = state.clock.now();
    let member_id = member.map(|member| member.id);
    let session = NewSession {
        token_hash: hash,
        member_id,
        pending_issuer: member_id.is_none().then(|| issuer.to_owned()),
        pending_subject: member_id.is_none().then(|| subject.to_owned()),
        csrf_token: csrf,
        auth_time,
        created_at: now,
        expires_at: now + chrono::Duration::hours(12),
    };
    if state.identity.create_session(session).await.is_err() {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error");
    }
    let destination = if member_id.is_some() {
        return_to.as_str()
    } else {
        "/"
    };
    (StatusCode::FOUND,[(axum::http::header::LOCATION,destination.to_owned()),(axum::http::header::SET_COOKIE,format!("olympus_session={cookie}; HttpOnly; Secure; SameSite=Lax; Path=/; Max-Age=43200"))]).into_response()
}
async fn reject_login(state: &AppState, reason: &'static str) -> Response {
    if state
        .identity
        .record_login_rejected(reason, state.clock.now())
        .await
        .is_err()
    {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error");
    }
    error(StatusCode::BAD_REQUEST, reason)
}
