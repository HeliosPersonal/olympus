#[test]
fn existing_paths_are_identical_to_domain_types() {
    let _: fn(
        olympus_domain::workflow::failure::FailureClass,
    ) -> olympus_core::workflow::receipts::FailureClass = |v| v;
    let _: fn(
        olympus_core::workflow::receipts::FailureClass,
    ) -> olympus_domain::workflow::failure::FailureClass = |v| v;
    let _: fn(
        olympus_domain::workflow::step_result::StepResult,
    ) -> olympus_core::workflow::receipts::StepResult = |v| v;
    let _: fn(
        olympus_core::workflow::receipts::StepResult,
    ) -> olympus_domain::workflow::step_result::StepResult = |v| v;
    let _: fn(
        olympus_domain::workflow::step_result::ArtifactRef,
    ) -> olympus_core::workflow::receipts::ArtifactRef = |v| v;
    let _: fn(
        olympus_core::workflow::receipts::ArtifactRef,
    ) -> olympus_domain::workflow::step_result::ArtifactRef = |v| v;
    let _: fn(
        olympus_domain::workflow::step_result::StepReceipt,
    ) -> olympus_core::workflow::receipts::StepReceipt = |v| v;
    let _: fn(
        olympus_core::workflow::receipts::StepReceipt,
    ) -> olympus_domain::workflow::step_result::StepReceipt = |v| v;
    let _: fn(
        olympus_domain::workflow::step_result::CommitOutcome,
    ) -> olympus_core::workflow::receipts::CommitOutcome = |v| v;
    let _: fn(
        olympus_core::workflow::receipts::CommitOutcome,
    ) -> olympus_domain::workflow::step_result::CommitOutcome = |v| v;
    let _: fn(
        olympus_domain::workflow::retry::RetryDecision,
    ) -> olympus_core::workflow::retry::RetryDecision = |v| v;
    let _: fn(
        olympus_core::workflow::retry::RetryDecision,
    ) -> olympus_domain::workflow::retry::RetryDecision = |v| v;
    let _: fn(
        olympus_domain::workflow::signals::SignalKind,
    ) -> olympus_core::workflow::signals::SignalKind = |v| v;
    let _: fn(
        olympus_core::workflow::signals::SignalKind,
    ) -> olympus_domain::workflow::signals::SignalKind = |v| v;
    let _: fn(
        olympus_domain::workflow::signals::SignalOutcome,
    ) -> olympus_core::workflow::signals::SignalOutcome = |v| v;
    let _: fn(
        olympus_core::workflow::signals::SignalOutcome,
    ) -> olympus_domain::workflow::signals::SignalOutcome = |v| v;
    let _: fn(
        olympus_domain::workflow::signals::RejectReason,
    ) -> olympus_core::workflow::signals::RejectReason = |v| v;
    let _: fn(
        olympus_core::workflow::signals::RejectReason,
    ) -> olympus_domain::workflow::signals::RejectReason = |v| v;
    let _: fn(
        olympus_domain::workflow::timers::TimerKind,
    ) -> olympus_core::workflow::timers::TimerKind = |v| v;
    let _: fn(
        olympus_core::workflow::timers::TimerKind,
    ) -> olympus_domain::workflow::timers::TimerKind = |v| v;
    let _: fn(
        olympus_domain::workflow::cancel::CancelOutcome,
    ) -> olympus_core::workflow::cancel::CancelOutcome = |v| v;
    let _: fn(
        olympus_core::workflow::cancel::CancelOutcome,
    ) -> olympus_domain::workflow::cancel::CancelOutcome = |v| v;
    let _: fn(
        olympus_domain::workflow::operations::OperationState,
    ) -> olympus_core::workflow::operations::OperationState = |v| v;
    let _: fn(
        olympus_core::workflow::operations::OperationState,
    ) -> olympus_domain::workflow::operations::OperationState = |v| v;
    let _: fn(
        olympus_domain::storage::claims::ClaimRef,
    ) -> olympus_core::storage::claims::ClaimRef = |v| v;
    let _: fn(
        olympus_core::storage::claims::ClaimRef,
    ) -> olympus_domain::storage::claims::ClaimRef = |v| v;
    let _: fn(
        olympus_domain::workflow::failure::FailureClass,
        i32,
        i32,
    ) -> olympus_domain::workflow::retry::RetryDecision =
        olympus_core::workflow::retry::decide_retry;
}
