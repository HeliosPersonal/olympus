use super::receipts::FailureClass;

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
