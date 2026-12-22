//! Acceptance tests of the pure rules of the named tools (AC-05, T5).

use std::path::Path;

use chrono::{DateTime, TimeDelta, Utc};
use olympus_domain::{
    domain::actor::Actor,
    ids::{AttemptId, MemberId, ProjectId, RunId},
    tools::{
        CI_ENVIRONMENT, CallFacts, CheckRun, CheckState, EvidenceClass, GithubEvent, Operation,
        OperationKind, OperationRole, PrState, ProtectedPaths, PullRequestChange,
        PullRequestStatus, Review, ReviewState, TargetFacts, ToolDenied, ToolGrant, ToolRequest,
        aggregate_checks, aggregate_reviews, apply_change, authorize, check_target, ci_input,
        operation_key, parse_event, required_permissions, role_operations, workflow_changes,
        write_target,
    },
    workflow::{role_branch::integration_branch_name, roles::Role, scope::ChangedPath},
};
use serde_json::{Value, json};
use uuid::Uuid;

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
const VERSION: &str = "1111111111111111111111111111111111111111";

fn id(last: u128) -> Uuid {
    Uuid::from_u128(0x0193_0000_0000_7000_8000_0000_0000_0000 + last)
}

fn at(text: &str) -> DateTime<Utc> {
    text.parse().expect("test instant")
}

fn now() -> DateTime<Utc> {
    at("2026-12-14T10:00:00Z")
}

fn repo_path(relative: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative)
}

fn read_json(relative: &str) -> Value {
    let path = repo_path(relative);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    serde_json::from_slice(&bytes).expect("fixture JSON")
}

/// Everything that `authorize` looks at.
struct Case {
    actor: Actor,
    claim_live: bool,
    project_id: ProjectId,
    attempt_id: AttemptId,
    grant: Option<ToolGrant>,
    branch: Option<String>,
    request: ToolRequest,
}

fn run_id() -> RunId {
    RunId(id(1))
}

fn developer_case() -> Case {
    let branch = "olympus/fixture-1-00000001-developer".to_owned();
    Case {
        actor: Actor::Orchestrator("t5".to_owned()),
        claim_live: true,
        project_id: ProjectId(id(2)),
        attempt_id: AttemptId(id(3)),
        grant: Some(ToolGrant {
            id: id(4),
            project_id: ProjectId(id(2)),
            attempt_id: AttemptId(id(3)),
            role: OperationRole::Developer,
            repository: "acme/widgets".to_owned(),
            environments: vec![CI_ENVIRONMENT.to_owned()],
            operations: vec![
                OperationKind::GitPush,
                OperationKind::PrOpen,
                OperationKind::PrUpdate,
                OperationKind::CiStart,
            ],
            version: VERSION.to_owned(),
            expires_at: now() + TimeDelta::hours(1),
            revoked_at: None,
        }),
        branch: Some(branch.clone()),
        request: ToolRequest {
            request_id: "request-1".to_owned(),
            grant_id: id(4),
            role: OperationRole::Developer,
            repository: "acme/widgets".to_owned(),
            environment: CI_ENVIRONMENT.to_owned(),
            version: VERSION.to_owned(),
            worktree: Some(format!("{}-developer", run_id())),
            branch,
            operation: Operation::GitPush {
                head_sha: HEAD.to_owned(),
            },
        },
    }
}

fn decide(case: &Case) -> Result<(), ToolDenied> {
    let facts = CallFacts {
        actor: &case.actor,
        claim_live: case.claim_live,
        project_id: case.project_id,
        run_id: run_id(),
        attempt_id: case.attempt_id,
        grant: case.grant.as_ref(),
        branch: case.branch.as_deref(),
    };
    authorize(&facts, &case.request, now())
}

fn grant(case: &mut Case) -> &mut ToolGrant {
    case.grant.as_mut().expect("the base case has a grant")
}

type Break = fn(&mut Case);

