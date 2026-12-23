//! What the authoritative state of the provider says about a write with an unknown outcome.

use chrono::{DateTime, SecondsFormat, TimeDelta, Utc};

use super::operation::Operation;

/// Why a key is blocked for good.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockReason {
    ExternalStateDiverged,
    PayloadChanged,
    WrongTarget,
    ReconcileUnverifiable,
}

impl BlockReason {
    pub const ALL: [Self; 4] = [
        Self::ExternalStateDiverged,
        Self::PayloadChanged,
        Self::WrongTarget,
        Self::ReconcileUnverifiable,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::ExternalStateDiverged => "external_state_diverged",
            Self::PayloadChanged => "payload_changed",
            Self::WrongTarget => "wrong_target",
            Self::ReconcileUnverifiable => "reconcile_unverifiable",
        }
    }
}

/// A pull request as the provider holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservedPull {
    pub base_ref: String,
    pub title: String,
    pub body: String,
    pub updated_at: DateTime<Utc>,
}

/// The target of a write as it was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Observed {
    Branch(Option<String>),
    Pull(Option<ObservedPull>),
    Run(Option<u64>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Judgement {
    Applied,
    NotApplied,
    Blocked(BlockReason),
}

/// Writes of one key before it is blocked.
pub const MAX_SENDS: i32 = 2;
/// How long after an unknown outcome the provider is read.
pub const SETTLE_AFTER: TimeDelta = TimeDelta::seconds(60);
/// How long before an executor counts as stopped.
pub const ABANDONED_AFTER: TimeDelta = TimeDelta::seconds(300);

const ABSENT: &str = "absent";
const NO_PULL_REQUEST: &str = "no-pull-request";

fn revision_of(updated_at: DateTime<Utc>) -> String {
    updated_at.to_rfc3339_opts(SecondsFormat::Micros, true)
}

/// The revision that is reserved before the write. Empty when the observation does not fit.
pub fn expected_revision(operation: &Operation, observed: &Observed) -> String {
    match (operation, observed) {
        (Operation::GitPush { .. }, Observed::Branch(head)) => {
            head.clone().unwrap_or_else(|| ABSENT.to_owned())
        }
        (Operation::PrOpen { .. }, Observed::Pull(_)) => NO_PULL_REQUEST.to_owned(),
        (Operation::PrUpdate { .. }, Observed::Pull(Some(pull))) => revision_of(pull.updated_at),
        (Operation::CiStart { head_sha, .. }, Observed::Run(_)) => head_sha.clone(),
        _ => String::new(),
    }
}

/// Whether the operation is applied, may be sent, or must not be sent.
pub fn judge(
    operation: &Operation,
    expected: &str,
    dispatch_count: i32,
    observed: &Observed,
) -> Judgement {
    use BlockReason::{ExternalStateDiverged, PayloadChanged, ReconcileUnverifiable, WrongTarget};
    use Judgement::{Applied, Blocked, NotApplied};

    let judgement = match (operation, observed) {
        (Operation::GitPush { head_sha }, Observed::Branch(head)) => {
            if head.as_ref() == Some(head_sha) {
                Applied
            } else if head.as_deref().unwrap_or(ABSENT) == expected {
                NotApplied
            } else {
                Blocked(ExternalStateDiverged)
            }
        }
        (Operation::PrOpen { .. }, Observed::Pull(None)) => NotApplied,
        (Operation::PrOpen { base, title, body }, Observed::Pull(Some(pull))) => {
            // A pull request that exists before the first send is not one of this key.
            if dispatch_count == 0 || pull.base_ref != *base {
                Blocked(WrongTarget)
            } else if pull.title != *title || pull.body != *body {
                Blocked(PayloadChanged)
            } else {
                Applied
            }
        }
        (Operation::PrUpdate { title, body, .. }, Observed::Pull(Some(pull))) => {
            let holds = |given: &Option<String>, stored: &str| {
                given.as_deref().is_none_or(|given| given == stored)
            };
            if holds(title, &pull.title) && holds(body, &pull.body) {
                Applied
            } else if revision_of(pull.updated_at) == expected {
                NotApplied
            } else {
                Blocked(ExternalStateDiverged)
            }
        }
        (Operation::CiStart { .. }, Observed::Run(run)) => match run {
            Some(_) => Applied,
            None => NotApplied,
        },
        _ => Blocked(ReconcileUnverifiable),
    };
    if judgement == NotApplied && dispatch_count >= MAX_SENDS {
        return Blocked(ReconcileUnverifiable);
    }
    judgement
}
