use crate::ids::MemberId;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Actor {
    Owner(MemberId),
    Observer(MemberId),
    Machine(String),
    Orchestrator(String),
    System,
}

impl Actor {
    pub fn as_history_string(&self) -> String {
        match self {
            Self::Owner(id) => format!("owner:{id}"),
            Self::Observer(id) => format!("observer:{id}"),
            Self::Machine(name) => format!("machine:{name}"),
            Self::Orchestrator(id) => format!("orchestrator:{id}"),
            Self::System => "system".to_owned(),
        }
    }
}
