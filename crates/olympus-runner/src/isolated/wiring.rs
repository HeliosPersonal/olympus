//! The adapters of the five commands of an isolated agent Job.

use std::{io, path::Path, sync::Arc};

use olympus_app::agent::execute::ExecutionPorts;
use olympus_domain::{
    clock::SharedClock,
    redact::{Redactor, SecretRegistry},
};
use olympus_integrations::agent::{
    GitJobWorkspace, TracingSpanSink,
    sandbox::{SandboxFiles, mcp, server},
};
use olympus_platform::{clock::SystemClock, telemetry};
use olympus_runner::{
    JobError, PublishPorts, PublishSettings, SessionSettings, oauth_token, read_envelope,
    report_error, run_prepare, run_publish, run_session, write_mcp_config,
};
use tokio::{
    io::BufReader,
    signal::unix::{SignalKind, signal},
};

use crate::wiring::{
    CONFIGURATION, Env, Flags, SERVICE, UsageError, absolute, agent_api, client, exit_status,
    flags, invalid_arguments, job_settings, run_arguments,
};

const SOCKET: &str = "/exchange/sandbox.sock";
const OUTBOX: &str = "/outbox";
const PREPARE_FLAGS: [&str; 6] = [
    "--envelope",
    "--workdir",
    "--termination-log",
    "--api-dir",
    "--api-url",
    "--token-file",
];
const PUBLISH_FLAGS: [&str; 7] = [
    "--envelope",
    "--workdir",
    "--termination-log",
    "--api-dir",
    "--api-url",
    "--token-file",
    "--outbox",
];
const SESSION_FLAGS: [&str; 12] = [
    "--envelope",
    "--workdir",
    "--credentials",
    "--home",
    "--termination-log",
    "--api-dir",
    "--api-url",
    "--token-file",
    "--replay",
    "--case",
    "--socket",
    "--outbox",
];

fn path_flag(flags: &Flags, name: &str, default: &str) -> Result<std::path::PathBuf, UsageError> {
    absolute(flags.get(name).map_or(default, String::as_str))
}

fn search_path(env: &Env) -> Option<String> {
    env.iter()
        .find(|(name, _)| name == "PATH")
        .map(|(_, value)| value.clone())
}

fn redactor(registry: &Arc<SecretRegistry>) -> Redactor {
    Redactor {
        registry: registry.clone(),
    }
}

async fn prepare(args: &[String], env: Env) -> u8 {
    let parsed = flags(args, &PREPARE_FLAGS).and_then(|flags| Ok((job_settings(&flags)?, flags)));
    let (settings, flags) = match parsed {
        Ok(parsed) => parsed,
        Err(error) => return invalid_arguments(args, &error).await,
    };
    let registry = Arc::new(SecretRegistry::new());
    let redactor = redactor(&registry);
    let api = match agent_api(&flags, &settings.envelope_path, &registry).await {
        Ok(api) => api,
        Err(error) => {
            let log = &settings.termination_log;
            return exit_status(report_error(log, &redactor, &error).await);
        }
    };
    let workspace = GitJobWorkspace::default().with_search_path(search_path(&env));
    let clock: SharedClock = Arc::new(SystemClock);
    exit_status(run_prepare(&settings, &*api, &workspace, &redactor, &clock).await)
}

async fn publish(args: &[String], env: Env) -> u8 {
    let parsed = flags(args, &PUBLISH_FLAGS).and_then(|flags| {
        let settings = PublishSettings {
            job: job_settings(&flags)?,
            outbox: path_flag(&flags, "--outbox", OUTBOX)?,
            scratch: std::env::temp_dir().join(format!("{SERVICE}-{}", uuid::Uuid::now_v7())),
        };
        Ok((settings, flags))
    });
    let (settings, flags) = match parsed {
        Ok(parsed) => parsed,
        Err(error) => return invalid_arguments(args, &error).await,
    };
    let registry = Arc::new(SecretRegistry::new());
    let redactor = redactor(&registry);
    let api = match agent_api(&flags, &settings.job.envelope_path, &registry).await {
        Ok(api) => api,
        Err(error) => {
            let log = &settings.job.termination_log;
            return exit_status(report_error(log, &redactor, &error).await);
        }
    };
    let ports = PublishPorts {
        api,
        workspace: Arc::new(GitJobWorkspace::default().with_search_path(search_path(&env))),
        redactor,
        registry,
    };
    exit_status(run_publish(&settings, &ports).await)
}

