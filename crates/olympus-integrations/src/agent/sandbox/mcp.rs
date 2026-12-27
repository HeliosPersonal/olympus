//! The stdio MCP server that forwards tool calls to the sandbox. It is the enforcement point:
//! only the permitted tools and test commands get through.

use std::{
    io,
    path::Path,
    time::{Duration, Instant},
};

use olympus_domain::{
    agent_contract::{SandboxReply, SandboxRequest, TaskEnvelope, exposed_tools},
    redact::SecretRegistry,
};
use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncWrite, AsyncWriteExt};

use super::{MAX_REQUEST_BYTES, MAX_TEST_MS, client, read_line};

const PROTOCOL: &str = "2025-06-18";
/// For a request that runs no command.
const FILE_LIMIT: Duration = Duration::from_secs(120);
/// What the client waits past the timeout of a command.
const GRACE: Duration = Duration::from_secs(30);

/// Name, description and the arguments with their JSON types; `?` marks an optional one.
type Tool = (
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
);

const TOOLS: [Tool; 6] = [
    (
        "read",
        "Reads lines of a file of the repository, from line `offset` (0 is the first).",
        &[
            ("path", "string"),
            ("offset", "integer?"),
            ("limit", "integer?"),
        ],
    ),
    (
        "grep",
        "Finds the lines that hold `pattern` as plain text, not a regular expression.",
        &[("pattern", "string"), ("path", "string?")],
    ),
    (
        "glob",
        "Lists the files that match `pattern`, with `*`, `**` and `?`.",
        &[("pattern", "string")],
    ),
    (
        "edit",
        "Replaces the text `old` with `new` in a file.",
        &[
            ("path", "string"),
            ("old", "string"),
            ("new", "string"),
            ("replace_all", "boolean?"),
        ],
    ),
    (
        "write",
        "Creates or replaces a file.",
        &[("path", "string"), ("content", "string")],
    ),
    (
        "test",
        "Runs one of the test commands of the task, exactly as written.",
        &[("command", "string")],
    ),
];

struct Forwarder<'a> {
    socket: &'a Path,
    env: &'a TaskEnvelope,
    registry: &'a SecretRegistry,
    started: Instant,
}

/// Answers `input` line by line on `output` until `input` ends.
pub async fn serve<R, W>(
    mut input: R,
    mut output: W,
    socket: &Path,
    env: &TaskEnvelope,
    registry: &SecretRegistry,
) -> io::Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let forwarder = Forwarder {
        socket,
        env,
        registry,
        started: Instant::now(),
    };
    while let Some(line) = read_line(&mut input, 2 * MAX_REQUEST_BYTES).await? {
        let answer = match serde_json::from_slice::<Value>(&line) {
            Ok(message) => forwarder.answer(&message).await,
            Err(_) => Some(failure(&Value::Null, -32700, "not JSON")),
        };
        if let Some(answer) = answer {
            let mut line = serde_json::to_vec(&answer)?;
            line.push(b'\n');
            output.write_all(&line).await?;
            output.flush().await?;
        }
    }
    Ok(())
}

