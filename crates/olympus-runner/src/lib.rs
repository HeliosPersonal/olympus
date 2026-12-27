//! The entrypoint of an agent Job: the flow on ports.

mod check_report;
mod job;
mod oauth_token;
mod prepare;
mod publish;
mod session;

pub use check_report::{fetch_bundle, read_check_spec, upload_report};

pub use job::{
    EntrypointSettings, JobError, JobPorts, PublishPorts, read_envelope, report_error, run_job,
    write_termination,
};
pub use oauth_token::oauth_token;
pub use prepare::run_prepare;
pub use publish::{PublishSettings, run_publish};
pub use session::{SessionSettings, run_session, write_mcp_config};
