use serde::Deserialize;
#[derive(Default, Deserialize)]
pub struct SourceRule {
    #[serde(default)]
    pub allowed_crates: Vec<String>,
    #[serde(default)]
    pub allowed_files: Vec<String>,
    #[serde(default)]
    pub permit: Vec<Permit>,
    pub max_lines: Option<u32>,
}
#[derive(Default, Deserialize)]
pub struct Permit {
    pub path: String,
    pub lint: Option<String>,
}
#[derive(Default, Deserialize)]
pub struct CiRules {
    pub max_timeout_minutes: Option<u64>,
    #[serde(default)]
    pub permit_write: Vec<CiPermit>,
}
#[derive(Deserialize)]
pub struct CiPermit {
    pub workflow: String,
    pub job: String,
    pub scope: String,
}

use crate::{Rules, Violation};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
};

fn report(out: &mut Vec<Violation>, rule: &str, path: &str, line: u32) {
    out.push(Violation {
        rule: rule.into(),
        path: path.into(),
        line,
        message: rule.into(),
        detail: String::new(),
    });
}
fn line_for(text: &str, needle: &str, job: bool) -> u32 {
    text.lines()
        .position(|line| {
            if job {
                line.trim_start().starts_with(&format!("{needle}:"))
            } else {
                line.contains(needle)
            }
        })
        .map_or(1, |n| u32::try_from(n + 1).unwrap_or(1))
}
enum Node {
    Map {
        path: Vec<String>,
        key: Option<String>,
    },
    Seq {
        path: Vec<String>,
        index: usize,
    },
}
fn node_path(stack: &mut [Node], value: &str) -> Option<Vec<String>> {
    match stack.last_mut()? {
        Node::Map { path, key } => {
            if key.is_none() {
                *key = Some(value.to_owned());
                None
            } else {
                let mut next = path.clone();
                next.push(key.take()?);
                Some(next)
            }
        }
        Node::Seq { path, index } => {
            let mut next = path.clone();
            next.push(index.to_string());
            *index += 1;
            Some(next)
        }
    }
}
fn action_lines(text: &str) -> HashSet<usize> {
    use granit_parser::Event;
    let mut stack = Vec::new();
    let mut lines = HashSet::new();
    for (event, span) in granit_parser::Parser::new_from_str(text).flatten() {
        match event {
            Event::MappingStart { .. } | Event::SequenceStart { .. } => {
                let path = if stack.is_empty() {
                    Vec::new()
                } else {
                    node_path(&mut stack, "").unwrap_or_default()
                };
                if matches!(event, Event::MappingStart { .. }) {
                    stack.push(Node::Map { path, key: None });
                } else {
                    stack.push(Node::Seq { path, index: 0 });
                }
            }
            Event::MappingEnd { .. } | Event::SequenceEnd { .. } => {
                stack.pop();
            }
            Event::Alias { .. } | Event::UnresolvedAlias { .. } => {
                node_path(&mut stack, "");
            }
            Event::Scalar { value, .. } => {
                if let Some(path) = node_path(&mut stack, &value) {
                    let job_use = path.len() == 3 && path[0] == "jobs" && path[2] == "uses";
                    let step_use = path.len() == 5
                        && path[0] == "jobs"
                        && path[2] == "steps"
                        && path[4] == "uses";
                    if job_use || step_use {
                        lines.insert(span.start.line());
                    }
                }
            }
            _ => {}
        }
    }
    lines
}
fn named(v: &Value) -> bool {
    v.as_str()
        .is_some_and(|s| s.chars().next().is_some_and(char::is_uppercase))
}
fn pinned(s: &str, line: &str) -> bool {
    if s.starts_with("./") {
        return true;
    }
    if let Some((_, hash)) = s
        .strip_prefix("docker://")
        .and_then(|s| s.rsplit_once("@sha256:"))
    {
        return hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit());
    }
    let Some((repo, hash)) = s.rsplit_once('@') else {
        return false;
    };
    repo.split('/').count() >= 2
        && repo.split('/').all(|part| !part.is_empty())
        && hash.len() == 40
        && hash.bytes().all(|c| c.is_ascii_hexdigit())
        && line.split_once('#').is_some_and(|(_, comment)| {
            comment
                .trim_start()
                .strip_prefix('v')
                .is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit()))
        })
}
pub fn check_workflows(root: &Path, rules: &Rules) -> Vec<Violation> {
    let mut out = Vec::new();
    let Ok(files) = fs::read_dir(root.join(".github/workflows")) else {
        return out;
    };
    let mut files: Vec<_> = files
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "yml" || e == "yaml"))
        .collect();
    files.sort();
    for file in files {
        let path = format!(
            ".github/workflows/{}",
            file.file_name().unwrap_or_default().to_string_lossy()
        );
        let Ok(text) = fs::read_to_string(&file) else {
            report(&mut out, "ci-parse", &path, 1);
            continue;
        };
        let Ok(doc) = serde_saphyr::from_str::<Value>(&text) else {
            report(&mut out, "ci-parse", &path, 1);
            continue;
        };
        if doc["name"].as_str().is_none_or(|s| s.trim().is_empty()) {
            report(&mut out, "ci-workflow-name", &path, 1);
        }
        let permissions = doc["permissions"].as_object();
        if !permissions.is_some_and(|p| {
            p.is_empty()
                || (p.len() == 1 && p.get("contents").and_then(Value::as_str) == Some("read"))
        }) {
            report(&mut out, "ci-permissions", &path, 1);
        }
        let on = &doc["on"];
        let pr = on.as_str() == Some("pull_request")
            || on
                .as_array()
                .is_some_and(|a| a.iter().any(|v| v.as_str() == Some("pull_request")))
            || on
                .as_object()
                .is_some_and(|o| o.contains_key("pull_request"));
        if pr
            && (doc["concurrency"]["group"]
                .as_str()
                .is_none_or(|s| s.trim().is_empty())
                || !(doc["concurrency"]["cancel-in-progress"].as_bool() == Some(true)
                    || doc["concurrency"]["cancel-in-progress"].as_str()
                        == Some("${{ github.event_name == 'pull_request' }}")))
        {
            report(&mut out, "ci-concurrency", &path, 1);
        }
        let uses_lines = action_lines(&text);
        let mut action_occurrences: HashMap<&str, usize> = HashMap::new();
        if let Some(jobs) = doc["jobs"].as_object() {
            for (id, job) in jobs {
                let line = line_for(&text, id, true);
                let name = &job["name"];
                if !named(name)
                    || name
                        .as_str()
                        .is_some_and(|s| s == id || s.chars().count() < 4)
                {
                    report(&mut out, "ci-job-name", &path, line);
                }
                if job["timeout-minutes"]
                    .as_u64()
                    .is_none_or(|n| n > rules.ci.max_timeout_minutes.unwrap_or(60))
                {
                    report(&mut out, "ci-timeout", &path, line);
                }
                if job["permissions"].as_str() == Some("write-all") {
                    report(&mut out, "ci-permissions", &path, line);
                }
                if let Some(perms) = job["permissions"].as_object() {
                    for (scope, value) in perms {
                        if value.as_str() == Some("write")
                            && !rules
                                .ci
                                .permit_write
                                .iter()
                                .any(|p| p.workflow == path && p.job == *id && p.scope == *scope)
                        {
                            report(&mut out, "ci-permissions", &path, line);
                        }
                    }
                }
                let mut uses = Vec::new();
                if let Some(action) = job["uses"].as_str() {
                    uses.push(action);
                }
                if let Some(steps) = job["steps"].as_array() {
                    for step in steps {
                        if !named(&step["name"]) {
                            report(&mut out, "ci-step-name", &path, line);
                        }
                        if let Some(action) = step["uses"].as_str() {
                            uses.push(action);
                            if action.split_once('@').is_some_and(|(name, _)| {
                                name.eq_ignore_ascii_case("actions/checkout")
                            }) && step["with"]["persist-credentials"].as_bool() != Some(false)
                            {
                                report(&mut out, "ci-checkout-credentials", &path, line);
                            }
                        }
                    }
                }
                for action in uses {
                    let occurrence = action_occurrences.entry(action).or_default();
                    let found = text
                        .lines()
                        .enumerate()
                        .filter(|(index, line)| {
                            if !uses_lines.contains(&(index + 1)) {
                                return false;
                            }
                            let line = line.trim_start();
                            let line = line.strip_prefix('-').map_or(line, str::trim_start);
                            line.strip_prefix("uses:").is_some_and(|value| {
                                let value = value.trim_start();
                                value.strip_prefix(action).is_some_and(|rest| {
                                    rest.is_empty()
                                        || rest.starts_with(char::is_whitespace)
                                        || rest.starts_with('#')
                                }) || value
                                    .strip_prefix('"')
                                    .and_then(|v| v.strip_prefix(action))
                                    .is_some_and(|v| v.starts_with('"'))
                                    || value
                                        .strip_prefix('\'')
                                        .and_then(|v| v.strip_prefix(action))
                                        .is_some_and(|v| v.starts_with('\''))
                            })
                        })
                        .nth(*occurrence);
                    *occurrence += 1;
                    let (n, source) = found.map_or((1, ""), |(n, line)| {
                        (u32::try_from(n + 1).unwrap_or(1), line)
                    });
                    if !pinned(action, source) {
                        report(&mut out, "ci-pinned-action", &path, n);
                    }
                }
            }
        }
    }
    out
}
