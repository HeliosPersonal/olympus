//! `register-project`: the flags and the use of the project registry.

use std::io::Write;

use olympus_app::projects::{ProjectError, ProjectRegistry};
use olympus_domain::{
    domain::actor::Actor,
    project::{is_valid_project_name, is_valid_slug},
};
use serde_json::json;

#[derive(Debug, PartialEq, Eq)]
pub struct Registration {
    pub slug: String,
    pub name: String,
}

#[derive(Debug, thiserror::Error)]
pub enum RegisterError {
    #[error(transparent)]
    Project(#[from] ProjectError),
    #[error("cannot write the result: {0}")]
    Output(#[from] std::io::Error),
}

/// The flags after the command name, `None` for a bad or missing flag or value.
pub fn parse(flags: &[String]) -> Option<Registration> {
    let [first, first_value, second, second_value] = flags else {
        return None;
    };
    let (slug, name) = match (first.as_str(), second.as_str()) {
        ("--slug", "--name") => (first_value, second_value),
        ("--name", "--slug") => (second_value, first_value),
        _ => return None,
    };
    (is_valid_slug(slug) && is_valid_project_name(name)).then(|| Registration {
        slug: slug.clone(),
        name: name.clone(),
    })
}

pub async fn run(
    registry: &dyn ProjectRegistry,
    registration: &Registration,
) -> Result<(), RegisterError> {
    let actor = Actor::Machine("olympus-admin".into());
    let (project_id, created) = registry
        .register(&registration.slug, &registration.name, &actor)
        .await?;
    let line = json!({"event":"project_registered","project_id":project_id,"slug":registration.slug,"created":created});
    writeln!(std::io::stdout(), "{line}")?;
    Ok(())
}
