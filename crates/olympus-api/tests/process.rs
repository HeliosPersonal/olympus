//! Process acceptance tests for the `olympus-api` binary (AC-01, T1).
//!
//! The binary is spawned on `127.0.0.1:0`. Its stdout started line reports the
//! bound address. Shutdown is tested with SIGTERM, never with SIGKILL.

#![cfg(unix)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use serde_json::Value;

const TIMEOUT: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(50);

/// Kills the child only when a test panics before it has exited. Graceful
/// shutdown is always tested through SIGTERM.
struct Server {
    child: Child,
    _artifact_root: tempfile::TempDir,
}

impl Drop for Server {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn spawn_api(bind: &str) -> Server {
    let artifact_root = tempfile::TempDir::new().expect("artifact root");
    let child = Command::new(env!("CARGO_BIN_EXE_olympus-api"))
        .env("OLYMPUS_API_BIND", bind)
        .env("OLYMPUS_ENV", "development")
        .env("OLYMPUS_ALLOWED_HOSTS", "localhost")
        .env("OLYMPUS_ARTIFACT_ROOT", artifact_root.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("olympus-api must spawn");
    Server {
        child,
        _artifact_root: artifact_root,
    }
}

/// Reads the first stdout line within 5 s. The reader keeps draining stdout
/// afterwards so later log writes never hit a closed pipe.
fn read_started_line(child: &mut Child) -> Value {
    let stdout = child.stdout.take().expect("stdout must be piped");
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut first = String::new();
        let _ = reader.read_line(&mut first);
        let _ = tx.send(first);
        let _ = std::io::copy(&mut reader, &mut std::io::sink());
    });
    let line = rx
        .recv_timeout(TIMEOUT)
        .expect("olympus-api must print the started line within 5 s");
    serde_json::from_str(line.trim())
        .unwrap_or_else(|e| panic!("started line is not JSON: {line:?}: {e}"))
}

fn wait_for_exit(child: &mut Child) -> ExitStatus {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if let Some(status) = child.try_wait().expect("try_wait must not fail") {
            return status;
        }
        assert!(
            Instant::now() < deadline,
            "olympus-api did not exit within 5 s of SIGTERM"
        );
        thread::sleep(POLL);
    }
}

fn send_sigterm(child: &Child) {
    kill(Pid::from_raw(child.id() as i32), Signal::SIGTERM).expect("SIGTERM must be delivered");
}

/// Sends a raw HTTP/1.1 GET and returns the full response text.
fn http_get(addr: SocketAddr, path: &str) -> String {
    let mut stream = TcpStream::connect(addr).expect("olympus-api must accept connections");
    stream
        .set_read_timeout(Some(TIMEOUT))
        .expect("read timeout must be set");
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
    )
    .expect("request must be written");
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .expect("response must be read within 5 s");
    response
}

#[test]
fn api_serves_healthz_alone() {
    // Only olympus-api is spawned. No orchestrator process is started.
    let mut server = spawn_api("127.0.0.1:0");
    let started = read_started_line(&mut server.child);
    assert_eq!(started["event"], "started");
    assert_eq!(started["service"], "olympus-api");

    let addr: SocketAddr = started["addr"]
        .as_str()
        .expect("started line must carry addr")
        .parse()
        .expect("addr must be ip:port");
    assert_ne!(addr.port(), 0, "the bound port must be reported, not 0");

    let response = http_get(addr, "/healthz");
    assert!(
        response.starts_with("HTTP/1.1 200"),
        "GET /healthz must return 200, got: {response}"
    );
    let body = response
        .split_once("\r\n\r\n")
        .map(|(_, body)| body)
        .expect("response must have a body");
    let json: Value = serde_json::from_str(body).expect("healthz body must be JSON");
    assert_eq!(json["status"], "ok");
    assert_eq!(json["service"], "olympus-api");

    send_sigterm(&server.child);
    wait_for_exit(&mut server.child);
}

#[test]
fn api_exits_zero_on_sigterm() {
    let mut server = spawn_api("127.0.0.1:0");
    let _started = read_started_line(&mut server.child);

    send_sigterm(&server.child);
    let status = wait_for_exit(&mut server.child);
    assert_eq!(
        status.code(),
        Some(0),
        "olympus-api must exit 0 after SIGTERM, got {status:?}"
    );
}

#[test]
fn api_exits_nonzero_when_artifact_root_is_missing() {
    let output = Command::new(env!("CARGO_BIN_EXE_olympus-api"))
        .env("OLYMPUS_API_BIND", "127.0.0.1:0")
        .env("OLYMPUS_ENV", "development")
        .env("OLYMPUS_ALLOWED_HOSTS", "localhost")
        .env_remove("OLYMPUS_ARTIFACT_ROOT")
        .stdin(Stdio::null())
        .output()
        .expect("olympus-api must run");
    assert!(
        !output.status.success(),
        "startup must fail without an artifact root"
    );
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        text.contains("OLYMPUS_ARTIFACT_ROOT"),
        "message was: {text}"
    );
}
