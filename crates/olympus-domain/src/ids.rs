use uuid::Uuid;
macro_rules! ids { ($($name:ident),*) => { $(
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct $name(pub Uuid);
impl $name { pub fn as_uuid(&self) -> Uuid { self.0 } pub fn from_uuid(value: Uuid) -> Self { Self(value) } }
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
    SignalId,
    CandidateId,
    ReleaseTargetId
);