fn success(id: &Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn failure(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

fn content(text: String, is_error: bool) -> Value {
    json!({"content": [{"type": "text", "text": text}], "isError": is_error})
}

fn describe((name, description, arguments): &Tool) -> Value {
    let mut properties = serde_json::Map::new();
    let mut required = Vec::new();
    for (argument, kind) in *arguments {
        let plain = kind.trim_end_matches('?');
        properties.insert((*argument).to_owned(), json!({"type": plain}));
        if plain == *kind {
            required.push(*argument);
        }
    }
    json!({
        "name": name,
        "description": description,
        "inputSchema": {
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        },
    })
}

impl Forwarder<'_> {
    /// `None` for a notification.
    async fn answer(&self, message: &Value) -> Option<Value> {
        let id = message.get("id")?;
        let params = &message["params"];
        Some(match message["method"].as_str() {
            Some("initialize") => success(
                id,
                json!({
                    "protocolVersion": params["protocolVersion"].as_str().unwrap_or(PROTOCOL),
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "olympus", "version": env!("CARGO_PKG_VERSION")},
                }),
            ),
            Some("ping") => success(id, json!({})),
            Some("tools/list") => {
                let exposed = exposed_tools(self.env);
                let tools: Vec<Value> = TOOLS
                    .iter()
                    .filter(|(name, ..)| exposed.contains(name))
                    .map(describe)
                    .collect();
                success(id, json!({"tools": tools}))
            }
            Some("tools/call") => {
                let name = params["name"].as_str().unwrap_or_default();
                let called = self.call(name, &params["arguments"]).await;
                success(
                    id,
                    match called {
                        Ok(text) => content(text, false),
                        Err(reason) => content(reason, true),
                    },
                )
            }
            _ => failure(id, -32601, "unknown method"),
        })
    }

    /// The text of the result, or why the call is refused. A refusal quotes no argument.
    async fn call(&self, name: &str, arguments: &Value) -> Result<String, String> {
        let exposed = exposed_tools(self.env);
        let Some(&name) = exposed.iter().find(|tool| **tool == name) else {
            return Err("this tool is not available".to_owned());
        };
        let (request, limit) = self.request(name, arguments)?;
        match client::call(self.socket, &request, limit)
            .await
            .map_err(|error| error.to_string())?
        {
            SandboxReply::Text { text, truncated } => Ok(if truncated {
                format!("{text}[truncated]\n")
            } else {
                text
            }),
            SandboxReply::Exit {
                code,
                stdout,
                stderr,
                timed_out,
                truncated,
            } => {
                let code = code.map_or_else(|| "none".to_owned(), |code| code.to_string());
                Ok(format!(
                    "exit code: {code}\ntimed out: {timed_out}\ntruncated: {truncated}\n\
                     stdout:\n{stdout}\nstderr:\n{stderr}"
                ))
            }
            SandboxReply::Done => Ok("done".to_owned()),
            SandboxReply::Bytes { .. } => Err("the sandbox sent another reply".to_owned()),
            SandboxReply::Refused { reason } => Err(reason),
        }
    }

    fn request(&self, name: &str, arguments: &Value) -> Result<(SandboxRequest, Duration), String> {
        let text = |key: &str| {
            arguments[key]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("`{key}` must be a string"))
        };
        let number = |key: &str, default: u64| arguments[key].as_u64().unwrap_or(default);
        // A secret must not reach the workspace, which is published.
        if matches!(name, "write" | "edit") {
            let secret = arguments
                .as_object()
                .into_iter()
                .flat_map(|fields| fields.values())
                .filter_map(Value::as_str)
                .any(|value| self.registry.found_in(value.as_bytes()));
            if secret {
                return Err("an argument holds a secret".to_owned());
            }
        }
        let request = match name {
            "read" => SandboxRequest::Read {
                path: text("path")?,
                offset: number("offset", 0),
                limit: u32::try_from(number("limit", u64::from(u32::MAX))).unwrap_or(u32::MAX),
            },
            "grep" => SandboxRequest::Grep {
                pattern: text("pattern")?,
                path: arguments["path"].as_str().map(str::to_owned),
            },
            "glob" => SandboxRequest::Glob {
                pattern: text("pattern")?,
            },
            "edit" => SandboxRequest::Edit {
                path: text("path")?,
                old: text("old")?,
                new: text("new")?,
                replace_all: arguments["replace_all"].as_bool().unwrap_or(false),
            },
            "write" => SandboxRequest::Write {
                path: text("path")?,
                content: text("content")?,
            },
            "test" => {
                let command = text("command")?;
                if !self.env.test_commands.contains(&command) {
                    return Err("not a test command of this task".to_owned());
                }
                let timeout_ms = self.remaining_ms();
                let limit = Duration::from_millis(timeout_ms) + GRACE;
                return Ok((
                    SandboxRequest::Test {
                        command,
                        timeout_ms,
                    },
                    limit,
                ));
            }
            _ => return Err("this tool is not available".to_owned()),
        };
        Ok((request, FILE_LIMIT))
    }

    /// The wall time that the attempt has left, as far as this process has seen it pass.
    fn remaining_ms(&self) -> u64 {
        let used = u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX);
        self.env
            .budget
            .max_wall_ms
            .saturating_sub(used)
            .min(MAX_TEST_MS)
    }
}
