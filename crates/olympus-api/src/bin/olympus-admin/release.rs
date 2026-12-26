//! `register-release-target`: the flags, the file and the use of the release port.

use std::io::Write;
use std::path::PathBuf;

use olympus_app::release::{EvidenceError, NewReleaseTarget, ReleaseEvidence};
use olympus_domain::domain::actor::Actor;
use serde_json::json;

pub struct ReleaseCommand {
    slug: String,
    file: PathBuf,
}

#[derive(Debug, thiserror::Error)]
pub enum ReleaseError {
    #[error("cannot read the release target file: {0}")]
    File(std::io::Error),
    #[error("invalid release target file: {0}")]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Evidence(#[from] EvidenceError),
    #[error("cannot write the result: {0}")]
    Output(std::io::Error),
}

impl ReleaseError {
    /// Whether the caller's input was refused.
    pub fn is_usage(&self) -> bool {
        matches!(
            self,
            Self::File(_)
                | Self::Json(_)
                | Self::Evidence(EvidenceError::InvalidTarget | EvidenceError::UnknownProject)
        )
    }
}

/// The command with its flags in any order, `None` for another command or bad flags.
pub fn parse(name: &str, flags: &[String]) -> Option<ReleaseCommand> {
    if name != "register-release-target" {
        return None;
    }
    let (mut slug, mut file) = (None, None);
    for pair in flags.chunks(2) {
        let [flag, value] = pair else { return None };
        let slot = match flag.as_str() {
            "--slug" => &mut slug,
            "--file" => &mut file,
            _ => return None,
        };
        if slot.replace(value.clone()).is_some() {
            return None;
        }
    }
    Some(ReleaseCommand {
        slug: slug?,
        file: file?.into(),
    })
}

/// Reads the target before a connection is opened.
pub fn read(command: &ReleaseCommand) -> Result<NewReleaseTarget, ReleaseError> {
    let text = std::fs::read_to_string(&command.file).map_err(ReleaseError::File)?;
    Ok(serde_json::from_str(&text)?)
}

pub async fn run(
    release: &dyn ReleaseEvidence,
    command: &ReleaseCommand,
    target: NewReleaseTarget,
) -> Result<(), ReleaseError> {
    let actor = Actor::Machine("olympus-admin".into());
    let target_id = target.target_id.clone();
    let (project_id, created) = release
        .register_release_target(&actor, &command.slug, target)
        .await?;
    let line = json!({"event":"release_target_registered","project_id":project_id,"target_id":target_id,"created":created});
    writeln!(std::io::stdout(), "{line}").map_err(ReleaseError::Output)?;
    Ok(())
}
