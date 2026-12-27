//! The tool boundary of an agent Job (AC-04, AC-05, T15): the sandbox server on a real socket and
//! a synthetic repository, the client and the MCP forwarder.

// reason: test code may read the wall clock
#![allow(clippy::disallowed_methods)]

use std::{
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    time::Duration,
};

use chrono::{TimeDelta, Utc};
use olympus_domain::{
    agent_contract::{
        AdapterFailure, SandboxReply, SandboxRequest, StepMode, TaskEnvelope, ToolName,
        exposed_tools,
    },
    redact::SecretRegistry,
};
use olympus_integrations::agent::sandbox::{client, mcp, server};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::{UnixListener, UnixStream},
    task::JoinHandle,
};

const SECRET: &str = "fake-oauth-token-0123456789abcdef";

fn envelope() -> TaskEnvelope {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/agent-clients/envelopes/agent_developer.json");
    let mut env: TaskEnvelope =
        serde_json::from_slice(&std::fs::read(path).expect("envelope")).expect("envelope");
    env.deadline = Utc::now() + TimeDelta::hours(1);
    env
}

struct Sandbox {
    root: TempDir,
    socket: PathBuf,
    server: JoinHandle<std::io::Result<()>>,
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl Sandbox {
    async fn start() -> Self {
        // A socket path is limited to about 100 bytes.
        let root = tempfile::tempdir_in("/tmp").expect("root");
        std::fs::create_dir_all(root.path().join("repo/.git")).expect("repo");
        let socket = root.path().join("s.sock");
        let (at, repo) = (socket.clone(), root.path().join("repo"));
        let server = tokio::spawn(async move { server::serve(&at, &repo).await });
        for _ in 0..200 {
            if socket.exists() || server.is_finished() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        Self {
            root,
            socket,
            server,
        }
    }

    fn repo(&self) -> PathBuf {
        self.root.path().join("repo")
    }

    fn file(&self, name: &str, content: &str) {
        let path = self.repo().join(name);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
        std::fs::write(path, content).expect("a file");
    }

    /// Speaks the protocol itself, so that the server is observed without the client.
    async fn ask(&self, request: SandboxRequest) -> SandboxReply {
        let stream = UnixStream::connect(&self.socket)
            .await
            .expect("the sandbox listens");
        let (read, mut write) = stream.into_split();
        let mut line = serde_json::to_vec(&request).expect("a request");
        line.push(b'\n');
        write.write_all(&line).await.expect("send");
        let mut reply = String::new();
        tokio::time::timeout(
            Duration::from_secs(20),
            BufReader::new(read).read_line(&mut reply),
        )
        .await
        .expect("a reply in time")
        .expect("read");
        serde_json::from_str(&reply).expect("a reply")
    }

    async fn test(&self, command: &str, timeout_ms: u64) -> SandboxReply {
        self.ask(SandboxRequest::Test {
            command: command.to_owned(),
            timeout_ms,
        })
        .await
    }

    /// The result of one `tools/call` through the forwarder.
    async fn call_tool(
        &self,
        env: &TaskEnvelope,
        registry: &SecretRegistry,
        name: &str,
        arguments: Value,
    ) -> Value {
        let requests = [
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
                "protocolVersion": "2025-06-18", "capabilities": {},
                "clientInfo": {"name": "test", "version": "1"}}}),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
                "params": {"name": name, "arguments": arguments}}),
        ];
        let input: String = requests.iter().map(|r| format!("{r}\n")).collect();
        let mut output = Vec::new();
        mcp::serve(input.as_bytes(), &mut output, &self.socket, env, registry)
            .await
            .expect("the forwarder runs");
        String::from_utf8(output)
            .expect("UTF-8")
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).expect("JSON-RPC"))
            .find(|reply| reply["id"] == 2)
            .expect("an answer to the call")
    }
}

fn refused(answer: &Value) -> bool {
    !answer["error"].is_null() || answer["result"]["isError"] == json!(true)
}