/// One way to break each check, in the order of the card. A check with two denials has two rows.
fn checks() -> Vec<(ToolDenied, Break)> {
    vec![
        (ToolDenied::CallerNotAllowed, |c| {
            c.actor = Actor::Owner(MemberId(id(9)));
        }),
        (ToolDenied::LeaseLost, |c| c.claim_live = false),
        (ToolDenied::GrantMissing, |c| c.grant = None),
        (ToolDenied::CrossProject, |c| {
            c.project_id = ProjectId(id(8))
        }),
        (ToolDenied::CrossAttempt, |c| {
            c.attempt_id = AttemptId(id(7))
        }),
        (ToolDenied::GrantExpired, |c| {
            if let Some(grant) = c.grant.as_mut() {
                grant.expires_at = now();
            }
        }),
        (ToolDenied::GrantRevoked, |c| {
            if let Some(grant) = c.grant.as_mut() {
                grant.revoked_at = Some(now());
            }
        }),
        (ToolDenied::RoleNotGranted, |c| {
            c.request.role = OperationRole::Qa
        }),
        (ToolDenied::OperationNotPermitted, |c| {
            if let Some(grant) = c.grant.as_mut() {
                grant.operations = vec![OperationKind::PrOpen];
            }
        }),
        (ToolDenied::RepositoryNotGranted, |c| {
            c.request.repository = "acme/other".to_owned();
        }),
        (ToolDenied::EnvironmentNotPermitted, |c| {
            c.request.environment = "production".to_owned();
        }),
        (ToolDenied::VersionMismatch, |c| {
            c.request.version = "2".repeat(40);
        }),
        (ToolDenied::WorktreeMismatch, |c| {
            c.request.worktree = Some("elsewhere".to_owned());
        }),
        (ToolDenied::BranchNotPermitted, |c| {
            c.request.branch = "main".to_owned();
        }),
        (ToolDenied::InvalidRequest("request_id"), |c| {
            c.request.request_id = "not valid".to_owned();
        }),
    ]
}

fn push(head: &str) -> Operation {
    Operation::GitPush {
        head_sha: head.to_owned(),
    }
}

fn open(base: &str, title: &str, body: &str) -> Operation {
    Operation::PrOpen {
        base: base.to_owned(),
        title: title.to_owned(),
        body: body.to_owned(),
    }
}

fn update(number: i32, title: Option<&str>, body: Option<&str>) -> Operation {
    Operation::PrUpdate {
        number,
        title: title.map(str::to_owned),
        body: body.map(str::to_owned),
    }
}

fn ci(workflow: &str, head: &str) -> Operation {
    Operation::CiStart {
        workflow: workflow.to_owned(),
        head_sha: head.to_owned(),
    }
}

