use olympus_core::{storage::claims::ClaimError, workflow::receipts::CommitError};
use olympus_domain::{storage::claims::ClaimConfigError, workflow::settlement::InvalidStepResult};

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
