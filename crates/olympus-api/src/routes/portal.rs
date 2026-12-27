//! The built portal, served from the image's read-only asset directory.
use crate::app::AppState;
use axum::{
    extract::State,
    http::{Method, StatusCode, Uri, header},
    response::{IntoResponse, Response},
};
use std::path::{Component, Path};

pub(super) async fn serve(State(state): State<AppState>, method: Method, uri: Uri) -> Response {
    let path = uri.path();
    // An unknown path answers 404 to every other method, not 405: the fallback adds no route.
    if !matches!(method, Method::GET | Method::HEAD)
        || path == "/api"
        || path.starts_with("/api/")
        || path.contains('%')
        || path.contains('\\')
    {
        return StatusCode::NOT_FOUND.into_response();
    }
    let relative = Path::new(path.trim_start_matches('/'));
    if relative
        .components()
        .any(|part| !matches!(part, Component::Normal(_)))
    {
        return StatusCode::NOT_FOUND.into_response();
    }
    let root = match tokio::fs::canonicalize(&state.portal_root).await {
        Ok(root) => root,
        Err(_) => return StatusCode::NOT_FOUND.into_response(),
    };
    let requested = root.join(relative);
    let requested = match tokio::fs::canonicalize(&requested).await {
        Ok(file) if file.starts_with(&root) && file.is_file() => file,
        _ if relative.extension().is_none() => root.join("index.html"),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    // Resolve the fallback as well: neither assets nor index may escape through a symlink.
    let file = match tokio::fs::canonicalize(requested).await {
        Ok(file) if file.starts_with(&root) && file.is_file() => file,
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    let mime = match file.extension().and_then(|ext| ext.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json" | "map") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    };
    match tokio::fs::read(file).await {
        Ok(bytes) => ([(header::CONTENT_TYPE, mime)], bytes).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}
