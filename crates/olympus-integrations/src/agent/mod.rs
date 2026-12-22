//! The agent runtime: the Claude Code adapter and what an agent Job needs around it.

mod claude;
mod failure;
mod files;
mod probe;
mod process;
mod replay;
mod spans;
mod stream;

pub use claude::ClaudeCodeClient;
pub use files::FsWorkspaceFiles;
pub use process::{CommandOutput, CommandRunner, CommandSpec, ProcessRunner};
pub use replay::ReplayRunner;
pub use spans::TracingSpanSink;
pub use stream::{ParsedRun, parse_stream};
