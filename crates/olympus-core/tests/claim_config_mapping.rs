use olympus_core::storage::claims::ClaimError;
use olympus_domain::storage::claims::ClaimConfigError;

#[test]
fn claim_config_errors_map_to_core() {
    for (error, payload) in [
        (
            ClaimConfigError::InvalidConfiguration,
            "invalid claim configuration",
        ),
        (
            ClaimConfigError::InvalidLookup("OLYMPUS_CLAIM_LEASE_MS"),
            "OLYMPUS_CLAIM_LEASE_MS",
        ),
    ] {
        let mapped = ClaimError::from(error);
        assert_eq!(
            mapped.to_string(),
            format!("invalid configuration: {payload}")
        );
        assert!(matches!(mapped, ClaimError::InvalidConfig(ref actual) if actual == payload));
    }
}

#[test]
fn storage_key_facade_reexport() {
    use olympus_domain::{
        artifacts::key::StorageKey,
        ids::{ArtifactId, ProjectId},
    };
    let project = ProjectId::from_uuid(uuid::Uuid::from_u128(1));
    let artifact = ArtifactId::from_uuid(uuid::Uuid::from_u128(2));
    let key: olympus_core::artifacts::key::StorageKey = StorageKey::new(project, artifact);
    let canonical = "projects/00000000-0000-0000-0000-000000000001/artifacts/00000000-0000-0000-0000-000000000002";
    assert_eq!(key.as_str(), canonical);
    assert_eq!(StorageKey::parse(canonical).unwrap(), key);
    assert_eq!(
        olympus_core::artifacts::key::StorageKey::parse(canonical).unwrap(),
        key
    );
    assert!(StorageKey::parse("projects/../artifacts/x").is_err());
    assert!(olympus_core::artifacts::key::StorageKey::parse("projects/../artifacts/x").is_err());
}
