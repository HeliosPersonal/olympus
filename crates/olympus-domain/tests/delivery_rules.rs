//! AC-08 the agent delivery graph, the failure classification and the gate decisions
//! (agent-delivery T8).

use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE},
};
use olympus_domain::{
    agent_contract::{FindingSeverity, Responsible},
    delivery::{
        CiConclusion, Classification, FailureCategory, FindingLite, Gate, GateFacts, Route,
        VerdictInput, classify, decide_gate, holds_attempt_token,
    },
    domain::status::NodeKind,
    evidence::ExitKind,
    ids::AttemptId,
    workflow::{
        agent_graph::agent_delivery_graph,
        graph::{EdgeKind, WorkflowGraph},
        settlement::rework_nodes,
        step_result::StepResult,
        validate::validate,
    },
};
use serde_json::{Value, json};
use uuid::Uuid;

/// Whether `to` follows `from` along `next` edges.
fn reaches(graph: &WorkflowGraph, from: &str, to: &str) -> bool {
    graph
        .edges
        .iter()
        .filter(|edge| edge.kind == EdgeKind::Next && edge.from == from)
        .any(|edge| edge.to == to || reaches(graph, &edge.to, to))
}

#[test]
fn agent_graph_is_valid_and_ordered() {
    use NodeKind::{Agent, Gate, Human, Join, Operation};
    let graph = agent_delivery_graph();
    assert_eq!(graph.schema_version, 1);
    assert_eq!(validate(&graph), Ok(()));

    let nodes: Vec<(&str, NodeKind, Option<&str>, Value)> = graph
        .nodes
        .iter()
        .map(|node| {
            assert_eq!(node.title, node.key);
            (
                node.key.as_str(),
                node.kind,
                node.role.as_deref(),
                node.config.clone(),
            )
        })
        .collect();
    let paired = json!({"operation":"paired_verification"});
    let approval = json!({"approval_scope":"production"});
    let merge = json!({"operation":"merge"});
    let build = json!({"operation":"candidate_build"});
    assert_eq!(
        nodes,
        [
            ("context", Agent, Some("explorer"), json!({})),
            ("analysis", Agent, Some("analyst"), json!({})),
            ("developer", Agent, Some("developer"), json!({})),
            ("qa", Agent, Some("qa"), json!({})),
            ("join_dev_qa", Join, None, json!({})),
            ("paired_verify", Operation, None, paired),
            ("oracle_review", Agent, Some("oracle"), json!({})),
            ("gate_implementation", Gate, None, json!({})),
            ("gate_tests", Gate, None, json!({})),
            ("ci", Operation, None, json!({"operation":"ci"})),
            ("ci_gate", Gate, None, json!({})),
            ("merge", Operation, None, merge),
            ("candidate", Operation, None, build),
            ("approval", Human, None, approval),
            ("deploy", Operation, None, json!({"operation":"deploy"})),
        ]
    );

    let edges = |kind: EdgeKind| {
        let mut found: Vec<(&str, &str, Option<u32>)> = graph
            .edges
            .iter()
            .filter(|edge| edge.kind == kind)
            .map(|edge| (edge.from.as_str(), edge.to.as_str(), edge.max_iterations))
            .collect();
        found.sort_unstable();
        found
    };
    let mut next = [
        ("context", "analysis"),
        ("analysis", "developer"),
        ("analysis", "qa"),
        ("developer", "join_dev_qa"),
        ("qa", "join_dev_qa"),
        ("join_dev_qa", "paired_verify"),
        ("paired_verify", "oracle_review"),
        ("oracle_review", "gate_implementation"),
        ("gate_implementation", "gate_tests"),
        ("gate_tests", "ci"),
        ("ci", "ci_gate"),
        ("ci_gate", "merge"),
        ("merge", "candidate"),
        ("candidate", "approval"),
        ("approval", "deploy"),
    ]
    .map(|(from, to)| (from, to, None));
    next.sort_unstable();
    assert_eq!(edges(EdgeKind::Next), next);
    assert_eq!(
        edges(EdgeKind::Rework),
        [
            ("ci_gate", "developer", Some(3)),
            ("gate_implementation", "developer", Some(3)),
            ("gate_tests", "qa", Some(3)),
        ]
    );
}

