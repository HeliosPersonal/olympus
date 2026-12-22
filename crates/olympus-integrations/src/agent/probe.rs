//! Asks the installed CLI what it supports and which candidate models answer.

use std::{collections::BTreeMap, path::Path, time::Duration};

use olympus_domain::agent_contract::{
    AdapterFailure, ClientProbe, ConfigProblem, ModelSource, ProbedModel,
};

use super::{
    claude::{ClaudeCodeClient, base_args},
    stream::parse_stream,
};

const LIMIT: Duration = Duration::from_secs(120);
const PROMPT: &str = "Reply with OK.";
/// Feature name and the flag that shows it in the help text.
const FEATURES: [(&str, &str); 6] = [
    ("stream_json_output", "--output-format"),
    ("per_tool_allowlist", "--allowedTools"),
    ("tool_restriction", "--tools"),
    ("setting_sources", "--setting-sources"),
    ("strict_mcp_config", "--strict-mcp-config"),
    ("permission_mode", "--permission-mode"),
];

impl ClaudeCodeClient {
    pub(super) async fn probe_client(
        &self,
        candidates: &[String],
        workdir: &Path,
    ) -> Result<ClientProbe, AdapterFailure> {
        // A candidate must not be read as a flag, so all are checked before anything runs.
        if candidates
            .iter()
            .any(|m| m.is_empty() || m.starts_with('-'))
        {
            return Err(AdapterFailure::Configuration(ConfigProblem::Invalid(
                "model",
            )));
        }
        let failed = |error: std::io::Error| AdapterFailure::Execution(error.to_string());
        let client_version = self.version(workdir, LIMIT).await?;
        let spec = self.command(vec!["--help".to_owned()], workdir, Vec::new());
        let help = self.runner.run(spec, LIMIT).await.map_err(failed)?;
        if help.exit_code != Some(0) {
            return Err(AdapterFailure::Execution("--help failed".to_owned()));
        }
        let help = String::from_utf8_lossy(&help.stdout);
        let features: BTreeMap<String, bool> = FEATURES
            .iter()
            .map(|(name, flag)| ((*name).to_owned(), help.contains(flag)))
            .collect();

        let mut models = Vec::new();
        for model in candidates {
            let spec = self.command(base_args(model, 1, ""), workdir, PROMPT.as_bytes().to_vec());
            let output = self.runner.run(spec, LIMIT).await.map_err(failed)?;
            let lines: Vec<String> = String::from_utf8_lossy(&output.stdout)
                .lines()
                .map(str::to_owned)
                .collect();
            // The reset time of a quota failure is not used, so any instant does.
            let parsed = parse_stream(
                &lines,
                &output.stderr,
                output.exit_code,
                model,
                Default::default(),
            );
            let available = parsed.failure.is_none() && !output.timed_out && !output.truncated;
            let resolved = (available && parsed.resolved_model.source == ModelSource::Stream)
                .then_some(parsed.resolved_model.name);
            models.push(ProbedModel {
                requested: model.clone(),
                available,
                resolved,
            });
        }
        Ok(ClientProbe {
            client_version,
            features,
            models,
        })
    }
}