async fn session(args: &[String], env: Env) -> u8 {
    let parsed = run_arguments(args, &env, &SESSION_FLAGS).and_then(|arguments| {
        let socket = path_flag(&arguments.flags, "--socket", SOCKET)?;
        let outbox = path_flag(&arguments.flags, "--outbox", OUTBOX)?;
        Ok((arguments, socket, outbox))
    });
    let (arguments, socket, outbox) = match parsed {
        Ok(parsed) => parsed,
        Err(error) => return invalid_arguments(args, &error).await,
    };
    let registry = Arc::new(SecretRegistry::new());
    let redactor = redactor(&registry);
    let config = arguments.home.join("mcp.json");
    let prepared = async {
        let envelope = &arguments.settings.envelope_path;
        let api = agent_api(&arguments.flags, envelope, &registry).await?;
        let token = oauth_token(&arguments.credentials_dir, &registry).await?;
        let runner = std::env::current_exe()
            .map_err(|error| JobError::Io(format!("the runner path: {error}")))?;
        write_mcp_config(
            &config,
            &runner,
            &socket,
            envelope,
            &arguments.credentials_dir,
        )
        .await?;
        Ok((api, token))
    };
    let (api, token) = match prepared.await {
        Ok(prepared) => prepared,
        Err(error) => {
            let log = &arguments.settings.termination_log;
            return exit_status(report_error(log, &redactor, &error).await);
        }
    };
    let clock: SharedClock = Arc::new(SystemClock);
    let mut env = env;
    env.retain(|(name, _)| name != "HOME");
    env.push((
        "HOME".to_owned(),
        arguments.home.to_string_lossy().into_owned(),
    ));
    let state = arguments.home.join("state");
    let sandbox = Arc::new(SandboxFiles { socket });
    let client = client(arguments.runner, state, env, clock.clone())
        .with_oauth_token(token)
        .with_sandbox(config);
    let ports = ExecutionPorts {
        client: Arc::new(client),
        redactor,
        spans: Arc::new(TracingSpanSink),
        artifacts: api,
        files: sandbox.clone(),
        clock,
    };
    let settings = SessionSettings {
        job: arguments.settings,
        outbox,
    };
    exit_status(run_session(&settings, &ports, &*sandbox).await)
}

/// Runs until `SIGTERM`, which ends the sidecar with success.
async fn sandbox(args: &[String]) -> u8 {
    let parsed = flags(args, &["--socket", "--repo"]).and_then(|flags| {
        Ok((
            path_flag(&flags, "--socket", SOCKET)?,
            path_flag(&flags, "--repo", "/work/repo")?,
        ))
    });
    let (socket, repo) = match parsed {
        Ok(parsed) => parsed,
        Err(error) => return invalid_arguments(args, &error).await,
    };
    let served = async {
        server::deny_inspection()?;
        let mut terminate = signal(SignalKind::terminate())?;
        tokio::select! {
            served = server::serve(&socket, &repo) => served,
            _ = terminate.recv() => Ok(()),
        }
    };
    match served.await {
        Ok(()) => 0,
        Err(error) => {
            tracing::error!(%error, "the sandbox failed");
            1
        }
    }
}

/// Speaks MCP on the standard streams, so nothing else may be written to them: tracing is off.
async fn forward(args: &[String]) -> u8 {
    let served = async {
        let flags =
            flags(args, &["--socket", "--envelope", "--credentials"]).map_err(io::Error::other)?;
        let envelope = flags
            .get("--envelope")
            .ok_or_else(|| io::Error::other("--envelope is required"))?;
        let env = read_envelope(Path::new(envelope))
            .await
            .map_err(io::Error::other)?;
        let socket = flags.get("--socket").map_or(SOCKET, String::as_str);
        let registry = SecretRegistry::new();
        let credentials = flags
            .get("--credentials")
            .map_or("/credentials", String::as_str);
        oauth_token(Path::new(credentials), &registry)
            .await
            .map_err(io::Error::other)?;
        mcp::serve(
            BufReader::new(tokio::io::stdin()),
            tokio::io::stdout(),
            Path::new(socket),
            &env,
            &registry,
        )
        .await
    };
    match served.await {
        Ok(()) => 0,
        Err(_) => CONFIGURATION,
    }
}

pub(crate) async fn run(command: &str, args: &[String], env: Env) -> u8 {
    if command == "mcp" {
        return forward(args).await;
    }
    let _telemetry = telemetry::init_tracing(SERVICE);
    match command {
        "prepare" => prepare(args, env).await,
        "session" => session(args, env).await,
        "publish" => publish(args, env).await,
        _ => sandbox(args).await,
    }
}
