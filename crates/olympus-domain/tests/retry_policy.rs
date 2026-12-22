use olympus_domain::workflow::failure::FailureClass;
use olympus_domain::workflow::retry::{RetryDecision, decide_retry};

#[test]
fn decide_retry_table() {
    for (attempt, expected) in [
        (1, 5_000),
        (2, 10_000),
        (3, 20_000),
        (4, 40_000),
        (7, 300_000),
    ] {
        assert!(
            matches!(decide_retry(FailureClass::Transient, attempt, 8), RetryDecision::Retry { delay_ms } if delay_ms == expected)
        );
    }
    assert!(matches!(
        decide_retry(FailureClass::Transient, 5, 5),
        RetryDecision::Fail
    ));
    assert!(matches!(
        decide_retry(FailureClass::Permanent, 1, 5),
        RetryDecision::Fail
    ));
    assert!(matches!(
        decide_retry(FailureClass::QuotaExhausted, 1, 5),
        RetryDecision::Park {
            delay_ms: Some(900_000),
            reason: "quota_exhausted"
        }
    ));
    assert!(matches!(
        decide_retry(FailureClass::AuthExpired, 1, 5),
        RetryDecision::Park {
            delay_ms: None,
            reason: "auth_expired"
        }
    ));
}
