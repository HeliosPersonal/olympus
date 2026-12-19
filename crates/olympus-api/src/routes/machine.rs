use crate::{app::AppState, auth::config::AuthConfig};
use axum::{
    Json,
    body::Bytes,
    extract::{ConnectInfo, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
fn error(status: StatusCode, code: &str) -> Response {
    (
        status,
        Json(serde_json::json!({"error":{"code":code,"message":code}})),
    )
        .into_response()
}
fn source_key(
    config: &AuthConfig,
    peer: Option<axum::Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: &HeaderMap,
) -> String {
    match peer.map(|p| p.0.0.ip()) {
        Some(ip)
            if config
                .trusted_proxy_cidrs
                .iter()
                .any(|net| net.contains(&ip)) =>
        {
            headers
                .get("cf-connecting-ip")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<std::net::IpAddr>().ok())
                .unwrap_or(ip)
                .to_string()
        }
        Some(ip) => ip.to_string(),
        None => "unknown".into(),
    }
}
fn source_limit(
    config: &AuthConfig,
    class: &str,
    peer: Option<axum::Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: &HeaderMap,
) -> Option<Response> {
    config
        .rate_limits
        .consume(
            &format!("{class}:{}", source_key(config, peer, headers)),
            120.0,
            100.0,
        )
        .err()
        .map(|retry| {
            (
                StatusCode::TOO_MANY_REQUESTS,
                [(axum::http::header::RETRY_AFTER, retry.to_string())],
                Json(serde_json::json!({"error":{"code":"rate_limited","message":"rate_limited"}})),
            )
                .into_response()
        })
}
pub async fn webhook(
    State(state): State<AppState>,
    config: Option<axum::Extension<AuthConfig>>,
    peer: Option<axum::Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some(config) = config else {
        return error(StatusCode::UNAUTHORIZED, "invalid_signature");
    };
    if config.production
        && !peer.as_ref().is_some_and(|peer| {
            let ip = peer.0.0.ip();
            config
                .trusted_proxy_cidrs
                .iter()
                .any(|net| net.contains(&ip))
        })
    {
        return error(StatusCode::FORBIDDEN, "untrusted_ingress");
    }
    let ip = peer.map(|p| p.0.0.ip());
    let source = match ip {
        Some(ip)
            if config
                .trusted_proxy_cidrs
                .iter()
                .any(|net| net.contains(&ip)) =>
        {
            headers
                .get("cf-connecting-ip")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<std::net::IpAddr>().ok())
                .unwrap_or(ip)
                .to_string()
        }
        Some(ip) => ip.to_string(),
        None => "unknown".into(),
    };
    if let Err(retry) = config
        .rate_limits
        .consume(&format!("webhook:{source}"), 120.0, 30.0)
    {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            [(axum::http::header::RETRY_AFTER, retry.to_string())],
            Json(serde_json::json!({"error":{"code":"rate_limited","message":"rate_limited"}})),
        )
            .into_response();
    }
    let Some(secret) = config.github_webhook_secret.as_deref() else {
        return error(StatusCode::UNAUTHORIZED, "invalid_signature");
    };
    let signature = headers
        .get("x-hub-signature-256")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("sha256="))
        .and_then(|v| hex::decode(v).ok());
    let Some(signature) = signature else {
        return error(StatusCode::UNAUTHORIZED, "invalid_signature");
    };
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret.as_bytes()) else {
        return error(StatusCode::UNAUTHORIZED, "invalid_signature");
    };
    mac.update(&body);
    if mac.verify_slice(&signature).is_err() {
        return error(StatusCode::UNAUTHORIZED, "invalid_signature");
    }
    let Some(delivery) = headers
        .get("x-github-delivery")
        .and_then(|v| v.to_str().ok())
        .filter(|v| !v.is_empty() && v.len() <= 200)
    else {
        return error(StatusCode::BAD_REQUEST, "invalid_delivery");
    };
    let Some(event) = headers
        .get("x-github-event")
        .and_then(|v| v.to_str().ok())
        .filter(|v| !v.is_empty() && v.len() <= 200)
    else {
        return error(StatusCode::BAD_REQUEST, "invalid_event");
    };
    let hash = Sha256::digest(&body).to_vec();
    let inserted=sqlx::query("INSERT INTO webhook_delivery(source,delivery_id,event,payload_sha256) VALUES ('github',$1,$2,$3) ON CONFLICT DO NOTHING").bind(delivery).bind(event).bind(hash).execute(&state.pool).await;
    match inserted {
        Ok(result) if result.rows_affected() == 1 => (
            StatusCode::ACCEPTED,
            Json(serde_json::json!({"status":"accepted"})),
        )
            .into_response(),
        Ok(_) => Json(serde_json::json!({"status":"duplicate"})).into_response(),
        Err(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    }
}