#[test]
fn tools_follow_permissions() {
    use ToolName::{Edit, Read, Search, Test};
    let mut env = envelope();
    for (permitted, expected) in [
        (vec![Read], vec!["read", "grep", "glob"]),
        (vec![Search], vec!["grep", "glob"]),
        (vec![Edit], vec!["edit", "write"]),
        (vec![Test], vec!["test"]),
        (
            vec![Test, Edit, Search, Read],
            vec!["read", "grep", "glob", "edit", "write", "test"],
        ),
    ] {
        env.permitted_tools = permitted.clone();
        assert_eq!(exposed_tools(&env), expected, "{permitted:?}");
    }
    env.mode = StepMode::Llm;
    assert_eq!(exposed_tools(&env), Vec::<&str>::new());
}

#[tokio::test]
async fn test_command_must_match() {
    let sandbox = Sandbox::start().await;
    let registry = SecretRegistry::new();
    let mut env = envelope();
    env.test_commands = vec!["touch ran".to_owned()];
    for command in ["touch ran ", "touch ran; touch other", "touch other"] {
        let answer = sandbox
            .call_tool(&env, &registry, "test", json!({"command": command}))
            .await;
        assert!(refused(&answer), "{command}: {answer}");
    }
    assert!(!sandbox.repo().join("ran").exists());
    assert!(!sandbox.repo().join("other").exists());

    let answer = sandbox
        .call_tool(&env, &registry, "test", json!({"command": "touch ran"}))
        .await;
    assert!(!refused(&answer), "{answer}");
    assert!(sandbox.repo().join("ran").exists());

    env.permitted_tools = vec![ToolName::Read];
    let answer = sandbox
        .call_tool(
            &env,
            &registry,
            "write",
            json!({"path": "new", "content": "x"}),
        )
        .await;
    assert!(refused(&answer), "a tool that is not exposed: {answer}");
    assert!(!sandbox.repo().join("new").exists());
}

#[tokio::test]
async fn paths_cannot_leave_the_repo() {
    let sandbox = Sandbox::start().await;
    sandbox.file("inside.txt", "inside\n");
    sandbox.file(".git/config", "[core]\n");
    let outside = sandbox.root.path().join("outside");
    std::fs::create_dir(&outside).expect("outside");
    std::fs::write(outside.join("hidden"), "hidden\n").expect("a file");
    symlink(&outside, sandbox.repo().join("link")).expect("a link");

    let absolute = outside.join("hidden").to_string_lossy().into_owned();
    for path in [
        "../outside/hidden",
        absolute.as_str(),
        "link/hidden",
        ".git/config",
        "a/../inside.txt",
    ] {
        let path = path.to_owned();
        for request in [
            SandboxRequest::Read {
                path: path.clone(),
                offset: 0,
                limit: 10,
            },
            SandboxRequest::ReadBytes {
                path: path.clone(),
                max: 100,
            },
            SandboxRequest::Write {
                path: path.clone(),
                content: "changed".into(),
            },
            SandboxRequest::Edit {
                path: path.clone(),
                old: "hidden".into(),
                new: "changed".into(),
                replace_all: true,
            },
        ] {
            let reply = sandbox.ask(request).await;
            assert!(
                matches!(reply, SandboxReply::Refused { .. }),
                "{path}: {reply:?}"
            );
        }
    }
    let kept = std::fs::read_to_string(outside.join("hidden")).expect("kept");
    assert_eq!(kept, "hidden\n");

    let reply = sandbox
        .ask(SandboxRequest::Read {
            path: "inside.txt".into(),
            offset: 0,
            limit: 10,
        })
        .await;
    assert!(
        matches!(&reply, SandboxReply::Text { text, .. } if text.contains("inside")),
        "{reply:?}"
    );
}