#[test]
fn authorize_table() {
    assert_eq!(decide(&developer_case()), Ok(()));

    for (denied, broken) in checks() {
        let mut case = developer_case();
        broken(&mut case);
        assert_eq!(decide(&case), Err(denied.clone()), "{denied:?}");
    }
    // The earlier check wins when two neighbours are broken.
    let checks = checks();
    for pair in checks.windows(2) {
        let (first, break_first) = &pair[0];
        let (second, break_second) = &pair[1];
        let mut case = developer_case();
        break_second(&mut case);
        break_first(&mut case);
        assert_eq!(
            decide(&case),
            Err(first.clone()),
            "{first:?} beside {second:?}"
        );
    }

    // A grant that ends now is over; a revocation is reported after the expiry only.
    let mut case = developer_case();
    grant(&mut case).expires_at = now() + TimeDelta::seconds(1);
    assert_eq!(decide(&case), Ok(()));

    // The worktree belongs to developer and QA; integration has none.
    let mut case = developer_case();
    case.request.worktree = None;
    assert_eq!(decide(&case), Err(ToolDenied::WorktreeMismatch));
    let mut case = developer_case();
    case.request.worktree = Some(format!("{}-qa", run_id()));
    assert_eq!(decide(&case), Err(ToolDenied::WorktreeMismatch));
    let integration = integration_branch_name("FIXTURE-1", run_id()).expect("a branch name");
    assert!(integration.starts_with("olympus/fixture-1-") && integration.ends_with("-integration"));
    let mut case = developer_case();
    grant(&mut case).role = OperationRole::Integration;
    case.request.role = OperationRole::Integration;
    case.request.branch = integration.clone();
    case.branch = Some(integration);
    case.request.worktree = None;
    assert_eq!(decide(&case), Ok(()));
    case.request.worktree = Some(format!("{}-integration", run_id()));
    assert_eq!(decide(&case), Err(ToolDenied::WorktreeMismatch));
    // No branch is recorded for the run and role.
    let mut case = developer_case();
    case.branch = None;
    assert_eq!(decide(&case), Err(ToolDenied::BranchNotPermitted));

    let long = |n: usize| "é".repeat(n);
    let base200 = format!("a{}", "b".repeat(199));
    let base201 = format!("a{}", "b".repeat(200));
    let valid = [
        push(HEAD),
        open("main", "t", ""),
        open("release/1.0_x-y", &long(200), &long(20_000)),
        open(&base200, "t", "b"),
        update(1, Some("t"), None),
        update(7, None, Some("")),
        ci("ci.yml", HEAD),
        ci("Ci_1.build-x.yaml", HEAD),
    ];
    for operation in valid {
        let mut case = developer_case();
        case.request.operation = operation.clone();
        assert_eq!(decide(&case), Ok(()), "{operation:?}");
    }
    let invalid = [
        ("head_sha", push(&HEAD[..39])),
        ("head_sha", push(&HEAD.to_uppercase())),
        ("head_sha", push(&"g".repeat(40))),
        ("head_sha", ci("ci.yml", &HEAD[..39])),
        ("base", open("", "t", "b")),
        ("base", open("-main", "t", "b")),
        ("base", open("a..b", "t", "b")),
        ("base", open("a b", "t", "b")),
        ("base", open(&base201, "t", "b")),
        ("title", open("main", "", "b")),
        ("title", open("main", &long(201), "b")),
        ("title", update(1, Some(""), None)),
        ("title", update(1, Some(&long(201)), None)),
        ("body", open("main", "t", &long(20_001))),
        ("body", update(1, None, Some(&long(20_001)))),
        ("number", update(0, Some("t"), None)),
        ("number", update(-1, Some("t"), None)),
        ("patch", update(1, None, None)),
        ("workflow", ci("ci", HEAD)),
        ("workflow", ci("ci.txt", HEAD)),
        ("workflow", ci("../ci.yml", HEAD)),
        ("workflow", ci(".yml", HEAD)),
    ];
    for (field, operation) in invalid {
        let mut case = developer_case();
        case.request.operation = operation.clone();
        assert_eq!(
            decide(&case),
            Err(ToolDenied::InvalidRequest(field)),
            "{field}: {operation:?}"
        );
    }
    for request_id in ["", "a b", "a/b", &"a".repeat(129)] {
        let mut case = developer_case();
        case.request.request_id = request_id.to_owned();
        assert_eq!(
            decide(&case),
            Err(ToolDenied::InvalidRequest("request_id")),
            "{request_id:?}"
        );
    }
    let mut case = developer_case();
    case.request.request_id = "a".repeat(128);
    assert_eq!(decide(&case), Ok(()));
    case.request.request_id = "A-z0.9_:x".to_owned();
    assert_eq!(decide(&case), Ok(()));

    let labels = [
        (ToolDenied::CallerNotAllowed, "caller_not_allowed"),
        (ToolDenied::LeaseLost, "lease_lost"),
        (ToolDenied::GrantMissing, "grant_missing"),
        (ToolDenied::CrossProject, "cross_project"),
        (ToolDenied::CrossAttempt, "cross_attempt"),
        (ToolDenied::GrantExpired, "grant_expired"),
        (ToolDenied::GrantRevoked, "grant_revoked"),
        (ToolDenied::RoleNotGranted, "role_not_granted"),
        (ToolDenied::OperationNotPermitted, "operation_not_permitted"),
        (ToolDenied::RepositoryNotGranted, "repository_not_granted"),
        (
            ToolDenied::EnvironmentNotPermitted,
            "environment_not_permitted",
        ),
        (ToolDenied::VersionMismatch, "version_mismatch"),
        (ToolDenied::WorktreeMismatch, "worktree_mismatch"),
        (ToolDenied::BranchNotPermitted, "branch_not_permitted"),
        (ToolDenied::InvalidRequest("title"), "invalid_request"),
        (ToolDenied::RequestIdConflict, "request_id_conflict"),
        (ToolDenied::NothingPushed, "nothing_pushed"),
        (ToolDenied::HeadNotPushed, "head_not_pushed"),
        (ToolDenied::PullRequestExists, "pull_request_exists"),
        (ToolDenied::PullRequestUnknown, "pull_request_unknown"),
        (ToolDenied::HeadNotRecorded, "head_not_recorded"),
        (
            ToolDenied::ProtectedWorkflowChange(vec!["x".to_owned()]),
            "protected_workflow_change",
        ),
    ];
    for (denied, label) in labels {
        assert_eq!(denied.label(), label);
    }
}

