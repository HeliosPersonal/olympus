#[derive(Debug, PartialEq, Eq)]
pub enum CancelOutcome {
    Requested { cancelling: bool },
    AlreadyTerminal,
    AlreadyRequested,
}
