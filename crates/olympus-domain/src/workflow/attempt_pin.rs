//! Which role attempts may pin the run's brief and context pack.

use uuid::Uuid;

use super::roles::Role;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PinRejection {
    #[error("role {} pins no inputs", .0.as_str())]
    RoleNotPinned(Role),
    #[error("the run has no accepted brief")]
    NoBrief,
    #[error("no context pack for source revision {source_revision:?}")]
    NoContextPack { source_revision: String },
    #[error("the brief cites a pack of {pack_source:?}, not of {source_revision:?}")]
    ContextPackStale {
        pack_source: String,
        source_revision: String,
    },
}

/// Whether `role` may pin the current brief for work on `source_revision`.
///
/// `brief_pack` is the pack the current brief cites, with its source revision.
pub fn decide_pin(
    role: Role,
    brief_pack: Option<(Uuid, &str)>,
    pack_for_source: Option<Uuid>,
    source_revision: &str,
) -> Result<(), PinRejection> {
    if !matches!(role, Role::Developer | Role::Qa | Role::Oracle) {
        return Err(PinRejection::RoleNotPinned(role));
    }
    let (_, pack_source) = brief_pack.ok_or(PinRejection::NoBrief)?;
    if pack_for_source.is_none() {
        return Err(PinRejection::NoContextPack {
            source_revision: source_revision.to_owned(),
        });
    }
    if pack_source != source_revision {
        return Err(PinRejection::ContextPackStale {
            pack_source: pack_source.to_owned(),
            source_revision: source_revision.to_owned(),
        });
    }
    Ok(())
}
