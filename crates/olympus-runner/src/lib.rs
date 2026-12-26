//! The entrypoint of an agent Job: the flow on ports.

mod check_report;
mod job;
mod oauth_token;

pub use check_report::{fetch_bundle, read_check_spec, upload_report};

pub use job::{
    EntrypointSettings, JobError, JobPorts, read_envelope, report_error, run_job, write_termination,
};
pub use oauth_token::oauth_token;
