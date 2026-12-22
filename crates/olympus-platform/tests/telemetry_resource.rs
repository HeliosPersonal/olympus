//! Resource attribute rules of the observability standard.

use std::collections::HashMap;

use olympus_platform::telemetry::resource::resource_attributes;

fn attrs(env: &[(&str, &str)]) -> std::collections::BTreeMap<String, String> {
    let env: HashMap<String, String> = env
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    resource_attributes("olympus-api", "1.2.3", &|key| env.get(key).cloned())
}

#[test]
fn defaults_follow_the_standard() {
    let a = attrs(&[]);
    assert_eq!(a["service.name"], "olympus-api");
    assert_eq!(a["service.namespace"], "olympus");
    assert_eq!(a["service.version"], "1.2.3");
    assert_eq!(a["deployment.environment.name"], "local");
}

#[test]
fn resource_attributes_env_overrides_defaults() {
    let a = attrs(&[(
        "OTEL_RESOURCE_ATTRIBUTES",
        "deployment.environment.name=production, service.namespace=constant-learning ,olympus.scope=platform",
    )]);
    assert_eq!(a["deployment.environment.name"], "production");
    assert_eq!(a["service.namespace"], "constant-learning");
    assert_eq!(a["olympus.scope"], "platform");
}

#[test]
fn service_name_env_wins_over_resource_attributes() {
    let a = attrs(&[
        ("OTEL_RESOURCE_ATTRIBUTES", "service.name=from-attrs"),
        ("OTEL_SERVICE_NAME", "from-env"),
    ]);
    assert_eq!(a["service.name"], "from-env");
}

#[test]
fn malformed_pairs_and_blank_service_name_are_ignored() {
    let a = attrs(&[
        ("OTEL_RESOURCE_ATTRIBUTES", "novalue,=empty,k=v"),
        ("OTEL_SERVICE_NAME", "  "),
    ]);
    assert_eq!(a["service.name"], "olympus-api");
    assert_eq!(a["k"], "v");
    assert!(!a.contains_key("novalue"));
}
