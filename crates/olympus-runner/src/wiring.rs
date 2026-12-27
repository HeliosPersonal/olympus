//! Parses the arguments and builds the adapters.

use std::{
    collections::BTreeMap,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::{check_jobs::wiring as check_jobs, isolated::wiring as isolated};
use olympus_app::agent::{
    execute::ExecutionPorts,
    ports::{AgentApi, AgentClient},
};
use olympus_domain::{
    clock::SharedClock,
    redact::{Redactor, SecretRegistry},
};
use olympus_integrations::agent::{
    ClaudeCodeClient, CommandRunner, DirectoryAgentApi, FsWorkspaceFiles, GitJobWorkspace,
    ProcessRunner, ReplayRunner, TracingSpanSink,
    http_api::{AttemptScope, HttpAgentApi},
};
use olympus_platform::{clock::SystemClock, telemetry};
use olympus_runner::{
    EntrypointSettings, JobError, JobPorts, oauth_token, read_envelope, report_error, run_job,
    write_termination,
};

pub(crate) const SERVICE: &str = "olympus-runner";
const TERMINATION_LOG: &str = "/dev/termination-log";
/// The exit code of a wrong invocation: a configuration failure.
pub(crate) const CONFIGURATION: u8 = 13;
const RUN_FLAGS: [&str; 10] = [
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
];
const PROBE_FLAGS: [&str; 4] = ["--client", "--candidates", "--replay", "--case"];

/// Logs a wrong invocation and returns the exit code.
pub(crate) async fn invalid_arguments(args: &[String], error: &UsageError) -> u8 {
    tracing::error!(%error, "invalid arguments");
    let log = args
        .iter()
        .skip_while(|arg| *arg != "--termination-log")
        .nth(1)
        .map_or(TERMINATION_LOG, String::as_str);
    write_termination(Path::new(log), "configuration", None).await;
    CONFIGURATION
}

/// Why the arguments cannot be used.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub(crate) struct UsageError(String);

pub(crate) fn usage(message: impl Into<String>) -> UsageError {
    UsageError(message.into())
}

pub(crate) type Env = Vec<(String, String)>;
pub(crate) type Flags = BTreeMap<String, String>;

/// `--name value` pairs of the known flags.
pub(crate) fn flags(args: &[String], known: &[&str]) -> Result<Flags, UsageError> {
    args.chunks(2)
        .map(|pair| match pair {
            [name, value] if known.contains(&name.as_str()) => Ok((name.clone(), value.clone())),
            [name, ..] => Err(usage(format!("unknown flag or missing value: {name}"))),
            [] => Err(usage("empty argument list")),
        })
        .collect()
}

/// The CLI is run by the adapter with another working directory, so paths are made absolute.
pub(crate) fn absolute(path: &str) -> Result<PathBuf, UsageError> {
    std::path::absolute(path).map_err(|error| usage(format!("{path:?}: {error}")))
}

fn runner(flags: &Flags) -> Result<Arc<dyn CommandRunner>, UsageError> {
    match (flags.get("--replay"), flags.get("--case")) {
        (None, None) => Ok(Arc::new(ProcessRunner)),
        (Some(dir), Some(case)) => Ok(Arc::new(ReplayRunner {
            fixture_dir: absolute(dir)?,
            case: case.clone(),
        })),
        _ => Err(usage("--replay and --case go together")),
    }
}

pub(crate) fn client(
    runner: Arc<dyn CommandRunner>,
    state_dir: PathBuf,
    env: Env,
    clock: SharedClock,
) -> ClaudeCodeClient {
    ClaudeCodeClient::new(runner, "claude".to_owned(), state_dir, env, clock)
}

fn say(mut stream: impl Write, line: &str) {
    // Nothing is left to tell when the stream is gone.
    writeln!(stream, "{line}").ok();
}

/// What the arguments of `run` say, with absolute paths.
pub(crate) struct RunArguments {
    pub(crate) settings: EntrypointSettings,
    pub(crate) credentials_dir: PathBuf,
    pub(crate) home: PathBuf,
    pub(crate) runner: Arc<dyn CommandRunner>,
    pub(crate) flags: Flags,
}

/// The envelope, the workspace and the termination log of a command.
pub(crate) fn job_settings(flags: &Flags) -> Result<EntrypointSettings, UsageError> {
    let path =
        |name: &str, default: &str| absolute(flags.get(name).map_or(default, String::as_str));
    let envelope = flags
        .get("--envelope")
        .ok_or_else(|| usage("--envelope is required"))?;
    Ok(EntrypointSettings {
        envelope_path: absolute(envelope)?,
        workdir: path("--workdir", "/work")?,
        termination_log: path("--termination-log", TERMINATION_LOG)?,
    })
}

pub(crate) fn run_arguments(
    args: &[String],
    env: &Env,
    known: &[&str],
) -> Result<RunArguments, UsageError> {
    let flags = flags(args, known)?;
    let home = flags
        .get("--home")
        .or_else(|| env.iter().find(|(name, _)| name == "HOME").map(|(_, v)| v))
        .ok_or_else(|| usage("--home is required without HOME"))?;
    let credentials = flags.get("--credentials");
    Ok(RunArguments {
        settings: job_settings(&flags)?,
        credentials_dir: absolute(credentials.map_or("/credentials", String::as_str))?,
        home: absolute(home)?,
        runner: runner(&flags)?,
        flags,
    })
}

/// The one agent API that the flags select.
pub(crate) async fn agent_api(
    flags: &Flags,
    envelope_path: &Path,
    registry: &SecretRegistry,
) -> Result<Arc<dyn AgentApi>, JobError> {
    let flag = |name: &str| flags.get(name);
    match (flag("--api-dir"), flag("--api-url"), flag("--token-file")) {
        (Some(dir), None, None) => Ok(Arc::new(DirectoryAgentApi {
            dir: PathBuf::from(dir),
        })),
        (None, Some(url), Some(file)) => {
            let token = tokio::fs::read_to_string(file)
                .await
                .map_err(|error| JobError::Io(format!("the token file: {error}")))?;
            let token = token.trim();
            registry.register("agent_token", token);
            // The registry ignores a value that is too short, which would then never be redacted.
            if !registry.found_in(token.as_bytes()) {
                return Err(JobError::Credential);
            }
            let env = read_envelope(envelope_path).await?;
            let scope = AttemptScope {
                project_id: env.project_id,
                run_id: env.run_id,
                step_id: env.step_id,
                attempt_id: env.attempt_id,
            };
            let api = HttpAgentApi::new(url, token.to_owned(), scope)
                .map_err(|error| JobError::Io(error.to_string()))?;
            Ok(Arc::new(api))
        }
        _ => Err(JobError::NoAgentApi),
    }
}

async fn run_command(args: &[String], env: Env) -> u8 {
    let _telemetry = telemetry::init_tracing(SERVICE);
    let clock: SharedClock = Arc::new(SystemClock);
    let search_path = env
        .iter()
        .find(|(name, _)| name == "PATH")
        .map(|(_, value)| value.clone());
    let arguments = match run_arguments(args, &env, &RUN_FLAGS) {
        Ok(arguments) => arguments,
        Err(error) => return invalid_arguments(args, &error).await,
    };
    let registry = Arc::new(SecretRegistry::new());
    let redactor = Redactor {
        registry: registry.clone(),
    };
    let prepared = async {
        let envelope = &arguments.settings.envelope_path;
        let api = agent_api(&arguments.flags, envelope, &registry).await?;
        let token = oauth_token(&arguments.credentials_dir, &registry).await?;
        Ok((api, token))
    };
    let (api, token) = match prepared.await {
        Ok(prepared) => prepared,
        Err(error) => {
            let log = &arguments.settings.termination_log;
            return exit_status(report_error(log, &redactor, &error).await);
        }
    };
    let RunArguments {
        settings,
        home,
        runner,
        ..
    } = arguments;
    let mut env = env;
    env.retain(|(name, _)| name != "HOME");
    env.push(("HOME".to_owned(), home.to_string_lossy().into_owned()));
    let client =
        client(runner, settings.workdir.join("state"), env, clock.clone()).with_oauth_token(token);
    let ports = JobPorts {
        execution: ExecutionPorts {
            client: Arc::new(client),
            redactor,
            spans: Arc::new(TracingSpanSink),
            artifacts: api.clone(),
            files: Arc::new(FsWorkspaceFiles),
            clock,
        },
        api,
        workspace: Arc::new(GitJobWorkspace::default().with_search_path(search_path)),
        registry,
    };
    exit_status(run_job(&settings, &ports).await)
}

pub(crate) fn exit_status(code: i32) -> u8 {
    u8::try_from(code).unwrap_or(1)
}

/// Prints the probe as JSON and nothing else on stdout, so tracing stays off.
async fn probe_command(args: &[String], env: Env) -> u8 {
    let prepared = flags(args, &PROBE_FLAGS).and_then(|flags| {
        if flags.get("--client").map(String::as_str) != Some("claude_code") {
            return Err(usage("--client must be claude_code"));
        }
        let candidates: Vec<String> = flags
            .get("--candidates")
            .ok_or_else(|| usage("--candidates is required"))?
            .split(',')
            .map(str::to_owned)
            .collect();
        let workdir = std::env::temp_dir().join(format!("{SERVICE}-{}", std::process::id()));
        let client = client(
            runner(&flags)?,
            workdir.join("state"),
            env,
            Arc::new(SystemClock),
        );
        Ok((client, candidates, workdir))
    });
    let (client, candidates, workdir) = match prepared {
        Ok(prepared) => prepared,
        Err(error) => {
            say(std::io::stderr(), &error.to_string());
            return CONFIGURATION;
        }
    };
    if let Err(error) = tokio::fs::create_dir_all(&workdir).await {
        say(std::io::stderr(), &error.to_string());
        return 1;
    }
    let probe = client.probe(&candidates, &workdir).await;
    tokio::fs::remove_dir_all(&workdir).await.ok();
    match probe.map(|probe| serde_json::to_string(&probe)) {
        Ok(Ok(json)) => {
            say(std::io::stdout(), &json);
            0
        }
        Ok(Err(error)) => {
            say(std::io::stderr(), &error.to_string());
            1
        }
        Err(failure) => {
            let redactor = Redactor {
                registry: Arc::default(),
            };
            let message = redactor.redact(
                olympus_domain::redact::Surface::Transcript,
                &failure.to_string(),
            );
            say(std::io::stderr(), &message);
            if failure.label() == "configuration" {
                CONFIGURATION
            } else {
                1
            }
        }
    }
}

pub(crate) async fn run(args: Vec<String>, env: Env) -> u8 {
    match args.split_first() {
        Some((command, rest)) if command == "run" => run_command(rest, env).await,
        Some((command, rest)) if command == "probe" => probe_command(rest, env).await,
        Some((command, rest))
            if ["prepare", "sandbox", "session", "mcp", "publish"].contains(&command.as_str()) =>
        {
            isolated::run(command, rest, env).await
        }
        Some((command, rest)) if ["fetch", "checks", "report"].contains(&command.as_str()) => {
            check_jobs::run(command, rest, env).await
        }
        _ => {
            say(
                std::io::stderr(),
                "usage: olympus-runner <run|probe|prepare|sandbox|session|mcp|publish|fetch|checks|report> \
                 [flags]",
            );
            CONFIGURATION
        }
    }
}
