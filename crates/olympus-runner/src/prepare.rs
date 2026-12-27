//! The first container of an isolated agent Job: the workspace at the start revision and the
//! inputs.

use olympus_app::agent::ports::{AgentApi, JobWorkspace};
use olympus_domain::{agent_contract::validate_envelope, clock::SharedClock, redact::Redactor};

use crate::job::{
    EntrypointSettings, JobError, download_inputs, finish, prepare_repo, read_envelope,
};

/// Fills the workspace and returns the exit code.
pub async fn run_prepare(
    settings: &EntrypointSettings,
    api: &dyn AgentApi,
    workspace: &dyn JobWorkspace,
    redactor: &Redactor,
    clock: &SharedClock,
) -> i32 {
    let ended = async {
        let env = read_envelope(&settings.envelope_path).await?;
        validate_envelope(&env, clock.now()).map_err(JobError::EnvelopeInvalid)?;
        let repo = settings.workdir.join("repo");
        let start = env.resume_sha.as_deref().unwrap_or(&env.source_revision);
        prepare_repo(settings, api, workspace, &env, &repo, start).await?;
        download_inputs(api, &env, &repo).await?;
        Ok(None)
    };
    finish(&settings.termination_log, redactor, ended.await).await
}
