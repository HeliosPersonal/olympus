use uuid::Uuid;
pub fn new_id() -> Uuid {
    Uuid::now_v7()
}
macro_rules! ids { ($($name:ident),*) => { $(
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, sqlx::Type)]
#[serde(transparent)]
#[sqlx(transparent)]
pub struct $name(pub Uuid);
impl std::fmt::Display for $name { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { self.0.fmt(f) } }
impl std::str::FromStr for $name { type Err = uuid::Error; fn from_str(s: &str) -> Result<Self, Self::Err> { s.parse().map(Self) } }
)* } }
ids!(
    ProjectId,
    TaskId,
    WorkflowRevisionId,
    RunId,
    StepId,
    AttemptId,
    ArtifactId,
    MemberId,
    SignalId
);
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_uuid_v7() {
        let mut previous = new_id();
        assert_eq!(previous.get_version_num(), 7);
        for _ in 0..1000 {
            std::thread::sleep(std::time::Duration::from_millis(1));
            let next = new_id();
            assert_eq!(next.get_version_num(), 7);
            assert!(next > previous);
            previous = next;
        }
    }
}
