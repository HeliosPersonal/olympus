//! The tool boundary between the CLI container and the sandbox container.

pub mod client;
mod exec;
mod files;
pub mod mcp;
mod repo;
pub mod server;

pub use files::SandboxFiles;

use std::io;

use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt};

/// Why the sandbox or the forwarder does not do what was asked.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct Refusal(String);

fn refusal(reason: impl Into<String>) -> Refusal {
    Refusal(reason.into())
}

/// The longest request line.
const MAX_REQUEST_BYTES: u64 = 2 * 1024 * 1024;
/// The longest reply line.
const MAX_REPLY_BYTES: u64 = 15 * 1024 * 1024;
/// The largest file that the sandbox reads.
const MAX_FILE_BYTES: u64 = 10 * 1024 * 1024;
/// The longest run of a test command.
const MAX_TEST_MS: u64 = 1_800_000;

/// One line without its line break, `None` at the end of the input. A line that is longer than
/// `max` or that ends without a line break is an error.
async fn read_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    max: u64,
) -> io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    reader
        .take(max.saturating_add(1))
        .read_until(b'\n', &mut line)
        .await?;
    if line.is_empty() {
        return Ok(None);
    }
    if line.pop() != Some(b'\n') || line.len() as u64 > max {
        return Err(io::Error::from(io::ErrorKind::InvalidData));
    }
    Ok(Some(line))
}
