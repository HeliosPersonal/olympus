use crate::domain::status::RunStatus;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SemanticsVersion(pub i32);
pub const CURRENT: SemanticsVersion = SemanticsVersion(1);
pub const SUPPORTED: &[SemanticsVersion] = &[SemanticsVersion(1)];

/// The versions one build pins for new runs and can continue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticsPolicy {
    pub current: SemanticsVersion,
    pub supported: Vec<SemanticsVersion>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SemanticsError {
    #[error("current semantics version is not supported")]
    CurrentNotSupported,
}

impl SemanticsPolicy {
    pub fn release() -> Self {
        Self {
            current: CURRENT,
            supported: SUPPORTED.to_vec(),
        }
    }

    pub fn supports(&self, version: i32) -> bool {
        self.supported.contains(&SemanticsVersion(version))
    }

    pub fn validate(&self) -> Result<(), SemanticsError> {
        if self.supports(self.current.0) {
            Ok(())
        } else {
            Err(SemanticsError::CurrentNotSupported)
        }
    }
}

/// `status_reason` of a run held because no live worker supports its version.
pub const UNSUPPORTED_SEMANTICS_REASON: &str = "unsupported_semantics_version";
/// How long after its last heartbeat a worker instance still counts as live.
pub const INSTANCE_LIVE_WINDOW_MS: i64 = 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldAction {
    Hold,
    Resume,
}

/// Decides whether a run must be held or resumed, given the versions of the live workers.
/// A claimed step blocks the hold: the claim of a dead worker is reclaimed only while the
/// run is running.
pub fn hold_action(
    status: RunStatus,
    status_reason: Option<&str>,
    version: i32,
    live: &[i32],
    has_claimed_step: bool,
) -> Option<HoldAction> {
    let supported = live.contains(&version);
    match status {
        RunStatus::Running if !supported && !has_claimed_step => Some(HoldAction::Hold),
        RunStatus::Blocked if supported && status_reason == Some(UNSUPPORTED_SEMANTICS_REASON) => {
            Some(HoldAction::Resume)
        }
        _ => None,
    }
}