#[test]
fn agent_graph_gates_are_ordered_and_targets_independent() {
    let graph = agent_delivery_graph();
    let gates = ["gate_implementation", "gate_tests", "ci_gate"];
    for (index, first) in gates.iter().enumerate() {
        for later in &gates[index + 1..] {
            assert!(reaches(&graph, first, later), "{first} before {later}");
        }
    }
    let targets = ["developer", "qa"];
    for from in targets {
        for to in targets {
            assert!(!reaches(&graph, from, to), "{from} reaches {to}");
        }
    }

    let repeated = |gate: &str, target: &str| {
        let mut nodes = rework_nodes(&graph, gate, target);
        nodes.sort_unstable();
        nodes
    };
    assert_eq!(
        repeated("gate_implementation", "developer"),
        [
            "developer",
            "gate_implementation",
            "join_dev_qa",
            "oracle_review",
            "paired_verify",
        ]
    );
    assert_eq!(
        repeated("gate_tests", "qa"),
        [
            "gate_implementation",
            "gate_tests",
            "join_dev_qa",
            "oracle_review",
            "paired_verify",
            "qa",
        ]
    );
    assert_eq!(
        repeated("ci_gate", "developer"),
        [
            "ci",
            "ci_gate",
            "developer",
            "gate_implementation",
            "gate_tests",
            "join_dev_qa",
            "oracle_review",
            "paired_verify",
        ]
    );
}

fn finding(kind: &str, severity: FindingSeverity, responsible: Option<Responsible>) -> FindingLite {
    FindingLite {
        kind: kind.into(),
        severity,
        responsible,
    }
}

fn blocking(responsible: Option<Responsible>) -> FindingLite {
    finding("defect", FindingSeverity::Blocking, responsible)
}

#[test]
fn classify_table() {
    use Classification::{Ambiguous, Category, Pass};
    use ExitKind::{CompileError, InfraError, MissingToolchain, Ok as Passed, TestFailed, Timeout};
    use VerdictInput::{Failing, Missing, Passing, Stale};
    let developer = || blocking(Some(Responsible::Developer));
    let qa = || blocking(Some(Responsible::Qa));

    // A missing or stale verdict wins over everything else.
    for verdict in [Missing, Stale] {
        assert_eq!(
            classify(verdict, &[], &[]),
            Ambiguous("stale_or_missing_verdict")
        );
        assert_eq!(
            classify(verdict, &[InfraError], &[developer()]),
            Ambiguous("stale_or_missing_verdict")
        );
    }

    // An environment exit wins over the findings.
    for exit in [InfraError, Timeout, MissingToolchain] {
        for verdict in [Passing, Failing] {
            assert_eq!(
                classify(verdict, &[Passed, exit], &[developer(), blocking(None)]),
                Category(FailureCategory::Environment),
                "{exit:?}"
            );
        }
    }

    // Findings that all name one responsible give its category, whatever the verdict says.
    for (responsible, category) in [
        (Responsible::Developer, FailureCategory::Implementation),
        (Responsible::Qa, FailureCategory::Qa),
        (Responsible::Environment, FailureCategory::Environment),
        (Responsible::Requirement, FailureCategory::Requirement),
    ] {
        let findings = [blocking(Some(responsible)), blocking(Some(responsible))];
        for verdict in [Passing, Failing] {
            assert_eq!(
                classify(verdict, &[TestFailed], &findings),
                Category(category),
                "{responsible:?}"
            );
        }
    }

    assert_eq!(
        classify(Failing, &[TestFailed], &[developer(), qa()]),
        Ambiguous("conflicting_responsibility")
    );
    assert_eq!(
        classify(Passing, &[Passed], &[qa(), developer()]),
        Ambiguous("conflicting_responsibility")
    );
    for findings in [
        vec![blocking(None)],
        vec![developer(), blocking(None)],
        vec![blocking(None), developer(), qa()],
    ] {
        assert_eq!(
            classify(Failing, &[TestFailed], &findings),
            Ambiguous("unattributed_finding")
        );
    }
    for exit in [TestFailed, CompileError] {
        assert_eq!(
            classify(Failing, &[exit], &[]),
            Ambiguous("unattributed_failure")
        );
    }
    assert_eq!(classify(Passing, &[Passed], &[]), Pass);
    assert_eq!(classify(Passing, &[], &[]), Pass);

    // Only blocking findings count.
    for severity in [FindingSeverity::Info, FindingSeverity::Warning] {
        let minor = || finding("style", severity, Some(Responsible::Qa));
        assert_eq!(classify(Passing, &[Passed], &[minor()]), Pass);
        assert_eq!(
            classify(Failing, &[TestFailed], &[minor()]),
            Ambiguous("unattributed_failure")
        );
        assert_eq!(
            classify(Failing, &[TestFailed], &[minor(), developer()]),
            Category(FailureCategory::Implementation)
        );
    }

    // Scope findings are handled by the gate, not by the classification.
    for kind in ["out_of_scope", "scope_change_requested"] {
        let scope = || finding(kind, FindingSeverity::Blocking, None);
        assert_eq!(classify(Passing, &[Passed], &[scope()]), Pass, "{kind}");
        assert_eq!(
            classify(Failing, &[TestFailed], &[scope(), developer()]),
            Category(FailureCategory::Implementation),
            "{kind}"
        );
    }
}

