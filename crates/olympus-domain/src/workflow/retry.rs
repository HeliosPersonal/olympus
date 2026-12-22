use super::failure::FailureClass;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RetryDecision {
    Retry {
        delay_ms: i64,
    },
    Fail,
    Park {
        delay_ms: Option<i64>,
        reason: &'static str,
    },
}

/// Whether a run blocked for `reason` is parked: it resumes by itself or by its owner, so
/// steps that fail on it are retried or parked as on a running run.
pub fn is_park_reason(reason: Option<&str>) -> bool {
    matches!(reason, Some("quota_exhausted" | "auth_expired"))
}

/// The reason of a run that parks for `new` while already parked for `current`. An expired
/// login needs the owner, so it outlasts a quota park.
pub fn park_reason(current: Option<&str>, new: &'static str) -> &'static str {
    if current == Some("auth_expired") {
        "auth_expired"
    } else {
        new
    }
}

/// Whether a due retry timer may resume a run parked for `reason`.
pub fn resumes_on_timer(reason: Option<&str>) -> bool {
    reason == Some("quota_exhausted")
}

pub fn decide_retry(class: FailureClass, attempt_no: i32, max_attempts: i32) -> RetryDecision {
    match class {
        FailureClass::Transient if attempt_no < max_attempts => {
            let exponent = attempt_no.saturating_sub(1).clamp(0, 6) as u32;
            RetryDecision::Retry {
                delay_ms: (5_000_i64 * (1_i64 << exponent)).min(300_000),
            }
        }
        FailureClass::Transient | FailureClass::Permanent => RetryDecision::Fail,
        FailureClass::QuotaExhausted => RetryDecision::Park {
            delay_ms: Some(900_000),
            reason: "quota_exhausted",
        },
        FailureClass::AuthExpired => RetryDecision::Park {
            delay_ms: None,
            reason: "auth_expired",
        },
    }
}
