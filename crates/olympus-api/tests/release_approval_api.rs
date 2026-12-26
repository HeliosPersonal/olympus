//! constant-learning-poc T5, AC-05: the approval decision, view, revoke and guard routes.
// reason: test code may read the wall clock and serve a fake issuer
#![allow(clippy::disallowed_methods)]

#[path = "release_approval_api/approving.rs"]
mod approving;
#[path = "release_approval_api/guard.rs"]
mod guard;
#[path = "release_approval_api/keys.rs"]
mod keys;
#[path = "release_approval_api/support.rs"]
mod support;