#[test]
fn target_table() {
    let none = TargetFacts {
        pushed_head: None,
        pull_request: None,
    };
    let pushed = TargetFacts {
        pushed_head: Some(HEAD.to_owned()),
        pull_request: None,
    };
    let opened = TargetFacts {
        pushed_head: Some(HEAD.to_owned()),
        pull_request: Some(7),
    };
    let other = "f".repeat(40);
    let rows: Vec<(Operation, &TargetFacts, Result<(), ToolDenied>)> = vec![
        (push(HEAD), &none, Ok(())),
        (push(&other), &opened, Ok(())),
        (
            open("main", "t", "b"),
            &none,
            Err(ToolDenied::NothingPushed),
        ),
        (open("main", "t", "b"), &pushed, Ok(())),
        (
            open("main", "t", "b"),
            &opened,
            Err(ToolDenied::PullRequestExists),
        ),
        (update(7, Some("t"), None), &opened, Ok(())),
        (
            update(8, Some("t"), None),
            &opened,
            Err(ToolDenied::PullRequestUnknown),
        ),
        (
            update(7, Some("t"), None),
            &pushed,
            Err(ToolDenied::PullRequestUnknown),
        ),
        (ci("ci.yml", HEAD), &pushed, Ok(())),
        (
            ci("ci.yml", &other),
            &pushed,
            Err(ToolDenied::HeadNotPushed),
        ),
        (ci("ci.yml", HEAD), &none, Err(ToolDenied::HeadNotPushed)),
    ];
    for (operation, facts, expected) in rows {
        assert_eq!(
            check_target(&operation, facts),
            expected,
            "{operation:?} with {:?}/{:?}",
            facts.pushed_head,
            facts.pull_request
        );
    }
}

#[test]
fn role_matrix() {
    use OperationKind::{CiStart, GitPush, PrOpen, PrUpdate};
    for role in [OperationRole::Developer, OperationRole::Qa] {
        assert_eq!(role_operations(role), [GitPush, PrOpen, PrUpdate]);
    }
    assert_eq!(
        role_operations(OperationRole::Integration),
        [GitPush, PrOpen, PrUpdate, CiStart]
    );
    assert_eq!(
        OperationRole::from_role(Role::Developer),
        Some(OperationRole::Developer)
    );
    assert_eq!(OperationRole::from_role(Role::Qa), Some(OperationRole::Qa));
    for role in [Role::Explorer, Role::Analyst, Role::Oracle] {
        assert_eq!(OperationRole::from_role(role), None, "{role:?}");
    }

    let expected = [
        (GitPush, "git_push", "contents"),
        (PrOpen, "pr_open", "pull_requests"),
        (PrUpdate, "pr_update", "pull_requests"),
        (CiStart, "ci_start", "actions"),
    ];
    for (kind, word, permission) in expected {
        assert_eq!(kind.as_str(), word);
        assert_eq!(serde_json::to_value(kind).expect("serialize"), json!(word));
        let permissions = required_permissions(kind);
        assert_eq!(
            permissions.into_iter().collect::<Vec<_>>(),
            [(permission, "write")],
            "{word}"
        );
        assert!(
            !required_permissions(kind).contains_key("workflows"),
            "{word}"
        );
    }
    assert_eq!(push(HEAD).kind(), GitPush);
    assert_eq!(open("main", "t", "b").kind(), PrOpen);
    assert_eq!(update(1, Some("t"), None).kind(), PrUpdate);
    assert_eq!(ci("ci.yml", HEAD).kind(), CiStart);
    assert_eq!(CI_ENVIRONMENT, "ci");
    for (role, word) in [
        (OperationRole::Developer, "developer"),
        (OperationRole::Qa, "qa"),
        (OperationRole::Integration, "integration"),
    ] {
        assert_eq!(role.as_str(), word);
        assert_eq!(serde_json::to_value(role).expect("serialize"), json!(word));
    }
}

