//! Port of the decision inbox.

use async_trait::async_trait;
use olympus_domain::{
    ids::ProjectId,
    inbox::{InboxItem, InboxKind},
};

use crate::reads::{ProjectScope, ReadError};

#[derive(Debug, Clone)]
pub struct InboxFilter {
    /// Empty means all kinds.
    pub kinds: Vec<InboxKind>,
    pub project_id: Option<ProjectId>,
    pub limit: i64,
}

#[derive(Debug)]
pub struct InboxPage {
    pub items: Vec<InboxItem>,
    /// Matching items before the limit.
    pub total: i64,
}

/// Pending decisions, oldest first. Items are never redacted here.
#[async_trait]
pub trait DecisionInbox: Send + Sync {
    async fn list(
        &self,
        scope: &ProjectScope,
        filter: &InboxFilter,
    ) -> Result<InboxPage, ReadError>;
    /// `None` when the item is absent or outside `scope`.
    async fn get(
        &self,
        scope: &ProjectScope,
        item_id: &str,
    ) -> Result<Option<InboxItem>, ReadError>;
}
