#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pool_settings_are_validated() {
        let lookup = |max: Option<&str>| {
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
