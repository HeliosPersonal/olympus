#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_transition_table_is_closed() {
        use RunStatus::*;
        let states = [Running, Blocked, Cancelling, Cancelled, Succeeded, Failed];
        let allowed = [
            (Running, Blocked),
            (Running, Cancelling),
            (Running, Succeeded),
            (Running, Failed),
            (Blocked, Running),
            (Blocked, Cancelling),
            (Blocked, Failed),
            (Cancelling, Cancelled),
        ];
        for &from in &states {
            for &to in &states {
                assert_eq!(can_transition_run(from, to), allowed.contains(&(from, to)));
            }
        }
        use StepStatus as S;
        let states = [
            S::Pending,
            S::Ready,
            S::Claimed,
            S::Blocked,
            S::Waiting,
            S::Succeeded,
            S::Failed,
            S::Rejected,
            S::Cancelled,
        ];
        let allowed = [
            (S::Pending, S::Ready),
            (S::Pending, S::Cancelled),
            (S::Ready, S::Claimed),
            (S::Ready, S::Blocked),
            (S::Ready, S::Cancelled),
            (S::Claimed, S::Succeeded),
            (S::Claimed, S::Failed),
            (S::Claimed, S::Rejected),
            (S::Claimed, S::Blocked),
            (S::Claimed, S::Waiting),
            (S::Claimed, S::Ready),
            (S::Claimed, S::Cancelled),
            (S::Waiting, S::Succeeded),
            (S::Waiting, S::Failed),
            (S::Waiting, S::Rejected),
            (S::Waiting, S::Ready),
            (S::Waiting, S::Cancelled),
            (S::Blocked, S::Ready),
            (S::Blocked, S::Cancelled),
        ];
        for &from in &states {
            for &to in &states {
                assert_eq!(can_transition_step(from, to), allowed.contains(&(from, to)));
            }
        }
        use AttemptStatus as A;
        let states = [
            A::Started,
            A::Suspended,
            A::Succeeded,
            A::Failed,
            A::Abandoned,
            A::Cancelled,
        ];
        let allowed = [
            (A::Started, A::Suspended),
            (A::Started, A::Succeeded),
            (A::Started, A::Failed),
            (A::Started, A::Abandoned),
            (A::Started, A::Cancelled),
            (A::Suspended, A::Succeeded),
            (A::Suspended, A::Failed),
            (A::Suspended, A::Cancelled),
        ];
        for &from in &states {
            for &to in &states {
                assert_eq!(
                    can_transition_attempt(from, to),
                    allowed.contains(&(from, to))
                );
            }
        }
    }
}
