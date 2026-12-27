//! The agent runtime: the Claude Code adapter and what an agent Job needs around it.

pub mod checks;
mod claude;
mod directory_api;
mod failure;
mod files;
pub mod http_api;
mod probe;
mod process;
mod replay;
pub mod sandbox;
mod spans;
mod stream;
mod workspace;

pub use claude::ClaudeCodeClient;
pub use directory_api::DirectoryAgentApi;
pub use files::FsWorkspaceFiles;
pub use process::{CommandOutput, CommandRunner, CommandSpec, ProcessRunner};
pub use replay::ReplayRunner;
pub use spans::TracingSpanSink;
pub use stream::{ParsedRun, parse_stream};
pub use workspace::GitJobWorkspace;
