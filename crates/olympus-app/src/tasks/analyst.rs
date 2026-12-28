//! Port of the analyst that drafts a task brief from free text.

use async_trait::async_trait;
use olympus_domain::tasks::{AnalystInput, AnalystOutput, FailureCode};

/// Receives task data only: no repository, deployment, approval or write tools.
#[async_trait]
pub trait TaskAnalyst: Send + Sync {
    async fn analyze(&self, input: AnalystInput) -> Result<AnalystOutput, FailureCode>;
}
