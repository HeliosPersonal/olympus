//! The executor in the sandbox container.

use std::{
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use olympus_domain::agent_contract::{SandboxReply, SandboxRequest};
use tokio::{
    io::{AsyncWriteExt, BufReader},
    net::{UnixListener, UnixStream},
};

use super::{
    MAX_REQUEST_BYTES, MAX_TEST_MS,
    exec::Processes,
    read_line,
    repo::{Repository, refused},
};

/// A connection that sends nothing holds up the others, so it is dropped.
const IDLE_LIMIT: Duration = Duration::from_secs(10);

struct Executor {
    repo: PathBuf,
    processes: Processes,
    quiesced: bool,
}

/// Keeps a test command, which runs as the same user, from tracing this process and from reading
/// its `/proc` entries. Call it before [`serve`]. Only Linux has the flag.
pub fn deny_inspection() -> io::Result<()> {
    #[cfg(target_os = "linux")]
    nix::sys::prctl::set_dumpable(false)?;
    Ok(())
}

/// Serves requests on `socket` for the repository `repo` until the future is dropped. One
/// request at a time.
pub async fn serve(socket: &Path, repo: &Path) -> io::Result<()> {
    match tokio::fs::remove_file(socket).await {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let listener = UnixListener::bind(socket)?;
    let mut executor = Executor {
        repo: repo.to_path_buf(),
        processes: Processes::default(),
        quiesced: false,
    };
    loop {
        let (stream, _) = listener.accept().await?;
        if let Err(error) = executor.connection(stream).await {
            tracing::warn!(%error, "a sandbox connection failed");
        }
    }
}

impl Executor {
    async fn connection(&mut self, stream: UnixStream) -> io::Result<()> {
        let mut stream = BufReader::new(stream);
        loop {
            let line = tokio::time::timeout(IDLE_LIMIT, read_line(&mut stream, MAX_REQUEST_BYTES));
            let Ok(line) = line.await else {
                return Ok(());
            };
            let Some(line) = line? else {
                return Ok(());
            };
            let reply = match serde_json::from_slice(&line) {
                Ok(request) => self.answer(request).await,
                Err(_) => refused("the request is not understood"),
            };
            let mut line = serde_json::to_vec(&reply)?;
            line.push(b'\n');
            stream.get_mut().write_all(&line).await?;
        }
    }

    async fn answer(&mut self, request: SandboxRequest) -> SandboxReply {
        if self.quiesced {
            return refused("the sandbox takes no more work");
        }
        match request {
            SandboxRequest::Quiesce => {
                self.quiesced = true;
                if self.processes.quiesce().await {
                    SandboxReply::Done
                } else {
                    refused("the processes did not end in time")
                }
            }
            SandboxRequest::Test {
                command,
                timeout_ms,
            } => {
                let limit = Duration::from_millis(timeout_ms.min(MAX_TEST_MS));
                self.processes
                    .run(&command, &self.repo, limit)
                    .await
                    .unwrap_or_else(|error| refused(format!("the command did not run: {error}")))
            }
            // Blocks this process, which serves one request at a time anyway.
            file_request => Repository::open(&self.repo)
                .and_then(|repo| repo.answer(file_request))
                .unwrap_or_else(|reason| refused(reason.to_string())),
        }
    }
}
