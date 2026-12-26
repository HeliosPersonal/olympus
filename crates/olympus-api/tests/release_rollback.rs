//! constant-learning-poc T9, AC-09: a regressed release gets a rollback proposal that only the
//! owner can approve.

// The world of the command cases is shared; these cases do not use all of it.
#[allow(dead_code)]
#[path = "telegram_commands/support.rs"]
mod support;

#[path = "release_rollback/approval.rs"]
mod approval;
#[path = "release_rollback/message.rs"]
mod message;
#[path = "release_rollback/proposal.rs"]
mod proposal;
#[path = "release_rollback/review.rs"]
mod review;
#[path = "release_rollback/scene.rs"]
mod scene;
#[path = "release_rollback/statement.rs"]
mod statement;
