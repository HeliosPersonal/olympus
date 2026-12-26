//! Decision inbox rules: labels, the action table, deep links and redaction. No database.

use chrono::{DateTime, TimeZone, Utc};
use olympus_domain::ids::{ProjectId, RunId, StepId, TaskId};
use olympus_domain::inbox::{
    InboxAction, InboxItem, InboxKind, UnknownInboxKind, actions_for, deep_link,
};
use serde_json::json;
use uuid::Uuid;

fn at(hour: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 24, hour, 0, 0).unwrap()
}

#[test]
fn kind_labels_round_trip() {
    let labels = [
        "human_decision",
        "production_approval",
        "rollback_approval",
        "blocked_run",
        "quota_parked",
    ];
    let names: Vec<&str> = InboxKind::ALL.iter().map(|kind| kind.as_str()).collect();
    assert_eq!(names, labels);
    for (kind, label) in InboxKind::ALL.iter().zip(labels) {
        assert_eq!(label.parse::<InboxKind>(), Ok(*kind), "{label}");
        assert_eq!(serde_json::to_value(kind).unwrap(), json!(label));
        let back: InboxKind = serde_json::from_value(json!(label)).unwrap();
        assert_eq!(back, *kind, "{label}");
    }
    assert_eq!("x".parse::<InboxKind>(), Err(UnknownInboxKind));
}

#[test]
fn actions_for_table() {
    use InboxAction::{CancelRun, Decide, OpenPortalApproval, RerunStep, ResumeNow, ResumeRun};
    use InboxKind::{BlockedRun, HumanDecision, ProductionApproval, QuotaParked, RollbackApproval};
    let cases: Vec<(InboxKind, Option<&str>, Vec<InboxAction>)> = vec![
        (HumanDecision, None, vec![Decide]),
        (HumanDecision, Some("approval"), vec![Decide]),
        (
            ProductionApproval,
            Some("approval"),
            vec![OpenPortalApproval],
        ),
        (RollbackApproval, None, vec![OpenPortalApproval]),
        (
            QuotaParked,
            Some("quota_exhausted"),
            vec![ResumeNow, CancelRun],
        ),
        (
            BlockedRun,
            Some("paused_by_owner"),
            vec![ResumeRun, CancelRun],
        ),
        (BlockedRun, Some("auth_expired"), vec![ResumeNow, CancelRun]),
        (
            BlockedRun,
            Some("rework_limit_reached"),
            vec![RerunStep, CancelRun],
        ),
        (
            BlockedRun,
            Some("step_rejected"),
            vec![RerunStep, CancelRun],
        ),
        (BlockedRun, Some("budget_exhausted"), vec![CancelRun]),
        (
            BlockedRun,
            Some("unsupported_semantics_version"),
            vec![CancelRun],
        ),
        (BlockedRun, None, vec![CancelRun]),
    ];
    for (kind, reason, expected) in cases {
        assert_eq!(actions_for(kind, reason), expected, "{kind:?} {reason:?}");
    }
}

#[test]
fn deep_link_format() {
    assert_eq!(deep_link("run:abc"), "/#inbox/run:abc");
}

#[test]
fn redact_clears_decision_detail() {
    let item = InboxItem {
        id: "step:00000000-0000-0000-0000-000000000001".into(),
        kind: InboxKind::ProductionApproval,
        project_id: ProjectId::from_uuid(Uuid::from_u128(1)),
        project_slug: "inbox-a".into(),
        task_id: TaskId::from_uuid(Uuid::from_u128(2)),
        task_key: "T-1".into(),
        task_title: Some("Ship the portal".into()),
        run_id: RunId::from_uuid(Uuid::from_u128(3)),
        step_id: Some(StepId::from_uuid(Uuid::from_u128(4))),
        node_key: Some("approval".into()),
        iteration: Some(2),
        approval_scope: Some("production".into()),
        reason: Some("approval".into()),
        since: at(9),
        deadline: Some(at(12)),
        actions: vec![InboxAction::OpenPortalApproval],
        deep_link: "/#inbox/step:00000000-0000-0000-0000-000000000001".into(),
        redacted: false,
    };
    let expected = InboxItem {
        task_title: None,
        step_id: None,
        node_key: None,
        iteration: None,
        approval_scope: None,
        reason: None,
        deadline: None,
        actions: Vec::new(),
        redacted: true,
        ..item.clone()
    };
    assert_eq!(item.redact(), expected);
}
