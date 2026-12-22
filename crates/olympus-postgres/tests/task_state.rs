//! AC-12 `PgTaskBoard` and `PgProjectRegistry` on a disposable PostgreSQL (rust-core T12).

// reason: test code may read the wall clock
#![allow(clippy::disallowed_methods)]

mod stranded;

#[path = "task_state/support.rs"]
mod support;

#[path = "task_state/intake.rs"]
mod intake;
#[path = "task_state/lifecycle.rs"]
mod lifecycle;
#[path = "task_state/ordering.rs"]
mod ordering;
#[path = "task_state/rerun.rs"]
mod rerun;
#[path = "task_state/rerun_recovery.rs"]
mod rerun_recovery;
#[path = "task_state/schema.rs"]
mod schema;
#[path = "task_state/start.rs"]
mod start;
#[path = "task_state/state.rs"]
mod state;
