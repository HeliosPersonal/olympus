//! What the state of a Job and its pod means for the attempt.

use chrono::{DateTime, Duration, Utc};

use crate::{
    agent_contract::{AdapterFailure, ConfigProblem},
    workflow::{failure::FailureClass, step_result::StepResult},
};

/// How long an image pull may keep failing.
const PULL_PATIENCE: Duration = Duration::seconds(120);
/// How long a Job may be without a pod.
const POD_PATIENCE: Duration = Duration::seconds(60);
const MAX_QUOTA_WAIT: Duration = Duration::days(7);
const SUBJECT: &str = "agent job";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobCondition {
    Complete,
    Failed { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Terminated {
    pub exit_code: i32,
    pub reason: Option<String>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PodObservation {
    pub created_at: DateTime<Utc>,
    pub evicted: bool,
    pub waiting_reason: Option<String>,
    pub terminated: Option<Terminated>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobObservation {
    pub created_at: DateTime<Utc>,
    pub condition: Option<JobCondition>,
    /// The newest pod.
    pub pod: Option<PodObservation>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttemptOutcome {
    Succeeded,
    Adapter(AdapterFailure),
    Evicted,
    OutOfMemory,
    ImagePullFailed,
    DeadlineExceeded,
    PodMissing,
    LeaseLost,
    ClusterUnavailable,
    Rejected,
    Deleted,
}

impl AttemptOutcome {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Succeeded => "succeeded",
            Self::Adapter(failure) => failure.label(),
            Self::Evicted => "evicted",
            Self::OutOfMemory => "out_of_memory",
            Self::ImagePullFailed => "image_pull_failed",
            Self::DeadlineExceeded => "deadline_exceeded",
            Self::PodMissing => "pod_missing",
            Self::LeaseLost => "lease_lost",
            Self::ClusterUnavailable => "cluster_unavailable",
            Self::Rejected => "rejected",
            Self::Deleted => "deleted",
        }
    }

    /// `None` only for `Succeeded`.
    pub fn failure_class(&self) -> Option<FailureClass> {
        match self {
            Self::Succeeded => None,
            Self::Adapter(failure) => Some(failure.failure_class()),
            Self::OutOfMemory | Self::Rejected => Some(FailureClass::Permanent),
            Self::Evicted
            | Self::ImagePullFailed
            | Self::DeadlineExceeded
            | Self::PodMissing
            | Self::LeaseLost
            | Self::ClusterUnavailable
            | Self::Deleted => Some(FailureClass::Transient),
        }
    }

    pub fn step_result(&self) -> StepResult {
        match self.failure_class() {
            None => StepResult::Succeeded,
            Some(class) => StepResult::Failed {
                class,
                message: format!("{SUBJECT}: {}", self.label()),
            },
        }
    }
}

/// `None` while the Job still runs.
pub fn classify(observed: Option<&JobObservation>, now: DateTime<Utc>) -> Option<AttemptOutcome> {
    let Some(job) = observed else {
        return Some(AttemptOutcome::PodMissing);
    };
    let failed = match &job.condition {
        Some(JobCondition::Complete) => return Some(AttemptOutcome::Succeeded),
        Some(JobCondition::Failed { reason }) if reason == "DeadlineExceeded" => {
            return Some(AttemptOutcome::DeadlineExceeded);
        }
        Some(JobCondition::Failed { .. }) => true,
        None => false,
    };
    let Some(pod) = &job.pod else {
        let overdue = now - job.created_at >= POD_PATIENCE;
        return (failed || overdue).then_some(AttemptOutcome::PodMissing);
    };
    if pod.evicted {
        return Some(AttemptOutcome::Evicted);
    }
    if let Some(terminated) = &pod.terminated {
        if terminated.reason.as_deref() == Some("OOMKilled") {
            return Some(AttemptOutcome::OutOfMemory);
        }
        if terminated.exit_code != 0 {
            return Some(AttemptOutcome::Adapter(exit_failure(terminated, now)));
        }
    }
    let pull_failed = match pod.waiting_reason.as_deref() {
        Some("InvalidImageName") => true,
        Some("ErrImagePull" | "ImagePullBackOff") => now - pod.created_at >= PULL_PATIENCE,
        _ => false,
    };
    if pull_failed {
        return Some(AttemptOutcome::ImagePullFailed);
    }
    // A pod that the kubelet refused has no container status, and its Job has ended all the same.
    failed.then(|| AttemptOutcome::Adapter(AdapterFailure::Execution(SUBJECT.to_owned())))
}

/// The failure behind an exit code of `olympus-runner`.
fn exit_failure(terminated: &Terminated, now: DateTime<Utc>) -> AdapterFailure {
    match terminated.exit_code {
        10 => AdapterFailure::AuthExpired,
        11 => AdapterFailure::QuotaExhausted {
            reset_at: terminated
                .message
                .as_deref()
                .and_then(|message| reset_at(message, now)),
        },
        12 => AdapterFailure::InvalidOutput(SUBJECT.to_owned()),
        13 => AdapterFailure::Configuration(ConfigProblem::Invalid("job")),
        14 => AdapterFailure::Timeout,
        15 => AdapterFailure::TurnLimit,
        _ => AdapterFailure::Execution(SUBJECT.to_owned()),
    }
}

/// The pod writes the message, so only a plausible time is believed.
fn reset_at(message: &str, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let message: serde_json::Value = serde_json::from_str(message).ok()?;
    let reset = DateTime::parse_from_rfc3339(message.get("reset_at")?.as_str()?).ok()?;
    let reset = reset.with_timezone(&Utc);
    (reset > now && reset <= now + MAX_QUOTA_WAIT).then_some(reset)
}
