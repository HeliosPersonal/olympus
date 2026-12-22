use crate::{app::AppState, error::error};
use axum::{
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use olympus_app::identity::NewLoginAttempt;
use sha2::{Digest, Sha256};

#[derive(serde::Deserialize)]
pub struct LoginQuery {
    return_to: Option<String>,
    reauth: Option<String>,
}
pub async fn login(
    State(state): State<AppState>,
    config: Option<axum::Extension<crate::auth::config::AuthConfig>>,
    axum::extract::Query(query): axum::extract::Query<LoginQuery>,
) -> Response {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use rand::RngCore;
    let target = query.return_to.as_deref().unwrap_or("/");
    if !target.starts_with('/')
        || target.starts_with("//")
        || target.contains('\\')
        || target.chars().any(char::is_control)
    {
        return error(StatusCode::BAD_REQUEST, "invalid_return_to");
    }
    let Some(config) = config else {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error");
    };
    let (Some(origin), Some(client_id), Some(authorize)) = (
        &config.public_origin,
        &config.oidc_client_id,
        &config.oidc_authorize_url,
    ) else {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error");
    };
    let Ok(mut url) = url::Url::parse(authorize) else {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error");
    };
    let random = || {
        let mut bytes = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut bytes);
        URL_SAFE_NO_PAD.encode(bytes)
    };
    let state_value = random();
    let nonce = random();
    let verifier = random();
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let reauth = query.reauth.as_deref() == Some("1");
    let now = state.clock.now();
    let attempt = NewLoginAttempt {
        state: state_value.clone(),
        nonce: nonce.clone(),
        code_verifier: verifier,
        return_to: target.to_owned(),
        reauth,
        created_at: now,
        expires_at: now + chrono::Duration::seconds(600),
    };
    if state.identity.begin_login(attempt).await.is_err() {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error");
    }
    {
        let mut pairs = url.query_pairs_mut();
        pairs
            .append_pair("response_type", "code")
            .append_pair("client_id", client_id)
            .append_pair("redirect_uri", &format!("{origin}/api/v1/auth/callback"))
            .append_pair("scope", "openid")
            .append_pair("claims", r#"{"id_token":{"auth_time":{"essential":true}}}"#)
            .append_pair("state", &state_value)
            .append_pair("nonce", &nonce)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256");
        if reauth {
            pairs
                .append_pair("prompt", "login")
                .append_pair("max_age", "0");
        }
    }
    (
        StatusCode::FOUND,
        [(axum::http::header::LOCATION, url.to_string()), (axum::http::header::SET_COOKIE, format!("olympus_login_state={state_value}; HttpOnly; Secure; SameSite=Lax; Path=/api/v1/auth/callback; Max-Age=600"))],
    )
        .into_response()
}