#[test]
fn acknowledgement_is_no_evidence() {
    use EvidenceClass::{DeploymentEvidence, IndependentVerification, ToolAcknowledgement};
    assert!(!ToolAcknowledgement.counts_as_independent_qa());
    assert!(!ToolAcknowledgement.counts_as_deployment());
    assert!(IndependentVerification.counts_as_independent_qa());
    assert!(!IndependentVerification.counts_as_deployment());
    assert!(DeploymentEvidence.counts_as_deployment());
    assert!(!DeploymentEvidence.counts_as_independent_qa());
    assert_eq!(ToolAcknowledgement.as_str(), "tool_acknowledgement");
    assert_eq!(
        serde_json::to_value(ToolAcknowledgement).expect("serialize"),
        json!("tool_acknowledgement")
    );
}

fn run_check(status: &str, conclusion: Option<&str>) -> CheckRun {
    CheckRun {
        status: status.to_owned(),
        conclusion: conclusion.map(str::to_owned),
    }
}

fn review(user: &str, state: &str) -> Review {
    Review {
        user: user.to_owned(),
        state: state.to_owned(),
    }
}

#[test]
fn aggregate_tables() {
    let done = |conclusion| run_check("completed", Some(conclusion));
    let mut checks: Vec<(Vec<CheckRun>, CheckState)> = vec![
        (vec![], CheckState::None),
        (vec![run_check("in_progress", None)], CheckState::Pending),
        (
            vec![run_check("queued", None), done("success")],
            CheckState::Pending,
        ),
        (
            vec![run_check("in_progress", None), done("failure")],
            CheckState::Failure,
        ),
        (
            vec![done("neutral"), done("success"), done("skipped")],
            CheckState::Success,
        ),
        (vec![done("something_new")], CheckState::Pending),
        (vec![run_check("completed", None)], CheckState::Pending),
    ];
    for conclusion in [
        "failure",
        "timed_out",
        "cancelled",
        "action_required",
        "startup_failure",
        "stale",
    ] {
        checks.push((vec![done("success"), done(conclusion)], CheckState::Failure));
    }
    for (runs, expected) in checks {
        assert_eq!(aggregate_checks(&runs), expected, "{runs:?}");
    }

    let reviews = [
        (vec![], ReviewState::None),
        (vec![review("a", "APPROVED")], ReviewState::Approved),
        (
            vec![review("a", "APPROVED"), review("b", "CHANGES_REQUESTED")],
            ReviewState::ChangesRequested,
        ),
        (
            vec![
                review("b", "CHANGES_REQUESTED"),
                review("a", "APPROVED"),
                review("b", "DISMISSED"),
            ],
            ReviewState::Approved,
        ),
        (
            vec![review("a", "CHANGES_REQUESTED"), review("a", "DISMISSED")],
            ReviewState::None,
        ),
        (
            vec![review("a", "CHANGES_REQUESTED"), review("a", "APPROVED")],
            ReviewState::Approved,
        ),
        (
            vec![
                review("a", "APPROVED"),
                review("a", "COMMENTED"),
                review("a", "PENDING"),
            ],
            ReviewState::Approved,
        ),
        (
            vec![review("a", "COMMENTED"), review("b", "PENDING")],
            ReviewState::None,
        ),
    ];
    for (given, expected) in reviews {
        assert_eq!(aggregate_reviews(&given), expected, "{given:?}");
    }
}

