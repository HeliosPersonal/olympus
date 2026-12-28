//! Unit tests for `ApiSettings::from_lookup` and `OrchestratorSettings::from_lookup` (T1).

use olympus_platform::config::ConfigError;
use olympus_platform::{config::ApiSettings, config::OrchestratorSettings};

/// Builds a lookup closure over a fixed set of environment pairs.
fn env_of(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let owned: Vec<(String, String)> = pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    move |key: &str| owned.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
}

#[test]
fn api_bind_defaults_to_localhost_8080() {
    let settings = ApiSettings::from_lookup(&env_of(&[])).expect("defaults are valid");
    assert_eq!(settings.bind, "127.0.0.1:8080".parse().unwrap());
}

#[test]
fn api_bind_is_read_from_olympus_api_bind() {
    let settings = ApiSettings::from_lookup(&env_of(&[("OLYMPUS_API_BIND", "127.0.0.1:0")]))
        .expect("valid bind");
    assert_eq!(settings.bind, "127.0.0.1:0".parse().unwrap());
}

#[test]
fn api_bind_rejects_an_unparsable_address() {
    let err = ApiSettings::from_lookup(&env_of(&[("OLYMPUS_API_BIND", "not-an-address")]))
        .expect_err("invalid bind must be an error");
    match err {
        ConfigError::Invalid { var, value, .. } => {
            assert_eq!(var, "OLYMPUS_API_BIND");
            assert_eq!(value, "not-an-address");
        }
        other => panic!("expected Invalid, got {other:?}"),
    }
}

#[test]
fn orchestrator_tick_defaults_to_1000_ms() {
    let settings = OrchestratorSettings::from_lookup(&env_of(&[])).expect("defaults are valid");
    assert_eq!(settings.tick_ms, 1000);
}

#[test]
fn orchestrator_tick_is_read_from_olympus_orch_tick_ms() {
    let settings = OrchestratorSettings::from_lookup(&env_of(&[("OLYMPUS_ORCH_TICK_MS", "250")]))
        .expect("250 is in range");
    assert_eq!(settings.tick_ms, 250);
}

#[test]
fn orchestrator_tick_accepts_both_range_bounds() {
    let low = OrchestratorSettings::from_lookup(&env_of(&[("OLYMPUS_ORCH_TICK_MS", "50")]))
        .expect("50 is the minimum");
    assert_eq!(low.tick_ms, 50);
    let high = OrchestratorSettings::from_lookup(&env_of(&[("OLYMPUS_ORCH_TICK_MS", "60000")]))
        .expect("60000 is the maximum");
    assert_eq!(high.tick_ms, 60000);
}

#[test]
fn orchestrator_tick_rejects_values_below_range() {
    let err = OrchestratorSettings::from_lookup(&env_of(&[("OLYMPUS_ORCH_TICK_MS", "49")]))
        .expect_err("49 is below the range");
    match err {
        ConfigError::OutOfRange {
            var,
            value,
            min,
            max,
        } => {
            assert_eq!(var, "OLYMPUS_ORCH_TICK_MS");
            assert_eq!((value, min, max), (49, 50, 60000));
        }
        other => panic!("expected OutOfRange, got {other:?}"),
    }
}

#[test]
fn orchestrator_tick_rejects_values_above_range() {
    let err = OrchestratorSettings::from_lookup(&env_of(&[("OLYMPUS_ORCH_TICK_MS", "60001")]))
        .expect_err("60001 is above the range");
    match err {
        ConfigError::OutOfRange {
            var,
            value,
            min,
            max,
        } => {
            assert_eq!(var, "OLYMPUS_ORCH_TICK_MS");
            assert_eq!((value, min, max), (60001, 50, 60000));
        }
        other => panic!("expected OutOfRange, got {other:?}"),
    }
}

#[test]
fn orchestrator_tick_rejects_non_numeric_values() {
    let err = OrchestratorSettings::from_lookup(&env_of(&[("OLYMPUS_ORCH_TICK_MS", "fast")]))
        .expect_err("non-numeric tick must be an error");
    match err {
        ConfigError::Invalid { var, value, .. } => {
            assert_eq!(var, "OLYMPUS_ORCH_TICK_MS");
            assert_eq!(value, "fast");
        }
        other => panic!("expected Invalid, got {other:?}"),
    }
}

#[test]
fn agent_bind_is_unset_by_default() {
    assert_eq!(
        ApiSettings::from_lookup(&env_of(&[])).unwrap().agent_bind,
        None
    );
    assert_eq!(
        ApiSettings::from_lookup(&env_of(&[("OLYMPUS_AGENT_API_BIND", "")]))
            .unwrap()
            .agent_bind,
        None
    );
}

#[test]
fn agent_bind_is_read_from_olympus_agent_api_bind() {
    let settings =
        ApiSettings::from_lookup(&env_of(&[("OLYMPUS_AGENT_API_BIND", "127.0.0.1:8081")])).unwrap();
    assert_eq!(settings.agent_bind, Some("127.0.0.1:8081".parse().unwrap()));
}

#[test]
fn agent_bind_rejects_an_unparsable_address() {
    let err =
        ApiSettings::from_lookup(&env_of(&[("OLYMPUS_AGENT_API_BIND", "invalid")])).unwrap_err();
    match err {
        ConfigError::Invalid { var, value, .. } => {
            assert_eq!(var, "OLYMPUS_AGENT_API_BIND");
            assert_eq!(value, "invalid");
        }
        other => panic!("expected Invalid, got {other:?}"),
    }
}
