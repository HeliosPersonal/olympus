pub const APPEND_ONLY_TABLES: &[&str] = &[
    "workflow_revision",
    "execution_history",
    "audit_event",
    "audit_checkpoint",
    "approval",
    "request_key",
];
pub const MUTABLE_TABLES: &[&str] = &["project", "task", "run", "step", "attempt"];
