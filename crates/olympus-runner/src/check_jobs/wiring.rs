//! `olympus-runner fetch|checks|report`: the three containers of a check Job.

use std::path::PathBuf;

use olympus_domain::redact::{Redactor, SecretRegistry};
use olympus_integrations::agent::{
    checks::run_checks,
    http_api::{AttemptScope, HttpAgentApi},
};
use olympus_platform::{clock::SystemClock, telemetry};
use olympus_runner::{JobError, fetch_bundle, read_check_spec, upload_report};

use crate::wiring::{CONFIGURATION, Env, Flags, SERVICE, absolute, exit_status, flags, usage};

const FETCH_FLAGS: [&str; 4] = ["--envelope", "--workdir", "--api-url", "--token-file"];
const CHECK_FLAGS: [&str; 2] = ["--envelope", "--workdir"];

async fn api(
    flags: &Flags,
    scope: AttemptScope,
    registry: &SecretRegistry,
) -> Result<HttpAgentApi, JobError> {
    let (Some(url), Some(file)) = (flags.get("--api-url"), flags.get("--token-file")) else {
        return Err(JobError::NoAgentApi);
    };
    let token = tokio::fs::read_to_string(file)
        .await
        .map_err(|error| JobError::Io(format!("the token file: {error}")))?;
    let token = token.trim();
    registry.register("agent_token", token);
    if !registry.found_in(token.as_bytes()) {
        return Err(JobError::Credential);
    }
    HttpAgentApi::new(url, token.to_owned(), scope).map_err(|error| JobError::Io(error.to_string()))
}

async fn step(
    command: &str,
    flags: &Flags,
    envelope: PathBuf,
    workdir: PathBuf,
    env: &Env,
    registry: &SecretRegistry,
) -> Result<(), JobError> {
    let spec = read_check_spec(&envelope).await?;
    if command == "checks" {
        return run_checks(&spec, &workdir, env, &SystemClock)
            .await
            .map_err(|error| JobError::Io(error.to_string()));
    }
    let scope = AttemptScope {
        project_id: spec.project_id,
        run_id: spec.run_id,
        step_id: spec.step_id,
        attempt_id: spec.attempt_id,
    };
    let api = api(flags, scope, registry).await?;
    if command == "fetch" {
        fetch_bundle(&api, &spec, &workdir).await
    } else {
        upload_report(&api, &workdir).await
    }
}

pub(crate) async fn run(command: &str, args: &[String], env: Env) -> u8 {
    let _telemetry = telemetry::init_tracing(SERVICE);
    let known: &[&str] = if command == "checks" {
        &CHECK_FLAGS
    } else {
        &FETCH_FLAGS
    };
    let arguments = flags(args, known).and_then(|flags| {
        let envelope = flags
            .get("--envelope")
            .ok_or_else(|| usage("--envelope is required"))?;
        let envelope = absolute(envelope)?;
        let workdir = absolute(flags.get("--workdir").map_or("/work", String::as_str))?;
        Ok((flags, envelope, workdir))
    });
    let (flags, envelope, workdir) = match arguments {
        Ok(arguments) => arguments,
        Err(error) => {
            tracing::error!(%error, "invalid arguments");
            return CONFIGURATION;
        }
    };
    let registry = std::sync::Arc::new(SecretRegistry::new());
    let done = step(command, &flags, envelope, workdir, &env, &registry).await;
    let Err(error) = done else { return 0 };
    let redactor = Redactor { registry };
    let detail = redactor.redact(
        olympus_domain::redact::Surface::Transcript,
        &error.to_string(),
    );
    tracing::error!(command, error = %detail, "the check Job failed");
    exit_status(error.exit_code())
}
