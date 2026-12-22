//! AC-12 pure task rules (rust-core T12).

use olympus_domain::{
    domain::status::{RunStatus, StepStatus},
    tasks::{
        Brief, TaskLifecycle, TaskState, can_transition_task, derive, invalid_brief_fields,
        is_valid_title, rerun_allowed,
    },
};

const LIFECYCLES: [TaskLifecycle; 4] = [
    TaskLifecycle::Draft,
    TaskLifecycle::Queued,
    TaskLifecycle::Started,
    TaskLifecycle::Cancelled,
];

const RUNS: [RunStatus; 6] = [
    RunStatus::Running,
    RunStatus::Blocked,
    RunStatus::Cancelling,
    RunStatus::Cancelled,
    RunStatus::Succeeded,
    RunStatus::Failed,
];

fn expected_state(lifecycle: TaskLifecycle, run: Option<RunStatus>, approval: bool) -> TaskState {
    use RunStatus as R;
    use TaskLifecycle as L;
    match (lifecycle, run) {
        (L::Cancelled, _) => TaskState::Cancelled,
        (L::Draft, None | Some(R::Cancelling | R::Cancelled)) => TaskState::Draft,
        (_, None | Some(R::Cancelled)) => TaskState::Backlog,
        (_, Some(R::Running)) if approval => TaskState::ReadyForRelease,
        (_, Some(R::Running | R::Cancelling)) => TaskState::Running,
        (_, Some(R::Blocked | R::Failed)) => TaskState::Blocked,
        (_, Some(R::Succeeded)) => TaskState::Done,
    }
}

#[test]
fn state_derivation_table() {
    for lifecycle in LIFECYCLES {
        for run in std::iter::once(None).chain(RUNS.map(Some)) {
            for approval in [false, true] {
                assert_eq!(
                    derive(lifecycle, run, approval),
                    expected_state(lifecycle, run, approval),
                    "{lifecycle:?} {run:?} approval={approval}"
                );
            }
        }
    }
    let names = [
        (TaskState::Draft, "draft"),
        (TaskState::Backlog, "backlog"),
        (TaskState::Running, "running"),
        (TaskState::Blocked, "blocked"),
        (TaskState::ReadyForRelease, "ready_for_release"),
        (TaskState::Done, "done"),
        (TaskState::Cancelled, "cancelled"),
    ];
    for (state, name) in names {
        assert_eq!(serde_json::to_value(state).unwrap(), name);
    }
}

#[test]
fn task_lifecycle_transition_table_is_closed() {
    use TaskLifecycle as L;
    let allowed = [
        (L::Draft, L::Queued),
        (L::Draft, L::Cancelled),
        (L::Queued, L::Started),
        (L::Queued, L::Cancelled),
        (L::Started, L::Cancelled),
    ];
    for from in LIFECYCLES {
        for to in LIFECYCLES {
            assert_eq!(
                can_transition_task(from, to),
                allowed.contains(&(from, to)),
                "{from:?} -> {to:?}"
            );
        }
    }
}

#[test]
fn rerun_rules() {
    use StepStatus as S;
    let steps = [
        S::Pending,
        S::Ready,
        S::Claimed,
        S::Blocked,
        S::Waiting,
        S::Succeeded,
        S::Failed,
        S::Rejected,
        S::Cancelled,
    ];
    let reasons = [
        None,
        Some("step_failed"),
        Some("rework_limit_reached"),
        Some("step_rejected"),
        Some("quota_exhausted"),
        Some("auth_expired"),
        Some("unsupported_semantics_version"),
    ];
    for run in RUNS {
        for reason in reasons {
            for step in steps {
                let run_allows = match run {
                    RunStatus::Failed | RunStatus::Running => true,
                    RunStatus::Blocked => {
                        matches!(reason, Some("rework_limit_reached" | "step_rejected"))
                    }
                    _ => false,
                };
                let step_allows = matches!(step, S::Failed | S::Rejected | S::Blocked);
                assert_eq!(
                    rerun_allowed(run, reason, step),
                    run_allows && step_allows,
                    "{run:?} {reason:?} {step:?}"
                );
            }
        }
    }
}

#[test]
fn title_with_nul_is_invalid() {
    for title in ["\u{0}", "Fix\u{0}login", "Fix login\u{0}"] {
        assert!(!is_valid_title(title), "{title:?}");
    }
}

#[test]
fn brief_text_with_nul_is_invalid() {
    let nul = || "a\u{0}b".to_owned();
    for (brief, field) in [
        (
            Brief {
                expected_result: nul(),
                ..Brief::default()
            },
            "brief.expected_result",
        ),
        (
            Brief {
                acceptance_criteria: vec!["fine".to_owned(), nul()],
                ..Brief::default()
            },
            "brief.acceptance_criteria",
        ),
        (
            Brief {
                notes: nul(),
                ..Brief::default()
            },
            "brief.notes",
        ),
    ] {
        assert_eq!(invalid_brief_fields(&brief), [field]);
    }
}