fn stored() -> PullRequestStatus {
    PullRequestStatus {
        head_sha: "b".repeat(40),
        base_ref: "main".to_owned(),
        state: PrState::Open,
        check_state: CheckState::Pending,
        review_state: ReviewState::None,
        provider_updated_at: at("2026-12-14T09:00:00Z"),
    }
}

/// The row as the event leaves it when it concerns number 7 (or the head of the row).
fn applied(event: Option<&GithubEvent>) -> PullRequestStatus {
    let row = stored();
    let Some(event) = event else { return row };
    let concerns = match &event.change {
        PullRequestChange::Changed { number, .. } | PullRequestChange::Reviewed { number, .. } => {
            *number == 7
        }
        PullRequestChange::Checked { head_sha, .. } => *head_sha == row.head_sha,
    };
    if !concerns {
        return row;
    }
    apply_change(&row, &event.change).unwrap_or(row)
}

fn fixture_event(case: &str) -> Value {
    read_json(&format!("tests/fixtures/github/webhooks/{case}.json"))
}

#[test]
fn event_table() {
    let head = |letter: &str| letter.repeat(40);
    let changed = PullRequestStatus {
        head_sha: head("c"),
        provider_updated_at: at("2026-12-14T09:30:00Z"),
        ..stored()
    };
    let with_state = |state, updated: &str| PullRequestStatus {
        state,
        provider_updated_at: at(updated),
        ..stored()
    };
    let failed = PullRequestStatus {
        check_state: CheckState::Failure,
        ..stored()
    };
    let requested = PullRequestStatus {
        review_state: ReviewState::ChangesRequested,
        ..stored()
    };
    let rows = [
        ("synchronize", "pull_request", changed),
        ("synchronize_late", "pull_request", stored()),
        (
            "closed",
            "pull_request",
            with_state(PrState::Closed, "2026-12-14T09:40:00Z"),
        ),
        (
            "merged",
            "pull_request",
            with_state(PrState::Merged, "2026-12-14T09:40:00Z"),
        ),
        ("review_approved", "pull_request_review", stored()),
        ("review_changes", "pull_request_review", requested),
        ("suite_failure", "check_suite", failed.clone()),
        ("suite_success", "check_suite", stored()),
        ("suite_stale", "check_suite", stored()),
        ("run_failure", "workflow_run", failed),
        ("other_number", "pull_request", stored()),
        ("ping", "ping", stored()),
    ];
    for (case, header, expected) in rows {
        let event = parse_event(header, &fixture_event(case));
        if case == "ping" {
            assert_eq!(event, None);
        } else {
            let event = event.as_ref().expect("a known event");
            assert_eq!(event.repository, "Acme/Widgets", "{case}");
        }
        assert_eq!(applied(event.as_ref()), expected, "{case}");
    }

    // A new head makes a green pull request pending again.
    let green = PullRequestStatus {
        check_state: CheckState::Success,
        ..stored()
    };
    let event = parse_event("pull_request", &fixture_event("synchronize")).expect("an event");
    let after = apply_change(&green, &event.change).expect("a newer change");
    assert_eq!(after.check_state, CheckState::Pending);
    // An event older than the row says nothing about it.
    let event = parse_event("pull_request", &fixture_event("synchronize_late")).expect("event");
    assert_eq!(apply_change(&stored(), &event.change), None);
    let event = parse_event("check_suite", &fixture_event("suite_stale")).expect("event");
    assert_eq!(apply_change(&stored(), &event.change), None);

    // A dismissal never asks for changes.
    let mut dismissed = fixture_event("review_changes");
    dismissed["action"] = json!("dismissed");
    let event = parse_event("pull_request_review", &dismissed).expect("an event");
    assert_eq!(
        event.change,
        PullRequestChange::Reviewed {
            number: 7,
            changes_requested: false
        }
    );
    for action in ["opened", "reopened", "edited"] {
        let mut payload = fixture_event("synchronize");
        payload["action"] = json!(action);
        assert!(parse_event("pull_request", &payload).is_some(), "{action}");
    }
    let mut payload = fixture_event("synchronize");
    payload["action"] = json!("labeled");
    assert_eq!(parse_event("pull_request", &payload), None);
    let mut payload = fixture_event("suite_failure");
    payload["action"] = json!("requested");
    assert_eq!(parse_event("check_suite", &payload), None);
    assert_eq!(parse_event("push", &fixture_event("synchronize")), None);
    for pointer in [
        "/repository/full_name",
        "/pull_request/head/sha",
        "/pull_request/number",
        "/pull_request/updated_at",
    ] {
        let mut payload = fixture_event("synchronize");
        *payload.pointer_mut(pointer).expect("the field exists") = json!(null);
        assert_eq!(parse_event("pull_request", &payload), None, "{pointer}");
        *payload.pointer_mut(pointer).expect("the field exists") = json!(["x"]);
        assert_eq!(parse_event("pull_request", &payload), None, "{pointer}");
    }
}

