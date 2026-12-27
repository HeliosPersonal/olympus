//! One request to the sandbox.

use std::{io, path::Path, time::Duration};

use olympus_domain::agent_contract::{AdapterFailure, SandboxReply, SandboxRequest};
use tokio::{
    io::{AsyncWriteExt, BufReader},
    net::UnixStream,
};

use super::{MAX_REPLY_BYTES, read_line};

/// Sends `request` and waits at most `limit` for the reply. The reply is untrusted data.
pub async fn call(
    socket: &Path,
    request: &SandboxRequest,
    limit: Duration,
) -> Result<SandboxReply, AdapterFailure> {
    tokio::time::timeout(limit, exchange(socket, request))
        .await
        .map_err(|_| AdapterFailure::Timeout)?
        .map_err(|error| AdapterFailure::Execution(format!("the sandbox: {error}")))
}

async fn exchange(socket: &Path, request: &SandboxRequest) -> io::Result<SandboxReply> {
    let mut stream = BufReader::new(UnixStream::connect(socket).await?);
    let mut line = serde_json::to_vec(request)?;
    line.push(b'\n');
    stream.get_mut().write_all(&line).await?;
    let reply = read_line(&mut stream, MAX_REPLY_BYTES)
        .await?
        .ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))?;
    Ok(serde_json::from_slice(&reply)?)
}
