//! `publish-agent-workflow` and `set-repository`: the flags and the use of the delivery port.

use std::io::Write;

use olympus_app::delivery::ports::{AdminError, DeliveryAdmin};
use olympus_domain::delivery::{is_valid_ci_workflow, is_valid_repository};
use olympus_domain::{agent_jobs::is_pinned_image, domain::actor::Actor};
use serde_json::json;

const DEFAULT_CI_WORKFLOW: &str = "candidate-build.yml";

#[derive(Debug, PartialEq, Eq)]
pub enum DeliveryCommand {
    PublishAgentWorkflow {
        slug: String,
    },
    SetRepository {
        slug: String,
        repository: String,
        ci_workflow: String,
        agent_image: Option<String>,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum DeliveryError {
    #[error(transparent)]
    Admin(#[from] AdminError),
    #[error("cannot write the result: {0}")]
    Output(#[from] std::io::Error),
}

/// The command of `name` with its flags in any order, `None` for another command or a bad,
/// repeated or missing flag or value.
pub fn parse(name: &str, flags: &[String]) -> Option<DeliveryCommand> {
    let (mut slug, mut repository, mut ci_workflow, mut agent_image) = (None, None, None, None);
    for pair in flags.chunks(2) {
        let [flag, value] = pair else { return None };
        let slot = match flag.as_str() {
            "--slug" => &mut slug,
            "--repo" => &mut repository,
            "--ci-workflow" => &mut ci_workflow,
            "--agent-image" => &mut agent_image,
            _ => return None,
        };
        if slot.replace(value.clone()).is_some() {
            return None;
        }
    }
    if agent_image
        .as_deref()
        .is_some_and(|image| !is_pinned_image(image))
    {
        return None;
    }
    match (name, slug, repository, ci_workflow) {
        ("publish-agent-workflow", Some(slug), None, None) if agent_image.is_none() => {
            Some(DeliveryCommand::PublishAgentWorkflow { slug })
        }
        ("set-repository", Some(slug), Some(repository), ci_workflow) => {
            let ci_workflow = ci_workflow.unwrap_or_else(|| DEFAULT_CI_WORKFLOW.into());
            (is_valid_repository(&repository) && is_valid_ci_workflow(&ci_workflow)).then_some(
                DeliveryCommand::SetRepository {
                    slug,
                    repository,
                    ci_workflow,
                    agent_image,
                },
            )
        }
        _ => None,
    }
}

pub async fn run(
    admin: &dyn DeliveryAdmin,
    command: &DeliveryCommand,
) -> Result<(), DeliveryError> {
    let actor = Actor::Machine("olympus-admin".into());
    let line = match command {
        DeliveryCommand::PublishAgentWorkflow { slug } => {
            let (project_id, revision, created) =
                admin.publish_agent_workflow(&actor, slug).await?;
            json!({"event":"workflow_published","project_id":project_id,"workflow_key":"default","revision":revision,"created":created})
        }
        DeliveryCommand::SetRepository {
            slug,
            repository,
            ci_workflow,
            agent_image,
        } => {
            let image = agent_image.as_deref();
            let project_id = admin
                .set_repository(&actor, slug, repository, ci_workflow, image)
                .await?;
            json!({"event":"repository_set","project_id":project_id,"repository":repository,"ci_workflow":ci_workflow,"agent_image":agent_image})
        }
    };
    writeln!(std::io::stdout(), "{line}")?;
    Ok(())
}
