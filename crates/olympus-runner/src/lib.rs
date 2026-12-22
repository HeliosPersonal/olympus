//! The entrypoint of an agent Job: the flow on ports.

mod job;
mod oauth_token;

pub use job::{
    EntrypointSettings, JobError, JobPorts, read_envelope, report_error, run_job, write_termination,
};
pub use oauth_token::oauth_token;
