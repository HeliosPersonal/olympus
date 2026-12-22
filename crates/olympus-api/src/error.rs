//! The one error type of the API. Every error body is built here.

use axum::{
    Json,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde_json::{Map, Value, json};

/// An HTTP error rendered as `{"error":{"code",…}}`.
#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    code: &'static str,
    message: Option<String>,
    extra: Map<String, Value>,
    retry_after: Option<u64>,
}

impl ApiError {
    /// An error whose message equals its code.
    pub fn new(status: StatusCode, code: &'static str) -> Self {
        Self::code_only(status, code).message(code)
    }

    /// An error without a `message` key.
    pub fn code_only(status: StatusCode, code: &'static str) -> Self {
        Self {
            status,
            code,
            message: None,
            extra: Map::new(),
            retry_after: None,
        }
    }

    #[must_use]
    pub fn message(mut self, text: impl Into<String>) -> Self {
        self.message = Some(text.into());
        self
    }

    /// Adds a field inside `error`.
    #[must_use]
    pub fn with(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.extra.insert(key.to_owned(), value.into());
        self
    }

    /// Sets the `Retry-After` header.
    #[must_use]
    pub fn retry_after(mut self, seconds: u64) -> Self {
        self.retry_after = Some(seconds);
        self
    }

    /// 500 `internal_error`. It does not log.
    pub fn internal() -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "internal_error")
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut body = self.extra;
        body.insert("code".to_owned(), self.code.into());
        if let Some(message) = self.message {
            body.insert("message".to_owned(), message.into());
        }
        let mut response = (self.status, Json(json!({ "error": body }))).into_response();
        if let Some(seconds) = self.retry_after {
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(seconds));
        }
        response
    }
}

/// The response for an error whose message equals its code.
pub(crate) fn error(status: StatusCode, code: &'static str) -> Response {
    ApiError::new(status, code).into_response()
}

/// The 429 response of a rate limit.
pub(crate) fn rate_limited(seconds: u64) -> Response {
    ApiError::new(StatusCode::TOO_MANY_REQUESTS, "rate_limited")
        .retry_after(seconds)
        .into_response()
}