fn facts(classification: Classification) -> GateFacts {
    GateFacts {
        scope_change: false,
        classification,
        qa_review_approved: false,
        ci: None,
    }
}

fn rejected(reason: &str) -> StepResult {
    StepResult::Rejected {
        reason: reason.into(),
    }
}

fn gate_failed(reason: &str) -> StepResult {
    StepResult::GateFailed {
        reason: reason.into(),
    }
}

/// One row of the gate table: the facts, then the result, route, category and finding.
#[track_caller]
fn row(
    gate: Gate,
    facts: GateFacts,
    result: StepResult,
    route: Route,
    category: Option<FailureCategory>,
    finding: Option<&str>,
) {
    let decision = decide_gate(gate, &facts);
    assert_eq!(decision.result, result, "result at {gate:?}");
    assert_eq!(decision.route, route, "route at {gate:?}");
    assert_eq!(decision.category, category, "category at {gate:?}");
    assert_eq!(decision.finding, finding, "finding at {gate:?}");
    // The stored route alone gives the result and the finding back.
    assert_eq!(decision.route.result(), result);
    assert_eq!(decision.route.finding(), finding);
}

fn every_classification() -> Vec<Classification> {
    use Classification::{Ambiguous, Category, Pass};
    vec![
        Pass,
        Category(FailureCategory::Implementation),
        Category(FailureCategory::Qa),
        Category(FailureCategory::Environment),
        Category(FailureCategory::Requirement),
        Ambiguous("unattributed_failure"),
    ]
}

#[test]
fn gate_table() {
    use Classification::{Ambiguous, Category, Pass};
    use FailureCategory::{Environment, Implementation, Qa, Requirement};

    for gate in [Gate::Implementation, Gate::Tests] {
        for classification in every_classification() {
            let facts = GateFacts {
                scope_change: true,
                qa_review_approved: true,
                ..facts(classification)
            };
            row(
                gate,
                facts,
                rejected("scope_change_requested"),
                Route::BlockedScopeChange,
                None,
                Some("scope_change_requested"),
            );
        }
        row(
            gate,
            facts(Category(Requirement)),
            rejected("requirement_change_needed"),
            Route::BlockedRequirement,
            Some(Requirement),
            Some("requirement_change_needed"),
        );
        row(
            gate,
            facts(Category(Environment)),
            rejected("environment_limit"),
            Route::BlockedEnvironment,
            Some(Environment),
            Some("environment_limit"),
        );
        row(
            gate,
            facts(Ambiguous("conflicting_responsibility")),
            rejected("ambiguous_classification"),
            Route::BlockedAmbiguous,
            None,
            Some("ambiguous_classification"),
        );
    }

    let implementation = Gate::Implementation;
    row(
        implementation,
        facts(Category(Implementation)),
        gate_failed("developer"),
        Route::Developer,
        Some(Implementation),
        None,
    );
    row(
        implementation,
        facts(Category(Qa)),
        StepResult::GatePassed,
        Route::Pass,
        Some(Qa),
        None,
    );
    row(
        implementation,
        facts(Pass),
        StepResult::GatePassed,
        Route::Pass,
        None,
        None,
    );

    let reviewed = GateFacts {
        qa_review_approved: true,
        ..facts(Category(Qa))
    };
    row(
        Gate::Tests,
        reviewed,
        gate_failed("qa"),
        Route::Qa,
        Some(Qa),
        None,
    );
    row(
        Gate::Tests,
        facts(Category(Qa)),
        rejected("qa_review_missing"),
        Route::BlockedQaReview,
        Some(Qa),
        Some("qa_review_missing"),
    );
    row(
        Gate::Tests,
        facts(Pass),
        StepResult::GatePassed,
        Route::Pass,
        None,
        None,
    );
    row(
        Gate::Tests,
        facts(Category(Implementation)),
        rejected("ambiguous_classification"),
        Route::BlockedAmbiguous,
        Some(Implementation),
        Some("ambiguous_classification"),
    );

    // The CI gate looks at the CI conclusion only, and records no category.
    for classification in every_classification() {
        for scope_change in [false, true] {
            let ci = |conclusion| GateFacts {
                scope_change,
                ci: conclusion,
                ..facts(classification.clone())
            };
            row(
                Gate::Ci,
                ci(Some(CiConclusion::Success)),
                StepResult::GatePassed,
                Route::Pass,
                None,
                None,
            );
            row(
                Gate::Ci,
                ci(Some(CiConclusion::Failure)),
                gate_failed("ci_failed"),
                Route::CiDeveloper,
                None,
                Some("ci_failed"),
            );
            row(
                Gate::Ci,
                ci(None),
                rejected("ci_not_concluded"),
                Route::BlockedCi,
                None,
                Some("ci_not_concluded"),
            );
        }
    }
}