#[test]
fn protected_path_cases() {
    let cases = read_json("deploy/tests/fixtures/protected-paths-cases.json");
    let cases = cases.as_array().expect("an array");
    assert_eq!(cases.len(), 36);
    let protected = ProtectedPaths::new(&[]).expect("the default list");
    for case in cases {
        let path = case["path"].as_str().expect("a path");
        assert_eq!(case["guard"], case["classifier"], "{path}");
        assert_eq!(
            Value::Bool(protected.matches(path)),
            case["classifier"],
            "{path}"
        );
    }

    let change = |status, path: &str, old: Option<&str>| ChangedPath {
        status,
        path: path.to_owned(),
        old_path: old.map(str::to_owned),
    };
    let changes = [
        change('M', "src/lib.rs", None),
        change('R', "src/moved.yml", Some(".github/workflows/old.yml")),
        change('C', "deploy/copy.yaml", Some("AGENTS.md")),
        change('D', "Dockerfile", None),
        change('M', "Dockerfile", None),
    ];
    assert_eq!(
        protected.changed(&changes),
        [
            ".github/workflows/old.yml",
            "AGENTS.md",
            "Dockerfile",
            "deploy/copy.yaml"
        ]
    );
    assert_eq!(workflow_changes(&changes), [".github/workflows/old.yml"]);
    let changes = [
        change('A', ".github/workflows/b.yml", None),
        change('A', ".GitHub/Workflows/a.yml", None),
        change('A', ".github/CODEOWNERS", None),
        change('A', "src/.github/workflows/x.yml", None),
    ];
    assert_eq!(
        workflow_changes(&changes),
        [".GitHub/Workflows/a.yml", ".github/workflows/b.yml"]
    );
}

#[test]
fn project_patterns() {
    let patterns = [
        "/tools/deployment/**".to_owned(),
        "/tests/delivery/**".to_owned(),
    ];
    let protected = ProtectedPaths::new(&patterns).expect("valid patterns");
    for path in [
        "tools/deployment/x.py",
        "tools/deployment",
        "Tools/Deployment/x.py",
        "tests/delivery",
        "tests/delivery/a/b",
        "Dockerfile",
    ] {
        assert!(protected.matches(path), "{path}");
    }
    for path in [
        "src/tools/deployment/x",
        "tools/deploymentx",
        "tests/deliveryx/a",
        "src/lib.rs",
    ] {
        assert!(!protected.matches(path), "{path}");
    }
    let nested = ProtectedPaths::new(&["**/*.lock".to_owned()]).expect("a valid pattern");
    assert!(nested.matches("Cargo.lock") && nested.matches("a/b/Cargo.lock"));
    assert!(!nested.matches("a.lock/x"));

    let too_long = format!("/{}", "a".repeat(200));
    for invalid in [
        "**", "/", "/a/../b", "src/x", "", "/a/./b", "/a//b", "/a b", "/a?", &too_long,
    ] {
        assert!(
            ProtectedPaths::new(&[invalid.to_owned()]).is_err(),
            "{invalid:?}"
        );
    }
}

