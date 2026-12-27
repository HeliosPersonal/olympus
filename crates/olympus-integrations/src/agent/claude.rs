//! The official Claude Code CLI in non-interactive mode behind [`AgentClient`].

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use async_trait::async_trait;
use olympus_app::agent::ports::AgentClient;
use olympus_domain::{
    agent_contract::{
        AdapterFailure, AdapterOutcome, ClientKind, ClientProbe, ModelSource, Prompt,
        ResolvedModel, StepMode, TaskEnvelope, ToolName, Usage, compose_prompt, exposed_tools,
        instructions_sha256, parse_result,
    },
    clock::SharedClock,
};

use super::{
    process::{CommandOutput, CommandRunner, CommandSpec},
    stream::parse_run,
};

/// The variables of the host that the CLI may see.
const HOST_ENV: [&str; 12] = [
    "PATH",
    "HOME",
    "TMPDIR",
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "NO_PROXY",
    "NUGET_PACKAGES",
    "DOTNET_CLI_HOME",
    "DOTNET_ROOT",
    "DOTNET_NOLOGO",
    "DOTNET_CLI_TELEMETRY_OPTOUT",
    "NUGET_CERT_REVOCATION_MODE",
];
const FIXED_ENV: [(&str, &str); 4] = [
    ("LANG", "C.UTF-8"),
    ("DISABLE_AUTOUPDATER", "1"),
    ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
    ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1"),
];
const OAUTH_TOKEN: &str = "CLAUDE_CODE_OAUTH_TOKEN";
const TOOL_ORDER: [&str; 6] = ["Read", "Grep", "Glob", "Edit", "Write", "Bash"];

pub struct ClaudeCodeClient {
    pub(super) runner: Arc<dyn CommandRunner>,
    program: String,
    state_dir: PathBuf,
    env: Vec<(String, String)>,
    clock: SharedClock,
    /// The MCP configuration that replaces the built-in tools.
    sandbox: Option<PathBuf>,
}

/// Lets a tool call run as long as a test command may.
const MCP_TOOL_TIMEOUT: (&str, &str) = ("MCP_TOOL_TIMEOUT", "1830000");
/// Without it the CLI reads the file of every `@path` in the prompt, the credential included.
const NO_ATTACHMENTS: (&str, &str) = ("CLAUDE_CODE_DISABLE_ATTACHMENTS", "1");

/// The flags of every run, probes included: the settings of the target repository never load.
pub(super) fn base_args(model: &str, max_turns: u32, tools: &str) -> Vec<String> {
    let turns = max_turns.to_string();
    [
        "-p",
        "--output-format",
        "stream-json",
        "--verbose",
        "--model",
        model,
        "--max-turns",
        &turns,
        "--tools",
        tools,
        "--permission-mode",
        "dontAsk",
        "--setting-sources",
        "user",
        "--strict-mcp-config",
        "--disable-slash-commands",
        "--no-session-persistence",
    ]
    .map(str::to_owned)
    .to_vec()
}

fn cli_tools(tool: ToolName) -> &'static [&'static str] {
    match tool {
        ToolName::Read => &["Read", "Grep", "Glob"],
        ToolName::Search => &["Grep", "Glob"],
        ToolName::Edit => &["Edit", "Write"],
        ToolName::Test => &["Bash"],
    }
}

