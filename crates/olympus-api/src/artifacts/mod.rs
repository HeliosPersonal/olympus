//! HTTP routes for sealed artifacts (T8): streaming upload, download and the per-run list.

use async_trait::async_trait;
use axum::{
    Router,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use olympus_app::artifacts::{
    ArtifactView,
    store::{ArtifactStore, ByteStream, ObjectStream, PutLimits, StoreError, StoredObject},
};
use olympus_domain::artifacts::key::StorageKey;
use serde_json::json;

use crate::{app::AppState, error::ApiError};

mod read;
mod upload;

pub(crate) use read::send_artifact;

pub(crate) fn upload_router() -> Router<AppState> {
    Router::new().route(
        "/api/v1/projects/{project_id}/artifacts",
        post(upload::upload),
    )
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/projects/{project_id}/artifacts",
            post(upload::upload),
        )
        .route(
            "/api/v1/projects/{project_id}/artifacts/{artifact_id}",
            get(read::download),
        )
        .route(
            "/api/v1/projects/{project_id}/runs/{run_id}/artifacts",
            get(read::list),
        )
}

/// Store used by `AppState::new` until `with_artifacts` installs a real one. Every call fails.
pub struct UnconfiguredStore;

fn unconfigured() -> StoreError {
    StoreError::Io(std::io::Error::other("artifact store is not configured"))
}

#[async_trait]
impl ArtifactStore for UnconfiguredStore {
    async fn put(
        &self,
        _key: &StorageKey,
        _body: ByteStream,
        _limits: PutLimits,
    ) -> Result<StoredObject, StoreError> {
        Err(unconfigured())
    }
    async fn get(&self, _key: &StorageKey) -> Result<ObjectStream, StoreError> {
        Err(unconfigured())
    }
    async fn head(&self, _key: &StorageKey) -> Result<Option<StoredObject>, StoreError> {
        Err(unconfigured())
    }
    async fn delete(&self, _key: &StorageKey) -> Result<(), StoreError> {
        Err(unconfigured())
    }
}

pub(crate) fn internal(context: &str, err: &dyn std::fmt::Display) -> Response {
    tracing::error!(error = %err, "{context}");
    ApiError::internal().into_response()
}

pub(crate) fn view_json(view: &ArtifactView) -> serde_json::Value {
    json!({
        "id": view.id,
        "project_id": view.project_id,
        "run_id": view.run_id,
        "step_id": view.step_id,
        "attempt_id": view.attempt_id,
        "name": view.name,
        "media_type": view.media_type,
        "size_bytes": view.size_bytes,
        "sha256": view.sha256,
        "created_at": view.created_at,
    })
}

/// Decodes `%XX` escapes into UTF-8; `None` for a malformed escape or invalid UTF-8.
pub(crate) fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = input.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// RFC 5987 `attr-char` percent-encoding of a UTF-8 value.
pub(crate) fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'!' | b'#' | b'$' | b'&' | b'+' | b'-' | b'.' | b'^' | b'_' | b'`' | b'|' | b'~'
            )
        {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}