#[test]
fn operation_keys_are_exact() {
    let run = run_id();
    let branch = "olympus/fixture-1-00000001-developer";
    let title_sha = "d2575d51afd1b387011da58c7fe9aa68fdbca0728055a115b1d41e45893d154a";
    let body_sha = "b22550984ae425e3ea0ed0fcc3ad554a42c7206bcc9ceef5cc72528463560efd";
    let patch_sha = "a3c630346958d28758a092816244818902808fa265c599ec68f3ab3354392dca";
    let request = |operation| {
        let mut case = developer_case();
        case.request.operation = operation;
        case.request
    };
    let target = |operation| write_target(&request(operation));
    let rows = [
        (
            push(HEAD),
            json!({"kind": "push", "branch": branch, "sha": HEAD}),
            format!("{run}:build:2:push:{branch}@0123456789ab"),
        ),
        (
            open("main", "Add the widget", "It works."),
            json!({"kind": "pr_open", "head": branch, "base": "main",
                   "title_sha256": title_sha, "body_sha256": body_sha}),
            format!("{run}:build:2:pr_open:{branch}"),
        ),
        (
            update(7, Some("New title"), None),
            json!({"kind": "pr_update", "number": 7, "patch_sha256": patch_sha}),
            format!("{run}:build:2:pr_update:#7@a3c630346958"),
        ),
        (
            ci("ci.yml", HEAD),
            json!({"kind": "ci", "workflow": "ci.yml", "git_ref": branch, "head_sha": HEAD}),
            format!("{run}:build:2:ci:ci.yml@0123456789ab"),
        ),
    ];
    for (operation, expected_target, expected_key) in rows {
        let target = target(operation.clone());
        assert_eq!(
            serde_json::to_value(&target).expect("serialize"),
            expected_target
        );
        assert_eq!(operation_key(run, "build", 2, &target), expected_key);
        assert_eq!(
            operation_key(run, "build", 2, &write_target(&request(operation))),
            expected_key,
            "equal requests give equal keys"
        );
    }
    assert_eq!(
        ci_input(run, "build", 2, HEAD),
        format!("{run}:build:2:ci:{HEAD}")
    );
    let patch = |title, body| operation_key(run, "build", 2, &target(update(7, title, body)));
    assert_ne!(patch(Some("New title"), None), patch(Some("Other"), None));
    assert!(patch(None, Some("New body")).ends_with("@2de952a14875"));

    // The stored request serializes the absent parts of an update as null.
    assert_eq!(
        serde_json::to_value(update(7, Some("t"), None)).expect("serialize"),
        json!({"kind": "pr_update", "number": 7, "title": "t", "body": null})
    );
    assert_eq!(
        serde_json::to_value(push(HEAD)).expect("serialize"),
        json!({"kind": "git_push", "head_sha": HEAD})
    );
    let request = request(ci("ci.yml", HEAD));
    let text = serde_json::to_string(&request).expect("serialize");
    let back: ToolRequest = serde_json::from_str(&text).expect("deserialize");
    assert_eq!(
        serde_json::to_value(back).expect("serialize"),
        serde_json::to_value(request).expect("serialize")
    );
}

#[test]
fn text_with_a_nul_is_invalid() {
    let cases = [
        ("title", open("main", "a\0b", "b")),
        ("title", update(1, Some("\0"), None)),
        ("body", open("main", "t", "a\0b")),
        ("body", update(1, None, Some("b\0"))),
    ];
    for (field, operation) in cases {
        let mut case = developer_case();
        case.request.operation = operation.clone();
        assert_eq!(
            decide(&case),
            Err(ToolDenied::InvalidRequest(field)),
            "{operation:?}"
        );
    }
}
