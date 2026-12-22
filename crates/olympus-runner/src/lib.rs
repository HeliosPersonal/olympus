//! The entrypoint of an agent Job: the flow on ports.

mod credentials;
mod job;

pub use job::{EntrypointSettings, JobError, JobPorts, run_job, write_termination};