#[derive(serde::Deserialize)]
pub struct CiBody {
    run_id: olympus_core::ids::RunId,
    node_key: String,
    correlation_id: String,
    payload: serde_json::Value,
}
#[derive(serde::Deserialize)]
struct GithubClaims {
    repository: String,
    #[serde(rename = "ref")]
    git_ref: String,
    job_workflow_ref: String,
    environment: Option<String>,
}
pub async fn ci_results(
    State(state): State<AppState>,
    config: Option<axum::Extension<AuthConfig>>,
    peer: Option<axum::Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let Some(config) = config else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    if let Some(response) = source_limit(&config, "ci-source", peer, &headers) {
        return response;
    }
    let Some(token) = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
    else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    let (Some(audience), Some(url)) = (&config.github_audience, &config.github_jwks_url) else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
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
        _ => return error(StatusCode::UNAUTHORIZED, "unauthenticated"),
    };
    let Some(kid) = header.kid else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    let key = match crate::auth::jwks::key(url, &kid).await {
        Ok(key) => key,
        Err(_) => return error(StatusCode::UNAUTHORIZED, "unauthenticated"),
    };
    let mut validation = jsonwebtoken::Validation::new(header.alg);
    validation.set_issuer(&[&config.github_issuer]);
    validation.set_audience(&[audience]);
    validation.leeway = 60;
    validation.validate_nbf = true;
    let claims = match jsonwebtoken::decode::<GithubClaims>(token, &key, &validation) {
        Ok(data) => data.claims,
        Err(_) => return error(StatusCode::UNAUTHORIZED, "unauthenticated"),
    };
    let Some(pin) = config.github_pins.iter().find(|p| {
        p.repository == claims.repository
            && p.git_ref == claims.git_ref
            && p.workflow == claims.job_workflow_ref
            && p.environment == claims.environment
    }) else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    let key = format!(
        "ci:{}:{}:{}:{:?}",
        pin.repository, pin.git_ref, pin.workflow, pin.environment
    );
    if let Err(retry) = config.rate_limits.consume(&key, 30.0, 10.0) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            [(axum::http::header::RETRY_AFTER, retry.to_string())],
            Json(serde_json::json!({"error":{"code":"rate_limited","message":"rate_limited"}})),
        )
            .into_response();
    }
    let body: CiBody = match axum::body::to_bytes(request.into_body(), 65_536).await {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(body) => body,
            Err(_) => return error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request"),
        },
        Err(_) => return error(StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large"),
    };
    use olympus_core::workflow::signals::{
        NewSignal, SignalError, SignalKind, SignalOutcome, record_signal,
    };
    let signal = NewSignal {
        project_id: pin.project_id,
        run_id: body.run_id,
        node_key: body.node_key,
        iteration: None,
        correlation_id: body.correlation_id,
        kind: SignalKind::Callback,
        source: olympus_core::domain::actor::Actor::Machine(format!(
            "github-oidc:{}",
            pin.repository
        )),
        payload: body.payload,
    };
    match record_signal(&state.pool, state.clock.as_ref(), signal).await {
        Ok(SignalOutcome::Recorded { signal_id, .. }) => (
            StatusCode::ACCEPTED,
            Json(serde_json::json!({"signal_id":signal_id,"status":"accepted"})),
        )
            .into_response(),
        Ok(SignalOutcome::Duplicate { .. }) => {
            Json(serde_json::json!({"status":"duplicate"})).into_response()
        }
        Ok(SignalOutcome::AlreadySettled) => {
            Json(serde_json::json!({"status":"already_settled"})).into_response()
        }
        Err(SignalError::PayloadTooLarge) => {
            error(StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large")
        }
        Err(SignalError::Rejected(_)) => error(StatusCode::NOT_FOUND, "unknown_correlation"),
        Err(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    }
}

pub async fn heartbeat(
    State(state): State<AppState>,
    config: Option<axum::Extension<AuthConfig>>,
    peer: Option<axum::Extension<ConnectInfo<std::net::SocketAddr>>>,
    axum::extract::Path(attempt): axum::extract::Path<olympus_core::ids::AttemptId>,
    headers: HeaderMap,
) -> Response {
    let Some(config) = config else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    if let Some(response) = source_limit(&config, "attempt-source", peer, &headers) {
        return response;
    }
    let (Some(key), Some(token)) = (
        config.agent_token_key.as_deref(),
        headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer ")),
    ) else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    let Some(fencing_token) =
        crate::auth::machine::agent_token::verify(key, token, attempt, state.clock.now())
    else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    if let Err(retry) = config
        .rate_limits
        .consume(&format!("attempt:{attempt}"), 120.0, 20.0)
    {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            [(axum::http::header::RETRY_AFTER, retry.to_string())],
            Json(serde_json::json!({"error":{"code":"rate_limited","message":"rate_limited"}})),
        )
            .into_response();
    }
    let step: Result<Option<olympus_core::ids::StepId>, _> = sqlx::query_scalar(
        "SELECT step_id FROM attempt WHERE id=$1 AND fencing_token=$2 AND status='started'",
    )
    .bind(attempt)
    .bind(fencing_token)
    .fetch_optional(&state.pool)
    .await;
    let step = match step {
        Ok(Some(step)) => step,
        Ok(None) => return error(StatusCode::CONFLICT, "stale_fence"),
        Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    };
    let claim = olympus_core::storage::claims::ClaimRef {
        step_id: step,
        fencing_token,
    };
    match olympus_core::storage::claims::heartbeat(&state.pool,state.clock.as_ref(),&claim,&olympus_core::storage::claims::ClaimConfig::default()).await {Ok(outcome)=>Json(serde_json::json!({"lease_expires_at":outcome.lease_expires_at,"cancel_requested":outcome.cancel_requested})).into_response(),Err(olympus_core::storage::claims::ClaimError::Stale {..}|olympus_core::storage::claims::ClaimError::LeaseExpired)=>error(StatusCode::CONFLICT,"stale_fence"),Err(_)=>error(StatusCode::INTERNAL_SERVER_ERROR,"internal_error")}
}
