pub const APPEND_ONLY_TABLES: &[&str] = &[
    "workflow_revision",
    "execution_history",
    "audit_event",
    "audit_checkpoint",
    "approval",
    "request_key",
    "step_receipt",
    "step_receipt_artifact",
    "finding",
];
pub const MUTABLE_TABLES: &[&str] = &[
    "project",
    "task",
    "run",
    "step",
    "attempt",
    "operation",
    "timer",
    "signal",
];