#[tokio::test]
async fn limits_truncate_or_refuse() {
    let sandbox = Sandbox::start().await;
    sandbox.file("long.txt", &"line\n".repeat(2_500));
    sandbox.file("matches.txt", &"needle\n".repeat(300));
    for n in 0..1_100 {
        sandbox.file(&format!("many/{n}.dat"), "");
    }
    let text = |reply: SandboxReply| match reply {
        SandboxReply::Text { text, truncated } => (text, truncated),
        other => panic!("not a text: {other:?}"),
    };

    let (read, truncated) = text(
        sandbox
            .ask(SandboxRequest::Read {
                path: "long.txt".into(),
                offset: 0,
                limit: 10_000,
            })
            .await,
    );
    assert_eq!((read.lines().count(), truncated), (2_000, true));

    let (found, truncated) = text(
        sandbox
            .ask(SandboxRequest::Grep {
                pattern: "needle".into(),
                path: None,
            })
            .await,
    );
    let found = found.lines().filter(|l| l.contains("needle")).count();
    assert_eq!((found, truncated), (200, true));

    let (paths, truncated) = text(
        sandbox
            .ask(SandboxRequest::Glob {
                pattern: "many/*.dat".into(),
            })
            .await,
    );
    let paths = paths.lines().filter(|l| l.ends_with(".dat")).count();
    assert_eq!((paths, truncated), (1_000, true));

    for request in [
        SandboxRequest::Write {
            path: "big".into(),
            content: "a".repeat(1024 * 1024 + 1),
        },
        SandboxRequest::ReadBytes {
            path: "long.txt".into(),
            max: 10,
        },
    ] {
        let reply = sandbox.ask(request).await;
        assert!(matches!(reply, SandboxReply::Refused { .. }), "{reply:?}");
    }
    assert!(!sandbox.repo().join("big").exists());

    let reply = sandbox
        .test(
            "head -c 300000 /dev/zero | tr '\\0' a; head -c 300000 /dev/zero | tr '\\0' b >&2",
            20_000,
        )
        .await;
    let SandboxReply::Exit {
        stdout,
        stderr,
        truncated,
        ..
    } = reply
    else {
        panic!("not an exit: {reply:?}");
    };
    assert_eq!((stdout.len(), stderr.len()), (131_072, 131_072));
    assert!(truncated);

    let reply = sandbox.test("sleep 30", 300).await;
    assert!(
        matches!(
            reply,
            SandboxReply::Exit {
                timed_out: true,
                ..
            }
        ),
        "{reply:?}"
    );
}

#[tokio::test]
async fn quiesce_kills_processes() {
    let sandbox = Sandbox::start().await;
    let reply = sandbox
        .test("(sleep 1; touch late) >/dev/null 2>&1 &", 10_000)
        .await;
    assert!(
        matches!(reply, SandboxReply::Exit { code: Some(0), .. }),
        "{reply:?}"
    );
    assert_eq!(
        sandbox.ask(SandboxRequest::Quiesce).await,
        SandboxReply::Done
    );
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(!sandbox.repo().join("late").exists());

    let reply = sandbox.test("touch after", 10_000).await;
    assert!(matches!(reply, SandboxReply::Refused { .. }), "{reply:?}");
    assert!(!sandbox.repo().join("after").exists());
}

#[tokio::test]
async fn garbage_reply_fails_attempt() {
    for answer in [&b"not json\n"[..], b""] {
        let root = tempfile::tempdir_in("/tmp").expect("root");
        let socket = root.path().join("s.sock");
        let listener = UnixListener::bind(&socket).expect("bind");
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.expect("accept");
            let mut stream = BufReader::new(stream);
            let mut request = String::new();
            stream.read_line(&mut request).await.expect("a request");
            stream.get_mut().write_all(answer).await.expect("answer");
        });
        let result = client::call(&socket, &SandboxRequest::Quiesce, Duration::from_secs(5)).await;
        assert!(
            matches!(result, Err(AdapterFailure::Execution(_))),
            "{answer:?}: {result:?}"
        );
        server.abort();
    }
}

#[tokio::test]
async fn secret_in_write_is_refused() {
    let sandbox = Sandbox::start().await;
    sandbox.file("notes", "old\n");
    let registry = SecretRegistry::new();
    registry.register("credential", SECRET);
    let env = envelope();
    for (name, arguments) in [
        ("write", json!({"path": "leak", "content": SECRET})),
        (
            "edit",
            json!({"path": "notes", "old": "old", "new": SECRET, "replace_all": false}),
        ),
    ] {
        let answer = sandbox.call_tool(&env, &registry, name, arguments).await;
        assert!(refused(&answer), "{name}: {answer}");
        assert!(!answer.to_string().contains(SECRET), "{name}");
    }
    assert!(!sandbox.repo().join("leak").exists());
    let notes = std::fs::read_to_string(sandbox.repo().join("notes")).expect("notes");
    assert_eq!(notes, "old\n");
}
