//! The stdio MCP server that forwards tool calls to the sandbox.

use std::{io, path::Path};

use olympus_domain::{agent_contract::TaskEnvelope, redact::SecretRegistry};
use tokio::io::{AsyncBufRead, AsyncWrite};

/// Answers `input` line by line on `output` until `input` ends.
pub async fn serve<R, W>(
    input: R,
    output: W,
    socket: &Path,
    env: &TaskEnvelope,
    registry: &SecretRegistry,
) -> io::Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    // Stub (agent-delivery/T15 RED).
    let _ = (input, output, socket, env, registry);
    Err(io::Error::other("not implemented"))
}
