#[derive(Debug, Clone)]
pub struct DbSettings {
    pub url: String,
    pub pool_max: u32,
    pub pool_min: u32,
    pub acquire_timeout_ms: u64,
    pub idle_timeout_ms: u64,
    pub max_lifetime_ms: u64,
}
#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error("database URL missing")]
    MissingUrl,
    #[error("invalid database URL")]
    InvalidUrl,
    #[error("pool maximum out of range: {0}")]
    PoolMaxOutOfRange(u32),
    #[error("pool minimum {min} exceeds maximum {max}")]
    PoolMinAboveMax { min: u32, max: u32 },
    #[error("acquire timeout out of range: {0}")]
    AcquireTimeoutOutOfRange(u64),
    #[error("invalid {var}: {value}")]
    Invalid { var: &'static str, value: String },
}
fn read<T: std::str::FromStr>(
    get: &dyn Fn(&str) -> Option<String>,
    var: &'static str,
    default: T,
) -> Result<T, SettingsError> {
    match get(var) {
        None => Ok(default),
        Some(value) => value
            .parse()
            .map_err(|_| SettingsError::Invalid { var, value }),
    }
}

impl DbSettings {
    pub fn from_lookup(get: &dyn Fn(&str) -> Option<String>) -> Result<Self, SettingsError> {
        let url = get("OLYMPUS_DATABASE_URL")
            .filter(|s| !s.is_empty())
            .ok_or(SettingsError::MissingUrl)?;
        url.parse::<sqlx::postgres::PgConnectOptions>()
            .map_err(|_| SettingsError::InvalidUrl)?;
        let pool_max = read(get, "OLYMPUS_DB_POOL_MAX", 8)?;
        if !(1..=10).contains(&pool_max) {
            return Err(SettingsError::PoolMaxOutOfRange(pool_max));
        }
        let pool_min = read(get, "OLYMPUS_DB_POOL_MIN", 0)?;
        if pool_min > pool_max {
            return Err(SettingsError::PoolMinAboveMax {
                min: pool_min,
                max: pool_max,
            });
        }
        let acquire_timeout_ms = read(get, "OLYMPUS_DB_ACQUIRE_TIMEOUT_MS", 5000)?;
        if !(100..=60000).contains(&acquire_timeout_ms) {
            return Err(SettingsError::AcquireTimeoutOutOfRange(acquire_timeout_ms));
        }
        Ok(Self {
            url,
            pool_max,
            pool_min,
            acquire_timeout_ms,
            idle_timeout_ms: read(get, "OLYMPUS_DB_IDLE_TIMEOUT_MS", 300000)?,
            max_lifetime_ms: read(get, "OLYMPUS_DB_MAX_LIFETIME_MS", 1800000)?,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pool_settings_are_validated() {
        let lookup = |max: Option<&'static str>| {
            move |key: &str| match key {
                "OLYMPUS_DATABASE_URL" => Some("postgres://localhost/olympus".to_owned()),
                "OLYMPUS_DB_POOL_MAX" => max.map(str::to_owned),
                _ => None,
            }
        };
        assert_eq!(DbSettings::from_lookup(&lookup(None)).unwrap().pool_max, 8);
        for max in ["0", "11"] {
            assert!(matches!(
                DbSettings::from_lookup(&lookup(Some(max))),
                Err(SettingsError::PoolMaxOutOfRange(_))
            ));
        }
    }
}