fn run_args(env: &TaskEnvelope, system_prompt: &Path, sandbox: Option<&Path>) -> Vec<String> {
    let tools: Vec<&str> = match env.mode {
        // With a sandbox every tool is one of its MCP server.
        _ if sandbox.is_some() => Vec::new(),
        StepMode::Agent => TOOL_ORDER
            .into_iter()
            .filter(|name| {
                env.permitted_tools
                    .iter()
                    .any(|tool| cli_tools(*tool).contains(name))
            })
            .collect(),
        StepMode::Llm => Vec::new(),
    };
    let max_turns = match env.mode {
        StepMode::Agent => env.budget.max_turns,
        StepMode::Llm => 1,
    };
    let mut args = base_args(&env.model, max_turns, &tools.join(","));
    args.push("--append-system-prompt-file".to_owned());
    args.push(system_prompt.to_string_lossy().into_owned());
    if let Some(effort) = env.effort {
        args.extend(["--effort".to_owned(), effort.as_str().to_owned()]);
    }
    // Reads inside the working directory need no rule, and edits are confined to it.
    let mut rules = Vec::new();
    if tools.contains(&"Edit") {
        rules.push("Edit(./**)".to_owned());
    }
    if tools.contains(&"Bash") {
        rules.extend(env.test_commands.iter().map(|c| format!("Bash({c})")));
    }
    if let Some(config) = sandbox {
        let exposed = exposed_tools(env);
        rules.extend(exposed.iter().map(|tool| format!("mcp__olympus__{tool}")));
        if !rules.is_empty() {
            args.push("--mcp-config".to_owned());
            args.push(config.to_string_lossy().into_owned());
        }
    }
    if !rules.is_empty() {
        // Last, because it takes every following argument.
        args.push("--allowedTools".to_owned());
        args.append(&mut rules);
    }
    args
}

impl ClaudeCodeClient {
    pub fn new(
        runner: Arc<dyn CommandRunner>,
        program: String,
        state_dir: PathBuf,
        host_env: Vec<(String, String)>,
        clock: SharedClock,
    ) -> Self {
        let mut env: Vec<(String, String)> = host_env
            .into_iter()
            .filter(|(name, _)| HOST_ENV.contains(&name.as_str()))
            .collect();
        env.extend(FIXED_ENV.map(|(name, value)| (name.to_owned(), value.to_owned())));
        Self {
            runner,
            program,
            state_dir,
            env,
            clock,
            sandbox: None,
        }
    }

    /// The token of the provider account, for every call. The CLI does not pass it to the
    /// commands it starts, but without a sandbox they run as the same user and could read it. A
    /// variable of that name on the host is never passed on.
    pub fn with_oauth_token(mut self, token: Option<String>) -> Self {
        self.env
            .extend(token.map(|token| (OAUTH_TOKEN.to_owned(), token)));
        self
    }

    /// Replaces the built-in tools with the MCP server that `mcp_config` describes.
    pub fn with_sandbox(mut self, mcp_config: PathBuf) -> Self {
        for (name, value) in [MCP_TOOL_TIMEOUT, NO_ATTACHMENTS] {
            self.env.push((name.to_owned(), value.to_owned()));
        }
        self.sandbox = Some(mcp_config);
        self
    }

    /// Where the CLI starts. With a sandbox it is an empty directory, so that no file of the
    /// repository configures it.
    async fn working_dir(&self, workdir: &Path) -> Result<PathBuf, AdapterFailure> {
        if self.sandbox.is_none() {
            return Ok(workdir.to_path_buf());
        }
        let empty = self.state_dir.join("cwd");
        tokio::fs::create_dir_all(&empty)
            .await
            .map_err(execution("working directory"))?;
        Ok(empty)
    }

    pub(super) fn command(&self, args: Vec<String>, cwd: &Path, stdin: Vec<u8>) -> CommandSpec {
        CommandSpec {
            program: self.program.clone(),
            args,
            env: self.env.clone(),
            cwd: cwd.to_path_buf(),
            stdin,
        }
    }

    /// The first word of `--version`.
    pub(super) async fn version(
        &self,
        workdir: &Path,
        limit: Duration,
    ) -> Result<String, AdapterFailure> {
        let spec = self.command(vec!["--version".to_owned()], workdir, Vec::new());
        let output = self
            .runner
            .run(spec, limit)
            .await
            .map_err(execution("--version"))?;
        if output.timed_out {
            return Err(AdapterFailure::Timeout);
        }
        let text = String::from_utf8_lossy(&output.stdout);
        match text.split_whitespace().next() {
            Some(version) if output.exit_code == Some(0) && !output.truncated => {
                Ok(version.to_owned())
            }
            _ => Err(AdapterFailure::Execution(format!(
                "--version failed: {}",
                output.stderr.trim()
            ))),
        }
    }

