//! What each gate of the agent delivery workflow decides.

use super::{BUDGET_EXHAUSTED, Classification, FailureCategory};
use crate::workflow::step_result::StepResult;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    Implementation,
    Tests,
    Ci,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CiConclusion {
    Success,
    Failure,
}

/// Where a gate sends the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    Pass,
    Developer,
    Qa,
    CiDeveloper,
    BlockedRequirement,
    BlockedAmbiguous,
    BlockedQaReview,
    BlockedEnvironment,
    BlockedScopeChange,
    BlockedBudget,
    BlockedCi,
}

impl Route {
    /// The value of the `route` column.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Developer => "developer",
            Self::Qa => "qa",
            Self::CiDeveloper => "ci_developer",
            Self::BlockedRequirement => "blocked_requirement",
            Self::BlockedAmbiguous => "blocked_ambiguous",
            Self::BlockedQaReview => "blocked_qa_review",
            Self::BlockedEnvironment => "blocked_environment",
            Self::BlockedScopeChange => "blocked_scope_change",
            Self::BlockedBudget => "blocked_budget",
            Self::BlockedCi => "blocked_ci",
        }
    }

    /// The route of a value of the `route` column.
    pub fn from_column(value: &str) -> Option<Self> {
        [
            Self::Pass,
            Self::Developer,
            Self::Qa,
            Self::CiDeveloper,
            Self::BlockedRequirement,
            Self::BlockedAmbiguous,
            Self::BlockedQaReview,
            Self::BlockedEnvironment,
            Self::BlockedScopeChange,
            Self::BlockedBudget,
            Self::BlockedCi,
        ]
        .into_iter()
        .find(|route| route.as_str() == value)
    }

    /// The result of the gate step.
    pub fn result(self) -> StepResult {
        let rejected = |reason: &str| StepResult::Rejected {
            reason: reason.into(),
        };
        let failed = |reason: &str| StepResult::GateFailed {
            reason: reason.into(),
        };
        match self {
            Self::Pass => StepResult::GatePassed,
            Self::Developer | Self::Qa => failed(self.as_str()),
            Self::CiDeveloper => failed("ci_failed"),
            Self::BlockedRequirement => rejected("requirement_change_needed"),
            Self::BlockedAmbiguous => rejected("ambiguous_classification"),
            Self::BlockedQaReview => rejected("qa_review_missing"),
            Self::BlockedEnvironment => rejected("environment_limit"),
            Self::BlockedScopeChange => rejected("scope_change_requested"),
            Self::BlockedBudget => rejected(BUDGET_EXHAUSTED),
            Self::BlockedCi => rejected("ci_not_concluded"),
        }
    }

    /// The kind of the finding that the gate records, when it records one.
    pub fn finding(self) -> Option<&'static str> {
        match self {
            Self::Pass | Self::Developer | Self::Qa | Self::BlockedBudget => None,
            Self::CiDeveloper => Some("ci_failed"),
            Self::BlockedRequirement => Some("requirement_change_needed"),
            Self::BlockedAmbiguous => Some("ambiguous_classification"),
            Self::BlockedQaReview => Some("qa_review_missing"),
            Self::BlockedEnvironment => Some("environment_limit"),
            Self::BlockedScopeChange => Some("scope_change_requested"),
            Self::BlockedCi => Some("ci_not_concluded"),
        }
    }
}

/// What a gate knows when it decides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateFacts {
    pub scope_change: bool,
    pub classification: Classification,
    pub qa_review_approved: bool,
    pub ci: Option<CiConclusion>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateDecision {
    pub result: StepResult,
    pub route: Route,
    pub category: Option<FailureCategory>,
    pub finding: Option<&'static str>,
}

/// The CI gate looks at the CI conclusion only; the other two at the scope and the
/// classification, and record the category of the latter.
pub fn decide_gate(gate: Gate, facts: &GateFacts) -> GateDecision {
    let route = match gate {
        Gate::Ci => match facts.ci {
            Some(CiConclusion::Success) => Route::Pass,
            Some(CiConclusion::Failure) => Route::CiDeveloper,
            None => Route::BlockedCi,
        },
        Gate::Implementation | Gate::Tests => review_route(gate, facts),
    };
    let category = match facts.classification {
        Classification::Category(category)
            if gate != Gate::Ci && route != Route::BlockedScopeChange =>
        {
            Some(category)
        }
        _ => None,
    };
    GateDecision {
        result: route.result(),
        route,
        category,
        finding: route.finding(),
    }
}

fn review_route(gate: Gate, facts: &GateFacts) -> Route {
    use Classification::{Ambiguous, Category, Pass};
    use FailureCategory::{Environment, Implementation, Qa, Requirement};

    if facts.scope_change {
        return Route::BlockedScopeChange;
    }
    let tests = gate == Gate::Tests;
    match facts.classification {
        Category(Requirement) => Route::BlockedRequirement,
        Category(Environment) => Route::BlockedEnvironment,
        Ambiguous(_) => Route::BlockedAmbiguous,
        // The Developer gate runs first, so this cannot be left to the tests gate.
        Category(Implementation) if tests => Route::BlockedAmbiguous,
        Category(Implementation) => Route::Developer,
        Category(Qa) if !tests => Route::Pass,
        Category(Qa) if facts.qa_review_approved => Route::Qa,
        Category(Qa) => Route::BlockedQaReview,
        Pass => Route::Pass,
    }
}
