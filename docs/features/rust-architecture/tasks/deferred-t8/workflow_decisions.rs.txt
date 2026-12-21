use olympus_domain::{
    artifacts::{
        key::StorageKey,
        validation::{ArtifactValidationError, validate_media_type, validate_name},
    },
    domain::status::{NodeKind, RunStatus, StepStatus},
    ids::StepId,
    storage::claims::{ClaimConfig, ClaimConfigError},
    workflow::{
        failure::FailureClass,
        graph::{EdgeKind, GraphEdge, GraphNode, WorkflowGraph},
        request_key::{RequestKey, RequestKeyError},
        settlement::{self, InvalidStepResult, RunAction},
        step_result::StepResult,
    },
};
use std::collections::HashMap;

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
    }
}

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

#[test]
fn mapped_step_status_cases() {
    use StepResult::*;
    let failed = Failed {
        class: FailureClass::Permanent,
        message: "x".into(),
    };
    let rejected = Rejected { reason: "x".into() };
    let gate_failed = GateFailed { reason: "x".into() };
    for (kind, result, rework, expected) in [
        (NodeKind::Agent, &Succeeded, None, StepStatus::Succeeded),
        (NodeKind::Gate, &GatePassed, None, StepStatus::Succeeded),
        (NodeKind::Agent, &failed, None, StepStatus::Failed),
        (NodeKind::Gate, &rejected, None, StepStatus::Rejected),
        (NodeKind::Gate, &gate_failed, None, StepStatus::Rejected),
        (
            NodeKind::Gate,
            &gate_failed,
            Some((2, 3)),
            StepStatus::Rejected,
        ),
        (
            NodeKind::Gate,
            &gate_failed,
            Some((3, 3)),
            StepStatus::Blocked,
        ),
        (
            NodeKind::Gate,
            &gate_failed,
            Some((4, 3)),
            StepStatus::Blocked,
        ),
    ] {
        assert_eq!(
            settlement::mapped_step_status(kind, result, rework).unwrap(),
            expected
        );
    }
    assert!(matches!(
        settlement::mapped_step_status(NodeKind::Gate, &Succeeded, None),
        Err(InvalidStepResult::GateRequiresVerdict)
    ));
    for result in [&GatePassed, &gate_failed] {
        assert!(matches!(
            settlement::mapped_step_status(NodeKind::Agent, result, None),
            Err(InvalidStepResult::VerdictRequiresGate)
        ));
    }
}
#[test]
fn run_action_cases() {
    let success = StepResult::Succeeded;
    let rejected = StepResult::Rejected { reason: "x".into() };
    let gate = StepResult::GateFailed { reason: "x".into() };
    assert!(matches!(
        settlement::run_action(RunStatus::Blocked, StepStatus::Failed, &success, false),
        RunAction::Noop
    ));
    assert!(matches!(
        settlement::run_action(RunStatus::Running, StepStatus::Failed, &gate, false),
        RunAction::Fail
    ));
    assert!(matches!(
        settlement::run_action(RunStatus::Running, StepStatus::Blocked, &gate, false),
        RunAction::BlockLimit
    ));
    assert!(matches!(
        settlement::run_action(RunStatus::Running, StepStatus::Rejected, &rejected, true),
        RunAction::BlockRejected
    ));
    assert!(matches!(
        settlement::run_action(RunStatus::Running, StepStatus::Rejected, &gate, false),
        RunAction::BlockRejected
    ));
    assert!(matches!(
        settlement::run_action(RunStatus::Running, StepStatus::Rejected, &gate, true),
        RunAction::Continue
    ));
    assert!(matches!(
        settlement::run_action(RunStatus::Running, StepStatus::Succeeded, &success, false),
        RunAction::Continue
    ));
}

fn graph(nodes: &[&str], edges: &[(&str, &str)]) -> WorkflowGraph {
    WorkflowGraph {
        schema_version: 1,
        nodes: nodes
            .iter()
            .map(|key| GraphNode {
                key: (*key).into(),
                kind: NodeKind::Agent,
                title: (*key).into(),
                role: None,
                config: serde_json::json!({}),
            })
            .collect(),
        edges: edges
            .iter()
            .map(|(from, to)| GraphEdge {
                from: (*from).into(),
                to: (*to).into(),
                kind: EdgeKind::Next,
                max_iterations: None,
            })
            .collect(),
    }
}
fn id(n: u128) -> StepId {
    StepId::from_uuid(uuid::Uuid::from_u128(n))
}
#[test]
fn rework_intersection_respects_graph_order() {
    let g = graph(
        &["gate", "side", "middle", "start", "other"],
        &[
            ("start", "middle"),
            ("middle", "gate"),
            ("start", "side"),
            ("other", "gate"),
        ],
    );
    assert_eq!(
        settlement::rework_nodes(&g, "gate", "start"),
        vec!["gate", "middle", "start"]
    );
}
#[test]
fn ready_nodes_respects_edges_and_predecessors() {
    let g = graph(
        &["a", "b", "c", "d"],
        &[("a", "c"), ("a", "d"), ("b", "c"), ("a", "d")],
    );
    let mut latest = HashMap::from([
        ("a".into(), (id(1), "succeeded".into())),
        ("b".into(), (id(2), "succeeded".into())),
        ("c".into(), (id(3), "pending".into())),
        ("d".into(), (id(4), "pending".into())),
    ]);
    assert_eq!(
        settlement::ready_nodes(&g, "a", &latest),
        vec![id(3), id(4), id(4)]
    );
    latest.remove("b");
    latest.insert("d".into(), (id(4), "ready".into()));
    assert!(settlement::ready_nodes(&g, "a", &latest).is_empty());
    latest.insert("b".into(), (id(2), "failed".into()));
    latest.remove("d");
    assert!(settlement::ready_nodes(&g, "a", &latest).is_empty());
    latest.insert("b".into(), (id(2), "succeeded".into()));
    assert_eq!(settlement::ready_nodes(&g, "a", &latest), vec![id(3)]);
}
#[test]
fn all_succeeded_including_empty() {
    let mut latest = HashMap::new();
    assert!(settlement::all_succeeded(&latest));
    latest.insert("a".into(), (id(1), "succeeded".into()));
    assert!(settlement::all_succeeded(&latest));
    latest.insert("b".into(), (id(2), "pending".into()));
    assert!(!settlement::all_succeeded(&latest));
}
