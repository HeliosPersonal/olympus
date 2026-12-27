//! Process acceptance test for the `olympus-orchestrator` binary (AC-01, T1).
//!
//! The orchestrator binds no socket. The test holds the API port, starts the
//! orchestrator on that same port and checks that it starts and exits 0 on
//! SIGTERM while the port is still taken.

#![cfg(unix)]

use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use serde_json::{Value, json};

const TIMEOUT: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(50);

/// Kills the child only when a test panics before it has exited.
struct Orchestrator {
    child: Child,
}

impl Drop for Orchestrator {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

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
        .expect("olympus-orchestrator must print the started line within 5 s");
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
            "olympus-orchestrator did not exit within 5 s of SIGTERM"
        );
        thread::sleep(POLL);
    }
}

#[test]
fn orchestrator_runs_while_api_port_is_taken() {
    // Hold the API port so any attempt by the orchestrator to bind it fails.
    let held = TcpListener::bind("127.0.0.1:0").expect("test must hold a local port");
    let port = held.local_addr().expect("local address").port();

    let child = Command::new(env!("CARGO_BIN_EXE_olympus-orchestrator"))
        .env("OLYMPUS_API_BIND", format!("127.0.0.1:{port}"))
        .env("OLYMPUS_ENV", "development")
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("olympus-orchestrator must spawn");
    let mut orchestrator = Orchestrator { child };

    let started = read_started_line(&mut orchestrator.child);
    assert_eq!(
        started,
        json!({"event": "started", "service": "olympus-orchestrator"}),
        "the orchestrator started line must match the contract exactly"
    );

    kill(
        Pid::from_raw(orchestrator.child.id() as i32),
        Signal::SIGTERM,
    )
    .expect("SIGTERM must be delivered");
    let status = wait_for_exit(&mut orchestrator.child);
    assert_eq!(
        status.code(),
        Some(0),
        "olympus-orchestrator must exit 0 after SIGTERM while the API port is held, got {status:?}"
    );

    // The held port is still owned by this test after the orchestrator exits.
    assert_eq!(
        held.local_addr().expect("local address").port(),
        port,
        "the test must still hold the API port"
    );
}
