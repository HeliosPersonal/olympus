use olympus_domain::storage::claims::ClaimConfigError;
use olympus_domain::workflow::settlement::InvalidStepResult;
use olympus_postgres::storage::claims::ClaimError;
use olympus_postgres::workflow::receipts::CommitError;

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
    let key: olympus_domain::artifacts::key::StorageKey = StorageKey::new(project, artifact);
    let canonical = "projects/00000000-0000-0000-0000-000000000001/artifacts/00000000-0000-0000-0000-000000000002";
    assert_eq!(key.as_str(), canonical);
    assert_eq!(StorageKey::parse(canonical).unwrap(), key);
    assert_eq!(
        olympus_domain::artifacts::key::StorageKey::parse(canonical).unwrap(),
        key
    );
    assert!(StorageKey::parse("projects/../artifacts/x").is_err());
    assert!(olympus_domain::artifacts::key::StorageKey::parse("projects/../artifacts/x").is_err());
}

#[test]
fn invalid_step_results_map_to_core() {
    for (error, payload) in [
        (
            InvalidStepResult::GateRequiresVerdict,
            "gate requires a gate verdict",
        ),
        (
            InvalidStepResult::VerdictRequiresGate,
            "gate verdict requires a gate node",
        ),
    ] {
        let mapped = CommitError::from(error);
        assert!(matches!(mapped, CommitError::InvalidResult(ref actual) if actual == payload));
    }
}
