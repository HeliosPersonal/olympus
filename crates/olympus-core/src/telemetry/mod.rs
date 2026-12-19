pub mod resource;
pub mod logfmt;

use tracing_subscriber::{EnvFilter, fmt};

use crate::VERSION;

/// Installs the global tracing subscriber. Logs go to stderr so stdout carries only the
/// `started` line. The filter comes from `RUST_LOG` (default `info`). `OLYMPUS_LOG_FORMAT`
/// selects `json` (default) or `text`.
pub fn init_tracing(service: &'static str) {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let builder = fmt().with_env_filter(filter).with_writer(std::io::stderr);
    let installed = match std::env::var("OLYMPUS_LOG_FORMAT").as_deref() {
        Ok("text") => builder.try_init(),
        _ => builder.json().try_init(),
    };
    if installed.is_ok() {
        tracing::info!(service, version = VERSION, "tracing initialised");
    }
}
