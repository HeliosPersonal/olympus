//! Resource attributes shared by every signal (observability standard).

use std::collections::BTreeMap;

/// Default `service.namespace` for Olympus services.
pub const DEFAULT_NAMESPACE: &str = "olympus";

/// Builds the resource attributes. Precedence, lowest first: code defaults,
/// `OTEL_RESOURCE_ATTRIBUTES`, `OTEL_SERVICE_NAME` (for `service.name` only).
/// `deployment.environment.name` defaults to `local` when nothing sets it.
pub fn resource_attributes(
    service: &str,
    version: &str,
    lookup: &dyn Fn(&str) -> Option<String>,
) -> BTreeMap<String, String> {
    let mut attrs = BTreeMap::new();
    attrs.insert("service.name".to_owned(), service.to_owned());
    attrs.insert("service.namespace".to_owned(), DEFAULT_NAMESPACE.to_owned());
    attrs.insert("service.version".to_owned(), version.to_owned());
    if let Some(raw) = lookup("OTEL_RESOURCE_ATTRIBUTES") {
        for pair in raw.split(',') {
            if let Some((key, value)) = pair.split_once('=') {
                let (key, value) = (key.trim(), value.trim());
                if !key.is_empty() {
                    attrs.insert(key.to_owned(), value.to_owned());
                }
            }
        }
    }
    if let Some(name) = lookup("OTEL_SERVICE_NAME").filter(|name| !name.trim().is_empty()) {
        attrs.insert("service.name".to_owned(), name.trim().to_owned());
    }
    attrs
        .entry("deployment.environment.name".to_owned())
        .or_insert_with(|| "local".to_owned());
    attrs
}
