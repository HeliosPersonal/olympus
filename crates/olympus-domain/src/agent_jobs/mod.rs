//! Rules of the isolated Kubernetes Job that runs one agent attempt.

mod grant;
mod names;
mod outcome;

pub use grant::{Grant, JobDenied, JobIds, MAX_ENVELOPE_BYTES, authorize, is_allowed_host_pattern};
pub use names::{
    active_deadline_seconds, attempt_secret_name, is_namespace, is_pinned_image, job_name,
    operation_key, token_expiry,
};
pub use outcome::{
    AttemptOutcome, JobCondition, JobObservation, PodObservation, Terminated, classify,
};
