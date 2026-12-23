//! Storage port of the operation rows that reserve an external write under a stable key.

use async_trait::async_trait;
use olympus_domain::{
    domain::actor::Actor,
    tools::{BlockReason, ToolDenied},
    workflow::operations::OperationState,
};
use uuid::Uuid;

use super::{
    execute::CallEnd,
    ports::{ToolCall, ToolLedgerError},
};

/// An operation row as a caller last saw it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationRecord {
    pub id: Uuid,
    pub key: String,
    pub state: OperationState,
    pub expected_revision: String,
    pub dispatch_count: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reservation {
    /// No operation holds the key.
    Absent,
    /// The caller made the reservation and may send.
    Fresh(OperationRecord),
    /// Someone else holds the key, or the call has ended.
    Held,
    /// The call ended with the operation.
    Settled(CallEnd),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DispatchGate {
    /// Exactly one write may follow.
    Go(OperationRecord),
    Denied(ToolDenied),
    /// Another caller moved the operation or ended the call.
    Taken,
}

/// A call that recovery took.
#[derive(Debug, Clone)]
pub struct Due {
    pub call: ToolCall,
    pub operation: Option<OperationRecord>,
    /// No other performing call points to the operation.
    pub last_call: bool,
    /// The call is too old to be retried after an error of `prepare`.
    pub expired: bool,
}

/// Each method is one transaction. A method that acts on a record changes nothing unless the
/// call still performs the open operation and the record still holds its number of sends.
#[async_trait]
pub trait OperationLedger: Send + Sync {
    /// Attaches the call to the operation of its key, when there is one.
    async fn join(&self, actor: &Actor, call: &ToolCall) -> Result<Reservation, ToolLedgerError>;

    /// Reserves the key of the call, or attaches it as `join` does.
    async fn reserve(
        &self,
        actor: &Actor,
        call: &ToolCall,
        expected_revision: &str,
    ) -> Result<Reservation, ToolLedgerError>;

    /// Counts a send, after the authority of the call is checked again.
    async fn mark_dispatched(
        &self,
        actor: &Actor,
        call: &ToolCall,
        operation: &OperationRecord,
    ) -> Result<DispatchGate, ToolLedgerError>;

    async fn mark_uncertain(
        &self,
        call: &ToolCall,
        operation: &OperationRecord,
    ) -> Result<(), ToolLedgerError>;

    /// Releases the key, when nothing can have been applied. Returns whether the guard held.
    async fn refused(
        &self,
        actor: &Actor,
        call: &ToolCall,
        operation: &OperationRecord,
        reason: &'static str,
    ) -> Result<bool, ToolLedgerError>;

    async fn mark_unreadable(
        &self,
        actor: &Actor,
        call: &ToolCall,
        operation: &OperationRecord,
    ) -> Result<(), ToolLedgerError>;

    /// Returns whether the guard held.
    async fn block(
        &self,
        actor: &Actor,
        call: &ToolCall,
        operation: &OperationRecord,
        reason: BlockReason,
    ) -> Result<bool, ToolLedgerError>;

    /// Takes the next open operation that is due, else the next abandoned call without one.
    async fn take_due(&self, actor: &Actor) -> Result<Option<Due>, ToolLedgerError>;
}
