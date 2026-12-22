//! Parses the arguments and builds the adapters.

use std::{
    collections::BTreeMap,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};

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
};
use olympus_platform::{clock::SystemClock, telemetry};
use olympus_runner::{EntrypointSettings, JobError, JobPorts, run_job, write_termination};

const SERVICE: &str = "olympus-runner";
const TERMINATION_LOG: &str = "/dev/termination-log";
/// The exit code of a wrong invocation: a configuration failure.
const CONFIGURATION: u8 = 13;
const RUN_FLAGS: [&str; 8] = [
    "--envelope",
    "--workdir",
    "--credentials",
    "--home",
    "--termination-log",
    "--api-dir",
    "--replay",
    "--case",
];
const PROBE_FLAGS: [&str; 4] = ["--client", "--candidates", "--replay", "--case"];

/// Why the arguments cannot be used.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct UsageError(String);

fn usage(message: impl Into<String>) -> UsageError {
    UsageError(message.into())
}

type Env = Vec<(String, String)>;
type Flags = BTreeMap<String, String>;

/// `--name value` pairs of the known flags.
fn flags(args: &[String], known: &[&str]) -> Result<Flags, UsageError> {
    args.chunks(2)
        .map(|pair| match pair {
            [name, value] if known.contains(&name.as_str()) => Ok((name.clone(), value.clone())),
            [name, ..] => Err(usage(format!("unknown flag or missing value: {name}"))),
            [] => Err(usage("empty argument list")),
        })
        .collect()
}

/// The CLI is run by the adapter with another working directory, so paths are made absolute.
fn absolute(path: &str) -> Result<PathBuf, UsageError> {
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

fn client(
    flags: &Flags,
    state_dir: PathBuf,
    env: Env,
    clock: SharedClock,
) -> Result<ClaudeCodeClient, UsageError> {
    Ok(ClaudeCodeClient::new(
        runner(flags)?,
        "claude".to_owned(),
        state_dir,
        env,
        clock,
    ))
}

fn say(mut stream: impl Write, line: &str) {
    // Nothing is left to tell when the stream is gone.
    writeln!(stream, "{line}").ok();
}

fn settings(flags: &Flags, env: &Env) -> Result<EntrypointSettings, UsageError> {
    let path =
        |name: &str, default: &str| absolute(flags.get(name).map_or(default, String::as_str));
    let home = flags
        .get("--home")
        .or_else(|| env.iter().find(|(name, _)| name == "HOME").map(|(_, v)| v))
        .ok_or_else(|| usage("--home is required without HOME"))?;
    Ok(EntrypointSettings {
        envelope_path: absolute(
            flags
                .get("--envelope")
                .ok_or_else(|| usage("--envelope is required"))?,
        )?,
        workdir: path("--workdir", "/work")?,
        credentials_dir: path("--credentials", "/credentials")?,
        home: absolute(home)?,
        termination_log: path("--termination-log", TERMINATION_LOG)?,
    })
}

async fn run_command(args: &[String], env: Env) -> u8 {
    let _telemetry = telemetry::init_tracing(SERVICE);
    let clock: SharedClock = Arc::new(SystemClock);
    let search_path = env
        .iter()
        .find(|(name, _)| name == "PATH")
        .map(|(_, value)| value.clone());
    let prepared = flags(args, &RUN_FLAGS).and_then(|flags| {
        let settings = settings(&flags, &env)?;
        // The CLI finds its credentials where they were installed.
        let mut env = env;
        env.retain(|(name, _)| name != "HOME");
        env.push((
            "HOME".to_owned(),
            settings.home.to_string_lossy().into_owned(),
        ));
        let client = client(&flags, settings.workdir.join("state"), env, clock.clone())?;
        Ok((flags, settings, client))
    });
    let (flags, settings, client) = match prepared {
        Ok(prepared) => prepared,
        Err(error) => {
            tracing::error!(%error, "invalid arguments");
            let log = args
                .iter()
                .skip_while(|arg| *arg != "--termination-log")
                .nth(1)
                .map_or(TERMINATION_LOG, String::as_str);
            write_termination(Path::new(log), "configuration", None).await;
            return CONFIGURATION;
        }
    };
    // The HTTP agent API arrives with the control-plane routes; until then only a directory.
    let Some(dir) = flags.get("--api-dir") else {
        let error = JobError::NoAgentApi;
        tracing::error!(%error, "the Job cannot run");
        write_termination(&settings.termination_log, "configuration", None).await;
        return exit_status(error.exit_code());
    };
    let api: Arc<DirectoryAgentApi> = Arc::new(DirectoryAgentApi {
        dir: PathBuf::from(dir),
    });
    let registry = Arc::new(SecretRegistry::new());
    let artifacts: Arc<dyn AgentApi> = api.clone();
    let ports = JobPorts {
        execution: ExecutionPorts {
            client: Arc::new(client),
            redactor: Redactor {
                registry: registry.clone(),
            },
            spans: Arc::new(TracingSpanSink),
            artifacts: api,
            files: Arc::new(FsWorkspaceFiles),
            clock,
        },
        api: artifacts,
        workspace: Arc::new(GitJobWorkspace::default().with_search_path(search_path)),
        registry,
    };
    exit_status(run_job(&settings, &ports).await)
}

fn exit_status(code: i32) -> u8 {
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
        let client = client(&flags, workdir.join("state"), env, Arc::new(SystemClock))?;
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
        _ => {
            say(
                std::io::stderr(),
                "usage: olympus-runner <run|probe> [flags]",
            );
            CONFIGURATION
        }
    }
}
