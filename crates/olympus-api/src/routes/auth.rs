use crate::app::AppState;
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use sha2::{Digest, Sha256};
use sqlx::Row;

fn token(headers: &HeaderMap) -> Option<Vec<u8>> {
    let cookie = headers.get("cookie")?.to_str().ok()?;
    let value = cookie
        .split(';')
        .filter_map(|s| s.trim().split_once('='))
        .find(|(k, _)| *k == "olympus_session")?
        .1;
    Some(Sha256::digest(value.as_bytes()).to_vec())
}
fn error(status: StatusCode, code: &str) -> Response {
    (
        status,
        Json(serde_json::json!({"error":{"code":code,"message":code}})),
    )
        .into_response()
}
pub async fn session(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let Some(hash) = token(&headers) else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    let row = sqlx::query("SELECT s.csrf_token, s.auth_time, s.expires_at, m.id::text AS member_id, m.display_name, m.role::text AS role FROM session s LEFT JOIN member m ON m.id=s.member_id WHERE s.token_hash=$1 AND s.revoked_at IS NULL AND s.expires_at>$2 AND (s.member_id IS NULL OR m.status='active')")
        .bind(hash).bind(state.clock.now()).fetch_optional(&state.pool).await;
    match row {
        Ok(Some(row)) => {
            let id: Option<String> = row.get("member_id");
            let csrf: String = row.get("csrf_token");
            if let Some(id) = id {
                let name: String = row.get("display_name");
                let role: String = row.get("role");
                let auth_time: chrono::DateTime<chrono::Utc> = row.get("auth_time");
                let expires_at: chrono::DateTime<chrono::Utc> = row.get("expires_at");
                Json(serde_json::json!({"state":"member","member":{"id":id,"display_name":name,"role":role},"csrf_token":csrf,"auth_time":auth_time,"expires_at":expires_at})).into_response()
            } else {
                Json(serde_json::json!({"state":"unclaimed","csrf_token":csrf})).into_response()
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
    let result: Result<Option<String>, _> = sqlx::query_scalar("SELECT csrf_token FROM session WHERE token_hash=$1 AND revoked_at IS NULL AND expires_at>$2")
        .bind(&hash).bind(state.clock.now()).fetch_optional(&state.pool).await;
    let csrf = match result {
        Ok(Some(csrf)) => csrf,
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
    let mut tx = match state.pool.begin().await {
        Ok(tx) => tx,
        Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    };
    let updated = sqlx::query("UPDATE session SET revoked_at=$2 WHERE token_hash=$1 AND revoked_at IS NULL AND expires_at>$2 RETURNING member_id")
        .bind(hash).bind(state.clock.now()).fetch_optional(&mut *tx).await;
    let row = match updated {
        Ok(Some(row)) => row,
        Ok(None) => return error(StatusCode::UNAUTHORIZED, "unauthenticated"),
        Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    };
    let member_id: Option<olympus_core::ids::MemberId> = row
        .get::<Option<uuid::Uuid>, _>("member_id")
        .map(olympus_core::ids::MemberId::from_uuid);
    let actor = match member_id {
        Some(id) => {
            let role: Result<String, _> =
                sqlx::query_scalar("SELECT role::text FROM member WHERE id=$1")
                    .bind(id.as_uuid())
                    .fetch_one(&mut *tx)
                    .await;
            match role {
                Ok(role) if role == "owner" => olympus_core::domain::actor::Actor::Owner(id),
                Ok(_) => olympus_core::domain::actor::Actor::Observer(id),
                Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
            }
        }
        None => olympus_core::domain::actor::Actor::System,
    };
    let audit = olympus_core::storage::audit::NewAudit {
        project_id: None,
        actor,
        event_name: "auth.session.revoked",
        payload: serde_json::json!({}),
        occurred_at: state.clock.now(),
    };
    if olympus_core::storage::audit::append(&mut tx, &audit)
        .await
        .is_err()
        || tx.commit().await.is_err()
    {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error");
    }
    StatusCode::NO_CONTENT.into_response()
}

pub async fn claim_owner(
    State(state): State<AppState>,
    config: Option<axum::Extension<crate::auth::config::AuthConfig>>,
    headers: HeaderMap,
) -> Response {
    use olympus_core::{
        domain::actor::Actor,
        ids::{MemberId, new_id},
        storage::audit::{NewAudit, append},
    };
    use subtle::ConstantTimeEq;
    let Some(hash) = token(&headers) else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    let mut tx = match state.pool.begin().await {
        Ok(tx) => tx,
        Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    };
    let row = match sqlx::query("SELECT pending_issuer, pending_subject, csrf_token FROM session WHERE token_hash=$1 AND member_id IS NULL AND revoked_at IS NULL AND expires_at>$2 FOR UPDATE") .bind(&hash).bind(state.clock.now()).fetch_optional(&mut *tx).await {
        Ok(Some(row)) => row, Ok(None) => return error(StatusCode::UNAUTHORIZED,"unauthenticated"), Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR,"internal_error")
    };
    let issuer: String = row.get("pending_issuer");
    let subject: String = row.get("pending_subject");
    let csrf: String = row.get("csrf_token");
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
    let id = new_id();
    let inserted = sqlx::query(
        "INSERT INTO member (id,issuer,subject,display_name,role) VALUES ($1,$2,$3,$4,'owner')",
    )
    .bind(id)
    .bind(&issuer)
    .bind(&subject)
    .bind("Owner")
    .execute(&mut *tx)
    .await;
    if let Err(err) = inserted {
        return if err
            .as_database_error()
            .is_some_and(|e| e.is_unique_violation())
        {
            error(StatusCode::CONFLICT, "owner_already_claimed")
        } else {
            error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error")
        };
    }
    if sqlx::query("UPDATE session SET member_id=$1 WHERE token_hash=$2")
        .bind(id)
        .bind(&hash)
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error");
    }
    let audit = NewAudit {
        project_id: None,
        actor: Actor::Owner(MemberId(id)),
        event_name: "auth.owner.claimed",
        payload: serde_json::json!({"member_id":id.to_string()}),
        occurred_at: state.clock.now(),
    };
    if append(&mut tx, &audit).await.is_err() || tx.commit().await.is_err() {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error");
    }
    (StatusCode::CREATED,Json(serde_json::json!({"member":{"id":id.to_string(),"display_name":"Owner","role":"owner"}}))).into_response()
}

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
    if sqlx::query("INSERT INTO login_attempt (state,nonce,code_verifier,return_to,reauth,created_at,expires_at) VALUES ($1,$2,$3,$4,$5,$6,$7)")
        .bind(&state_value).bind(&nonce).bind(verifier).bind(target).bind(reauth).bind(now).bind(now+chrono::Duration::seconds(600)).execute(&state.pool).await.is_err() { return error(StatusCode::INTERNAL_SERVER_ERROR,"internal_error"); }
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
    let attempt = sqlx::query("UPDATE login_attempt SET consumed_at=$2 WHERE state=$1 AND consumed_at IS NULL AND expires_at>$2 RETURNING nonce,code_verifier,return_to")
        .bind(&query.state).bind(state.clock.now()).fetch_optional(&state.pool).await;
    let attempt = match attempt {
        Ok(Some(row)) => row,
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
    let verifier: String = attempt.get("code_verifier");
    let nonce: String = attempt.get("nonce");
    let return_to: String = attempt.get("return_to");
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
    let member: Result<Option<(uuid::Uuid, String)>, _> =
        sqlx::query_as("SELECT id,status::text FROM member WHERE issuer=$1 AND subject=$2")
            .bind(issuer)
            .bind(subject)
            .fetch_optional(&state.pool)
            .await;
    let member = match member {
        Ok(member) => {
            member.map(|(id, status)| (olympus_core::ids::MemberId::from_uuid(id), status))
        }
        Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    };
    if member
        .as_ref()
        .is_some_and(|(_, status)| status != "active")
    {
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
    let id = olympus_core::ids::new_id();
    let now = state.clock.now();
    let mut tx = match state.pool.begin().await {
        Ok(tx) => tx,
        Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    };
    let member_id = member.map(|(id, _)| id);
    if sqlx::query("INSERT INTO session(id,token_hash,member_id,pending_issuer,pending_subject,csrf_token,auth_time,created_at,expires_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)").bind(id).bind(hash).bind(member_id.map(|id| id.as_uuid())).bind(if member_id.is_none(){Some(issuer)} else {None}).bind(if member_id.is_none(){Some(subject)} else {None}).bind(csrf).bind(auth_time).bind(now).bind(now+chrono::Duration::hours(12)).execute(&mut *tx).await.is_err() {return error(StatusCode::INTERNAL_SERVER_ERROR,"internal_error");}
    let audit = olympus_core::storage::audit::NewAudit {
        project_id: None,
        actor: olympus_core::domain::actor::Actor::System,
        event_name: "auth.session.created",
        payload: serde_json::json!({"session_id":id.to_string()}),
        occurred_at: now,
    };
    if olympus_core::storage::audit::append(&mut tx, &audit)
        .await
        .is_err()
        || tx.commit().await.is_err()
    {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error");
    }
    let destination = if member_id.is_some() {
        return_to.as_str()
    } else {
        "/"
    };
    (StatusCode::FOUND,[(axum::http::header::LOCATION,destination.to_owned()),(axum::http::header::SET_COOKIE,format!("olympus_session={cookie}; HttpOnly; Secure; SameSite=Lax; Path=/; Max-Age=43200"))]).into_response()
}
async fn reject_login(state: &AppState, reason: &str) -> Response {
    let audit = olympus_core::storage::audit::NewAudit {
        project_id: None,
        actor: olympus_core::domain::actor::Actor::System,
        event_name: "auth.login.rejected",
        payload: serde_json::json!({"reason":reason}),
        occurred_at: state.clock.now(),
    };
    let mut conn = match state.pool.acquire().await {
        Ok(conn) => conn,
        Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    };
    if olympus_core::storage::audit::append(&mut conn, &audit)
        .await
        .is_err()
    {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error");
    }
    error(StatusCode::BAD_REQUEST, reason)
}
