use crate::domain::status::NodeKind;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ClaimConfigError {
    #[error("invalid claim configuration")]
    InvalidConfiguration,
    #[error("invalid lookup: {0}")]
    InvalidLookup(&'static str),
}
#[derive(Debug, Clone)]
pub struct ClaimConfig {
    pub lease_ms: i64,
    pub heartbeat_ms: i64,
    pub reclaim_batch: i64,
    pub kinds: Vec<NodeKind>,
    /// Semantics versions whose runs this worker may claim.
    pub supported_semantics: Vec<i32>,
}
impl Default for ClaimConfig {
    fn default() -> Self {
        Self {
            lease_ms: 30_000,
            heartbeat_ms: 10_000,
            reclaim_batch: 50,
            kinds: vec![
                NodeKind::Agent,
                NodeKind::Llm,
                NodeKind::Gate,
                NodeKind::Human,
                NodeKind::Wait,
                NodeKind::Join,
                NodeKind::Operation,
            ],
            supported_semantics: vec![1],
        }
    }
}
impl ClaimConfig {
    pub fn validate(&self) -> Result<(), ClaimConfigError> {
        if !(5_000..=600_000).contains(&self.lease_ms)
            || self.heartbeat_ms <= 0
            || self.heartbeat_ms > self.lease_ms / 3
            || !(1..=500).contains(&self.reclaim_batch)
            || self.kinds.is_empty()
            || self.supported_semantics.is_empty()
        {
            return Err(ClaimConfigError::InvalidConfiguration);
        }
        Ok(())
    }
    pub fn from_lookup(get: &dyn Fn(&str) -> Option<String>) -> Result<Self, ClaimConfigError> {
        let mut cfg = Self::default();
        for (key, value) in [
            ("OLYMPUS_CLAIM_LEASE_MS", &mut cfg.lease_ms),
            ("OLYMPUS_CLAIM_HEARTBEAT_MS", &mut cfg.heartbeat_ms),
        ] {
            if let Some(raw) = get(key) {
                *value = raw
                    .parse()
                    .map_err(|_| ClaimConfigError::InvalidLookup(key))?;
            }
        }
        cfg.validate()?;
        Ok(cfg)
    }
}

#[derive(Debug, Clone)]
pub struct ClaimRef {
    pub step_id: crate::ids::StepId,
    pub fencing_token: i64,
}
