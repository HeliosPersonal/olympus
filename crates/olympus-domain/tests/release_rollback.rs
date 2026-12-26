//! constant-learning-poc T9, AC-09: when a regressed release has a rollback.

use olympus_domain::release::rollback::{BlockedReason, RollbackFacts, evaluate};

/// A compatible statement: no migration added after the previous digest.
const COMPATIBLE: Option<(i32, bool)> = Some((0, true));

fn facts(
    cause_known: bool,
    previous_digest: bool,
    previous_seen_healthy: bool,
    statement: Option<(i32, bool)>,
) -> RollbackFacts {
    RollbackFacts {
        cause_known,
        previous_digest,
        previous_seen_healthy,
        statement,
    }
}

#[test]
fn evaluate_returns_the_first_blocking_reason() {
    use BlockedReason::{
        CompatibilityUnknown, IncompatibleMigration, NoKnownGoodDigest, UnknownCause,
    };
    let cases = [
        (facts(false, false, false, None), Err(UnknownCause)),
        (facts(false, true, true, COMPATIBLE), Err(UnknownCause)),
        (facts(true, false, false, None), Err(NoKnownGoodDigest)),
        (facts(true, false, true, COMPATIBLE), Err(NoKnownGoodDigest)),
        (facts(true, true, true, None), Err(CompatibilityUnknown)),
        (facts(true, true, false, None), Err(NoKnownGoodDigest)),
        (
            facts(true, true, true, Some((1, true))),
            Err(IncompatibleMigration),
        ),
        (
            facts(true, true, true, Some((0, false))),
            Err(IncompatibleMigration),
        ),
        (
            facts(true, true, false, Some((2, false))),
            Err(IncompatibleMigration),
        ),
        (facts(true, true, true, COMPATIBLE), Ok(())),
        // The statement is the evidence: no healthy observation is needed with it.
        (facts(true, true, false, COMPATIBLE), Ok(())),
    ];
    for (given, expected) in cases {
        assert_eq!(
            evaluate(&given),
            expected,
            "cause {}, previous {}, healthy {}, statement {:?}",
            given.cause_known,
            given.previous_digest,
            given.previous_seen_healthy,
            given.statement
        );
    }
    let codes = [
        (UnknownCause, "unknown_cause"),
        (NoKnownGoodDigest, "no_known_good_digest"),
        (CompatibilityUnknown, "compatibility_unknown"),
        (IncompatibleMigration, "incompatible_migration"),
    ];
    for (reason, code) in codes {
        assert_eq!(reason.code(), code);
    }
}