    /// Writes the system prompt outside the workspace and runs the CLI once.
    async fn invoke(
        &self,
        env: &TaskEnvelope,
        prompt: &Prompt,
        workdir: &Path,
        limit: Duration,
    ) -> Result<CommandOutput, AdapterFailure> {
        let system = self
            .state_dir
            .join(format!("system-prompt-{}.md", env.attempt_id));
        tokio::fs::create_dir_all(&self.state_dir)
            .await
            .map_err(execution("state directory"))?;
        tokio::fs::write(&system, &prompt.system)
            .await
            .map_err(execution("system prompt file"))?;
        let spec = self.command(
            run_args(env, &system, self.sandbox.as_deref()),
            workdir,
            prompt.user.clone().into_bytes(),
        );
        self.runner
            .run(spec, limit)
            .await
            .map_err(execution("the CLI did not run"))
    }
}

fn execution(what: &'static str) -> impl Fn(std::io::Error) -> AdapterFailure {
    move |error| AdapterFailure::Execution(format!("{what}: {error}"))
}

#[async_trait]
impl AgentClient for ClaudeCodeClient {
    fn kind(&self) -> ClientKind {
        ClientKind::ClaudeCode
    }

    async fn probe(
        &self,
        candidates: &[String],
        workdir: &Path,
    ) -> Result<ClientProbe, AdapterFailure> {
        self.probe_client(candidates, workdir).await
    }

    async fn run(&self, env: &TaskEnvelope, workdir: &Path) -> AdapterOutcome {
        let prompt = compose_prompt(env);
        let started = self.clock.now();
        let limit = (env.deadline - started)
            .to_std()
            .unwrap_or_default()
            .min(Duration::from_millis(env.budget.max_wall_ms));
        let mut outcome = AdapterOutcome {
            result: Err(AdapterFailure::Timeout),
            usage: Usage::Unknown,
            turns: Vec::new(),
            client_version: String::new(),
            resolved_model: ResolvedModel {
                name: env.model.clone(),
                source: ModelSource::Requested,
            },
            instructions_sha256: instructions_sha256(&prompt),
            transcript: Vec::new(),
            malformed_lines: 0,
            elapsed_ms: 0,
        };
        let output = async {
            let workdir = self.working_dir(workdir).await?;
            outcome.client_version = self.version(&workdir, limit).await?;
            self.invoke(env, &prompt, &workdir, limit).await
        }
        .await;
        let now = self.clock.now();
        outcome.elapsed_ms = u64::try_from((now - started).num_milliseconds()).unwrap_or(0);
        let output = match output {
            Ok(output) => output,
            Err(failure) => {
                outcome.result = Err(failure);
                return outcome;
            }
        };
        outcome.transcript = String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(str::to_owned)
            .collect();
        let parsed = parse_run(
            &outcome.transcript,
            &output.stderr,
            output.exit_code,
            &env.model,
            now,
            self.sandbox.is_some().then_some("olympus"),
        );
        outcome.usage = parsed.usage;
        outcome.turns = parsed.turns;
        outcome.resolved_model = parsed.resolved_model;
        outcome.malformed_lines = parsed.malformed_lines;
        outcome.result = if output.timed_out {
            Err(AdapterFailure::Timeout)
        } else if output.truncated {
            Err(AdapterFailure::Execution("stdout passed 64 MiB".to_owned()))
        } else if let Some(failure) = parsed.failure {
            Err(failure)
        } else {
            match parsed.final_message {
                Some(message) => parse_result(env, &message)
                    .map_err(|error| AdapterFailure::InvalidOutput(error.0)),
                None => Err(AdapterFailure::InvalidOutput(
                    "the result event has no message".to_owned(),
                )),
            }
        };
        outcome
    }
}
