//! Pure task rules: lifecycle, business state, brief validation, backlog order and rerun.

mod brief;
mod intake;
mod lifecycle;
mod queue;
mod rerun;
mod state;

pub use brief::{Brief, invalid_brief_fields, is_valid_title};
pub use intake::{
    ANALYST_SCHEMA_VERSION, AnalystInput, AnalystMessage, AnalystOutput, AuthorKind, BriefPatch,
    Content, FailureCode, FieldChange, IntakeFacts, IntakeStatus, JobState, Merge, ThreadState,
    intake_status, invalid_output_fields, is_valid_reply_text, is_valid_source_text, merge_patch,
    provisional_title,
};
pub use lifecycle::{ParseLifecycleError, TaskLifecycle, can_transition_task, is_queueable};
pub use queue::{Placement, place};
pub use rerun::{is_unblocked, rerun_allowed};
pub use state::{TaskState, derive, is_startable};