#[test]
fn route_and_category_column_values() {
    let routes = [
        (Route::Pass, "pass", StepResult::GatePassed, None),
        (
            Route::Developer,
            "developer",
            gate_failed("developer"),
            None,
        ),
        (Route::Qa, "qa", gate_failed("qa"), None),
        (
            Route::CiDeveloper,
            "ci_developer",
            gate_failed("ci_failed"),
            Some("ci_failed"),
        ),
        (
            Route::BlockedRequirement,
            "blocked_requirement",
            rejected("requirement_change_needed"),
            Some("requirement_change_needed"),
        ),
        (
            Route::BlockedAmbiguous,
            "blocked_ambiguous",
            rejected("ambiguous_classification"),
            Some("ambiguous_classification"),
        ),
        (
            Route::BlockedQaReview,
            "blocked_qa_review",
            rejected("qa_review_missing"),
            Some("qa_review_missing"),
        ),
        (
            Route::BlockedEnvironment,
            "blocked_environment",
            rejected("environment_limit"),
            Some("environment_limit"),
        ),
        (
            Route::BlockedScopeChange,
            "blocked_scope_change",
            rejected("scope_change_requested"),
            Some("scope_change_requested"),
        ),
        (
            Route::BlockedBudget,
            "blocked_budget",
            rejected("budget_exhausted"),
            None,
        ),
        (
            Route::BlockedCi,
            "blocked_ci",
            rejected("ci_not_concluded"),
            Some("ci_not_concluded"),
        ),
    ];
    for (route, column, result, finding) in routes {
        assert_eq!(route.as_str(), column);
        assert_eq!(route.result(), result, "{column}");
        assert_eq!(route.finding(), finding, "{column}");
    }
    for (category, column) in [
        (FailureCategory::Implementation, "implementation"),
        (FailureCategory::Qa, "qa"),
        (FailureCategory::Environment, "environment"),
        (FailureCategory::Requirement, "requirement"),
    ] {
        assert_eq!(category.as_str(), column);
    }
}

/// A file can hold an encoded token wrapped and indented, as YAML and PEM blocks are.
#[test]
fn a_wrapped_and_indented_encoded_token_is_found() {
    let attempt = AttemptId::from_uuid(Uuid::from_u128(0x0193_0000_0000_7000_8000_0000_0000_0001));
    let token = format!("v1.{attempt}.7.1800000000.c2lnbmF0dXJl");
    for separator in ["\n    ", "\r\n\t\t", "\n \t ", " "] {
        for prefix in ["", "a", "ab"] {
            let plain = format!("{prefix}{token} and more");
            for encoded in [STANDARD.encode(&plain), URL_SAFE.encode(&plain)] {
                let wrapped: Vec<u8> = encoded
                    .as_bytes()
                    .chunks(16)
                    .flat_map(|line| [separator.as_bytes(), line].concat())
                    .collect();
                assert!(
                    holds_attempt_token(&wrapped, &[attempt]),
                    "{separator:?} {prefix:?}"
                );
            }
        }
    }
}
