//! The executor in the sandbox container.

use std::{io, path::Path};

/// Serves requests on `socket` for the repository `repo` until the future is dropped.
pub async fn serve(socket: &Path, repo: &Path) -> io::Result<()> {
    // Stub (agent-delivery/T15 RED).
    let _ = (socket, repo);
    Err(io::Error::other("not implemented"))
}
