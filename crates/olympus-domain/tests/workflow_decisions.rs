use olympus_domain::workflow::request_key::{RequestKey, RequestKeyError};

#[test]
fn request_key_boundaries() {
    for value in ["a", "A0._:-", &"a".repeat(128)] {
        let _: Result<RequestKey, RequestKeyError> = RequestKey::try_from(value);
        assert!(RequestKey::try_from(value).is_ok());
        assert!(RequestKey::try_from(value.to_owned()).is_ok());
    }
    for value in ["", "a b", "é", &"a".repeat(129)] {
        assert!(RequestKey::try_from(value).is_err());
        assert!(RequestKey::try_from(value.to_owned()).is_err());
        assert!(matches!(
            RequestKey::try_from(value),
            Err(RequestKeyError::Invalid)
        ));
        assert!(matches!(
            RequestKey::try_from(value.to_owned()),
            Err(RequestKeyError::Invalid)
        ));
    }
}

use olympus_domain::{
    artifacts::{
        key::StorageKey,
        validation::{ArtifactValidationError, validate_media_type, validate_name},
    },
    domain::status::NodeKind,
    storage::claims::{ClaimConfig, ClaimConfigError},
};

#[test]
fn storage_key_canonical_parsing() {
    let good = "projects/12345678-1234-1234-1234-123456789abc/artifacts/abcdefab-cdef-abcd-efab-cdefabcdefab";
    assert_eq!(StorageKey::parse(good).unwrap().as_str(), good);
    for bad in [
        "",
        "projects/../artifacts/x",
        "projects/./artifacts/x",
        "projects/12345678-1234-1234-1234-123456789ABC/artifacts/abcdefab-cdef-abcd-efab-cdefabcdefab",
        "projects/12345678-1234-1234-1234-123456789abc/artifacts/abcdefab-cdef-abcd-efab-cdefabcdefab/extra",
    ] {
        assert!(StorageKey::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn artifact_name_boundaries() {
    for name in ["a", ".hidden", &"é".repeat(255)] {
        assert!(validate_name(name).is_ok());
    }
    for name in ["", ".", "..", "a/b", "a\\b", "a\0b", &"é".repeat(256)] {
        assert!(
            matches!(
                validate_name(name),
                Err(ArtifactValidationError::InvalidName)
            ),
            "{name:?}"
        );
    }
}
#[test]
fn artifact_media_type_grammar() {
    for value in ["a/b", "application/vnd.example+json", "x-1/y.2"] {
        assert!(validate_media_type(value).is_ok());
    }
    for value in [
        "",
        "a",
        "/b",
        "a/",
        "a/b/c",
        "A/b",
        "a/B",
        "a_b/c",
        "a/b; charset=x",
        "é/b",
    ] {
        assert!(
            matches!(
                validate_media_type(value),
                Err(ArtifactValidationError::InvalidMediaType)
            ),
            "{value}"
        );
    }
}

#[test]
fn claim_config_boundaries() {
    let d = ClaimConfig::default();
    assert_eq!(
        (d.lease_ms, d.heartbeat_ms, d.reclaim_batch),
        (30_000, 10_000, 50)
    );
    assert_eq!(
        d.kinds,
        vec![
            NodeKind::Agent,
            NodeKind::Llm,
            NodeKind::Gate,
            NodeKind::Human,
            NodeKind::Wait,
            NodeKind::Join,
            NodeKind::Operation
        ]
    );
    assert!(d.validate().is_ok());
    for (lease, heartbeat, batch, kinds, valid) in [
        (4_999, 1, 50, true, false),
        (5_000, 1, 50, true, true),
        (600_000, 1, 50, true, true),
        (600_001, 1, 50, true, false),
        (30_000, 0, 50, true, false),
        (30_000, 1, 50, true, true),
        (30_000, 10_000, 50, true, true),
        (30_000, 10_001, 50, true, false),
        (30_000, 1, 0, true, false),
        (30_000, 1, 1, true, true),
        (30_000, 1, 500, true, true),
        (30_000, 1, 501, true, false),
        (30_000, 1, 50, false, false),
    ] {
        let cfg = ClaimConfig {
            lease_ms: lease,
            heartbeat_ms: heartbeat,
            reclaim_batch: batch,
            kinds: if kinds { vec![NodeKind::Agent] } else { vec![] },
        };
        if valid {
            assert!(cfg.validate().is_ok());
        } else {
            assert!(matches!(
                cfg.validate(),
                Err(ClaimConfigError::InvalidConfiguration)
            ));
        }
    }
}
#[test]
fn claim_config_lookup_errors() {
    const L: &str = "OLYMPUS_CLAIM_LEASE_MS";
    const H: &str = "OLYMPUS_CLAIM_HEARTBEAT_MS";
    let default = ClaimConfig::from_lookup(&|_| None).unwrap();
    assert_eq!((default.lease_ms, default.heartbeat_ms), (30_000, 10_000));
    let valid = ClaimConfig::from_lookup(&|k| match k {
        L => Some("6000".into()),
        H => Some("2000".into()),
        _ => panic!("unexpected key"),
    })
    .unwrap();
    assert_eq!((valid.lease_ms, valid.heartbeat_ms), (6000, 2000));
    for key in [L, H] {
        for invalid in ["x", "9223372036854775808"] {
            let result = ClaimConfig::from_lookup(&|k| (k == key).then(|| invalid.to_owned()));
            assert!(
                matches!(result, Err(ClaimConfigError::InvalidLookup(actual)) if actual == key)
            );
        }
    }
    assert!(matches!(
        ClaimConfig::from_lookup(&|_| Some("bad".into())),
        Err(ClaimConfigError::InvalidLookup(L))
    ));
    assert!(matches!(
        ClaimConfig::from_lookup(&|k| (k == L).then(|| "4999".into())),
        Err(ClaimConfigError::InvalidConfiguration)
    ));
}

use olympus_domain::workflow::{
    cancel::CancelOutcome,
    failure::FailureClass,
    operations::OperationState,
    retry::{RetryDecision, decide_retry},
    signals::{RejectReason, SignalKind, SignalOutcome},
    step_result::{ArtifactRef, CommitOutcome, StepReceipt, StepResult},
    timers::TimerKind,
};

macro_rules! wire_test { ($name:ident, $($value:expr => $wire:expr),+ $(,)?) => { #[test] fn $name() { $(let value = $value; let json = serde_json::to_value(&value).unwrap(); assert_eq!(json, serde_json::json!($wire)); let decoded = serde_json::from_value(json).unwrap(); assert_eq!(value, decoded);)+ } }; }
wire_test!(failure_class_wire_values, FailureClass::Transient => "transient", FailureClass::Permanent => "permanent", FailureClass::QuotaExhausted => "quota_exhausted", FailureClass::AuthExpired => "auth_expired");
wire_test!(step_result_wire_values, StepResult::Succeeded => "succeeded", StepResult::GatePassed => "gate_passed", StepResult::Failed { class: FailureClass::Transient, message: "oops".into() } => serde_json::json!({"failed":{"class":"transient","message":"oops"}}), StepResult::Rejected {reason:"no".into()} => serde_json::json!({"rejected":{"reason":"no"}}), StepResult::GateFailed {reason:"no".into()} => serde_json::json!({"gate_failed":{"reason":"no"}}));
wire_test!(signal_kind_wire_values, SignalKind::Approval => "approval", SignalKind::Callback => "callback");
wire_test!(timer_kind_wire_values, TimerKind::Retry => "retry", TimerKind::Wake => "wake", TimerKind::WaitTimeout => "wait_timeout");
wire_test!(operation_state_wire_values, OperationState::Reserved => "reserved", OperationState::Dispatched => "dispatched", OperationState::Confirmed => "confirmed", OperationState::Uncertain => "uncertain", OperationState::Failed => "failed");
#[test]
fn reject_reason_wire_values() {
    for (value, wire) in [
        (RejectReason::SourceNotPermitted, "source_not_permitted"),
        (RejectReason::UnknownRun, "unknown_run"),
        (RejectReason::ForeignProject, "foreign_project"),
        (RejectReason::UnknownNode, "unknown_node"),
        (RejectReason::WrongNodeKind, "wrong_node_kind"),
        (RejectReason::UnknownCorrelation, "unknown_correlation"),
    ] {
        assert_eq!(serde_json::to_value(value).unwrap(), wire);
    }
}
#[test]
fn artifact_ref_wire_values() {
    let id = olympus_domain::ids::ArtifactId::from_uuid(
        "12345678-1234-1234-1234-123456789abc".parse().unwrap(),
    );
    let value = ArtifactRef {
        artifact_id: id,
        name: "file".into(),
    };
    let json = serde_json::to_value(&value).unwrap();
    assert_eq!(
        json,
        serde_json::json!({"artifact_id":"12345678-1234-1234-1234-123456789abc","name":"file"})
    );
    let decoded: ArtifactRef = serde_json::from_value(json).unwrap();
    assert_eq!(decoded.artifact_id, id);
    assert_eq!(decoded.name, "file");
}
#[test]
fn retry_decision_boundaries() {
    for (attempt, max, expected) in [
        (i32::MIN, 1, 5000),
        (0, 1, 5000),
        (1, 2, 5000),
        (2, 3, 10000),
        (7, 8, 300000),
        (i32::MAX - 1, i32::MAX, 300000),
    ] {
        assert_eq!(
            decide_retry(FailureClass::Transient, attempt, max),
            RetryDecision::Retry { delay_ms: expected }
        );
    }
    assert_eq!(
        decide_retry(FailureClass::Transient, 3, 3),
        RetryDecision::Fail
    );
    assert_eq!(
        decide_retry(FailureClass::Permanent, 0, 3),
        RetryDecision::Fail
    );
    assert_eq!(
        decide_retry(FailureClass::QuotaExhausted, 3, 3),
        RetryDecision::Park {
            delay_ms: Some(900000),
            reason: "quota_exhausted"
        }
    );
    assert_eq!(
        decide_retry(FailureClass::AuthExpired, 3, 3),
        RetryDecision::Park {
            delay_ms: None,
            reason: "auth_expired"
        }
    );
}
#[test]
fn receipt_and_outcome_values_compile() {
    let _: Option<StepReceipt> = None;
    let _: CommitOutcome = CommitOutcome::Stale;
    let _: SignalOutcome = SignalOutcome::AlreadySettled;
    let _: CancelOutcome = CancelOutcome::AlreadyTerminal;
    let _: Option<olympus_domain::storage::claims::ClaimRef> = None;
}
