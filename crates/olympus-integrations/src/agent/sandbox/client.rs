//! One request to the sandbox.

use std::{path::Path, time::Duration};

use olympus_domain::agent_contract::{AdapterFailure, SandboxReply, SandboxRequest};

/// Sends `request` and waits at most `limit` for the reply.
pub async fn call(
    socket: &Path,
    request: &SandboxRequest,
    limit: Duration,
) -> Result<SandboxReply, AdapterFailure> {
    // Stub (agent-delivery/T15 RED).
    let _ = (socket, request, limit);
    Err(AdapterFailure::Timeout)
}
