use std::net::SocketAddr;

const API_BIND_VAR: &str = "OLYMPUS_API_BIND";

const TICK_VAR: &str = "OLYMPUS_ORCH_TICK_MS";
const TICK_MIN: i64 = 50;
const TICK_MAX: i64 = 60000;

/// Errors raised while reading process configuration from the environment.
#[derive(thiserror::Error, Debug)]
pub enum ConfigError {
    #[error("{var} has invalid value '{value}': {reason}")]
    Invalid {
        var: &'static str,
        value: String,
        reason: String,
    },
    #[error("{var} must be between {min} and {max}, got {value}")]
    OutOfRange {
        var: &'static str,
        value: i64,
        min: i64,
        max: i64,
    },
}

/// Settings for the `olympus-api` process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiSettings {
    pub bind: SocketAddr,
    pub agent_bind: Option<SocketAddr>,
}

impl ApiSettings {
    /// Reads the settings through `lookup`, which returns `None` for unset variables.
    pub fn from_lookup(lookup: &dyn Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let raw = lookup(API_BIND_VAR).unwrap_or_else(|| {
            crate::runtime_settings::default_value(
                crate::runtime_settings::Binary::Api,
                API_BIND_VAR,
            )
            .expect("catalogued API bind default")
            .to_owned()
        });
        let bind = raw.parse().map_err(|_| ConfigError::Invalid {
            var: API_BIND_VAR,
            value: raw.clone(),
            reason: "expected an ip:port socket address".to_owned(),
        })?;
        let agent_bind = lookup("OLYMPUS_AGENT_API_BIND")
            .filter(|value| !value.is_empty())
            .map(|raw| {
                raw.parse().map_err(|_| ConfigError::Invalid {
                    var: "OLYMPUS_AGENT_API_BIND",
                    value: raw,
                    reason: "expected an ip:port socket address".to_owned(),
                })
            })
            .transpose()?;
        Ok(Self { bind, agent_bind })
    }
}

/// Settings for the `olympus-orchestrator` process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrchestratorSettings {
    pub tick_ms: u64,
}

impl OrchestratorSettings {
    /// Reads the settings through `lookup`, which returns `None` for unset variables.
    pub fn from_lookup(lookup: &dyn Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let Some(raw) = lookup(TICK_VAR) else {
            return Ok(Self {
                tick_ms: crate::runtime_settings::default_value(
                    crate::runtime_settings::Binary::Orchestrator,
                    TICK_VAR,
                )
                .expect("catalogued tick default")
                .parse()
                .expect("numeric tick default"),
            });
        };
        let value: i64 = raw.parse().map_err(|_| ConfigError::Invalid {
            var: TICK_VAR,
            value: raw.clone(),
            reason: "expected an integer number of milliseconds".to_owned(),
        })?;
        if !(TICK_MIN..=TICK_MAX).contains(&value) {
            return Err(ConfigError::OutOfRange {
                var: TICK_VAR,
                value,
                min: TICK_MIN,
                max: TICK_MAX,
            });
        }
        let tick_ms = u64::try_from(value).expect("range check guarantees a positive value");
        Ok(Self { tick_ms })
    }
}
