use axum::{
    body::to_bytes,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use olympus_api::error::ApiError;
use serde_json::json;

/// Renders an error the way a handler returns it and reads the body back as text.
async fn render(error: ApiError) -> Result<(StatusCode, HeaderMap, String), String> {
    let response: Response = error.into_response();
    let (parts, body) = response.into_parts();
    let bytes = to_bytes(body, usize::MAX)
        .await
        .map_err(|err| err.to_string())?;
    let text = String::from_utf8(bytes.to_vec()).map_err(|err| err.to_string())?;
    Ok((parts.status, parts.headers, text))
}

fn assert_headers(headers: &HeaderMap, label: &str, retry_after: Option<&str>) {
    assert_eq!(
        headers
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok()),
        Some("application/json"),
        "{label}: content-type"
    );
    assert_eq!(
        headers
            .get(header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok()),
        retry_after,
        "{label}: retry-after"
    );
}

#[tokio::test]
async fn standard_error_bodies_are_unchanged() -> Result<(), String> {
    let cases = [
        (
            "ambiguous_credentials",
            ApiError::new(StatusCode::BAD_REQUEST, "ambiguous_credentials"),
            StatusCode::BAD_REQUEST,
            r#"{"error":{"code":"ambiguous_credentials","message":"ambiguous_credentials"}}"#,
        ),
        (
            "access_token_required",
            ApiError::new(StatusCode::UNAUTHORIZED, "access_token_required"),
            StatusCode::UNAUTHORIZED,
            r#"{"error":{"code":"access_token_required","message":"access_token_required"}}"#,
        ),
        (
            "payload_too_large",
            ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large"),
            StatusCode::PAYLOAD_TOO_LARGE,
            r#"{"error":{"code":"payload_too_large","message":"payload_too_large"}}"#,
        ),
        (
            "request_timeout",
            ApiError::new(StatusCode::REQUEST_TIMEOUT, "request_timeout"),
            StatusCode::REQUEST_TIMEOUT,
            r#"{"error":{"code":"request_timeout","message":"request_timeout"}}"#,
        ),
        (
            "stale_fence",
            ApiError::new(StatusCode::CONFLICT, "stale_fence"),
            StatusCode::CONFLICT,
            r#"{"error":{"code":"stale_fence","message":"stale_fence"}}"#,
        ),
        (
            "invalid_request without fields",
            ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request"),
            StatusCode::UNPROCESSABLE_ENTITY,
            r#"{"error":{"code":"invalid_request","message":"invalid_request"}}"#,
        ),
        (
            "misdirected_request with a custom message",
            ApiError::new(StatusCode::MISDIRECTED_REQUEST, "misdirected_request")
                .message("Host is not allowed"),
            StatusCode::MISDIRECTED_REQUEST,
            r#"{"error":{"code":"misdirected_request","message":"Host is not allowed"}}"#,
        ),
        (
            "task_not_found with a spaced message",
            ApiError::new(StatusCode::NOT_FOUND, "task_not_found").message("task not found"),
            StatusCode::NOT_FOUND,
            r#"{"error":{"code":"task_not_found","message":"task not found"}}"#,
        ),
        (
            "database_unavailable with a spaced message",
            ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "database_unavailable")
                .message("database unavailable"),
            StatusCode::SERVICE_UNAVAILABLE,
            r#"{"error":{"code":"database_unavailable","message":"database unavailable"}}"#,
        ),
        (
            "runs internal code",
            ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal").message("internal error"),
            StatusCode::INTERNAL_SERVER_ERROR,
            r#"{"error":{"code":"internal","message":"internal error"}}"#,
        ),
        (
            "internal helper",
            ApiError::internal(),
            StatusCode::INTERNAL_SERVER_ERROR,
            r#"{"error":{"code":"internal_error","message":"internal_error"}}"#,
        ),
    ];
    for (label, error, status, body) in cases {
        let (got_status, headers, got_body) = render(error).await?;
        assert_eq!(got_status, status, "{label}: status");
        assert_headers(&headers, label, None);
        assert_eq!(got_body, body, "{label}: body");
    }
    Ok(())
}

#[tokio::test]
async fn code_only_bodies_are_unchanged() -> Result<(), String> {
    let cases = [
        (
            "unauthenticated",
            ApiError::code_only(StatusCode::UNAUTHORIZED, "unauthenticated"),
            StatusCode::UNAUTHORIZED,
            r#"{"error":{"code":"unauthenticated"}}"#,
        ),
        (
            "forbidden",
            ApiError::code_only(StatusCode::FORBIDDEN, "forbidden"),
            StatusCode::FORBIDDEN,
            r#"{"error":{"code":"forbidden"}}"#,
        ),
    ];
    for (label, error, status, body) in cases {
        let (got_status, headers, got_body) = render(error).await?;
        assert_eq!(got_status, status, "{label}: status");
        assert_headers(&headers, label, None);
        assert_eq!(got_body, body, "{label}: body");
    }
    Ok(())
}

#[tokio::test]
async fn extended_error_bodies_are_unchanged() -> Result<(), String> {
    let cases = [
        (
            "invalid_request with fields",
            ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request")
                .message("invalid request")
                .with(
                    "fields",
                    json!([{"field": "project_id", "reason": "invalid UUID"}]),
                ),
            StatusCode::UNPROCESSABLE_ENTITY,
            r#"{"error":{"code":"invalid_request","fields":[{"field":"project_id","reason":"invalid UUID"}],"message":"invalid request"}}"#,
        ),
        (
            "stale_task_revision with current_revision",
            ApiError::new(StatusCode::CONFLICT, "stale_task_revision")
                .message("stale task revision")
                .with("current_revision", 7),
            StatusCode::CONFLICT,
            r#"{"error":{"code":"stale_task_revision","current_revision":7,"message":"stale task revision"}}"#,
        ),
        (
            "stale_workflow_revision with current_revision",
            ApiError::new(StatusCode::CONFLICT, "stale_workflow_revision")
                .message("stale workflow revision")
                .with("current_revision", 3),
            StatusCode::CONFLICT,
            r#"{"error":{"code":"stale_workflow_revision","current_revision":3,"message":"stale workflow revision"}}"#,
        ),
        (
            "reauth_required with reauth_url",
            ApiError::new(StatusCode::UNAUTHORIZED, "reauth_required")
                .with("reauth_url", "/api/v1/auth/login?reauth=1"),
            StatusCode::UNAUTHORIZED,
            r#"{"error":{"code":"reauth_required","message":"reauth_required","reauth_url":"/api/v1/auth/login?reauth=1"}}"#,
        ),
    ];
    for (label, error, status, body) in cases {
        let (got_status, headers, got_body) = render(error).await?;
        assert_eq!(got_status, status, "{label}: status");
        assert_headers(&headers, label, None);
        assert_eq!(got_body, body, "{label}: body");
    }
    Ok(())
}

#[tokio::test]
async fn rate_limited_sets_retry_after() -> Result<(), String> {
    for retry in [1_u64, 60] {
        let error = ApiError::new(StatusCode::TOO_MANY_REQUESTS, "rate_limited").retry_after(retry);
        let (status, headers, body) = render(error).await?;
        let label = format!("rate_limited after {retry}s");
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{label}: status");
        assert_headers(&headers, &label, Some(&retry.to_string()));
        assert_eq!(
            body, r#"{"error":{"code":"rate_limited","message":"rate_limited"}}"#,
            "{label}: body"
        );
    }
    Ok(())
}
