//! Whether a regressed release has a rollback to a proven previous digest.

/// Why no rollback is proposed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockedReason {
    UnknownCause,
    NoKnownGoodDigest,
    CompatibilityUnknown,
    IncompatibleMigration,
}

impl BlockedReason {
    pub fn code(self) -> &'static str {
        match self {
            Self::UnknownCause => "unknown_cause",
            Self::NoKnownGoodDigest => "no_known_good_digest",
            Self::CompatibilityUnknown => "compatibility_unknown",
            Self::IncompatibleMigration => "incompatible_migration",
        }
    }
}

/// What is known about the regressed release and the digest before it.
#[derive(Debug, Clone, Copy)]
pub struct RollbackFacts {
    /// The observation closed with a finding.
    pub cause_known: bool,
    /// The digest live before the regressed one is known.
    pub previous_digest: bool,
    /// The previous digest was observed healthy on the target.
    pub previous_seen_healthy: bool,
    /// The owner's `migrations_added` and `infisical_compatible`.
    pub statement: Option<(i32, bool)>,
}

/// The first failing check answers.
pub fn evaluate(facts: &RollbackFacts) -> Result<(), BlockedReason> {
    if !facts.cause_known {
        return Err(BlockedReason::UnknownCause);
    }
    if !facts.previous_digest {
        return Err(BlockedReason::NoKnownGoodDigest);
    }
    match facts.statement {
        None if facts.previous_seen_healthy => Err(BlockedReason::CompatibilityUnknown),
        None => Err(BlockedReason::NoKnownGoodDigest),
        Some((0, true)) => Ok(()),
        Some(_) => Err(BlockedReason::IncompatibleMigration),
    }
}
