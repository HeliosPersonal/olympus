//! The rules of a check Job: what it is given, what the end of a command means, which tests QA
//! wrote and what the TRX files of a run say about them.

use std::{collections::HashMap, sync::LazyLock};

use regex::Regex;
use serde::{Deserialize, Serialize};

use super::ExitKind;
use crate::{
    ids::{AttemptId, ProjectId, RunId, StepId},
    workflow::step_result::ArtifactRef,
};

/// What the control plane tells a check Job.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckSpec {
    pub project_id: ProjectId,
    pub run_id: RunId,
    pub step_id: StepId,
    pub attempt_id: AttemptId,
    pub bundle: ArtifactRef,
    pub commit_sha: String,
    pub tree_sha: String,
    pub commands: Vec<String>,
    pub qa_paths: Vec<String>,
    pub command_timeout_seconds: u64,
    pub deadline_seconds: u64,
}

/// The first rule that fits. No exit code means that a signal ended the command.
pub fn classify_exit(exit_code: Option<i32>, timed_out: bool, output: &str) -> ExitKind {
    let says = |part: &str| output.contains(part);
    match exit_code {
        _ if timed_out => ExitKind::Timeout,
        None => ExitKind::InfraError,
        Some(0) => ExitKind::Ok,
        Some(code) if code == 127 || says("A compatible .NET SDK was not found") => {
            ExitKind::MissingToolchain
        }
        Some(_) if says("error NU1301") => ExitKind::InfraError,
        Some(_) if says("error CS") || says("error MSB") => ExitKind::CompileError,
        Some(_) => ExitKind::TestFailed,
    }
}

/// Comments, and the content of string and character literals, become nothing.
static NOISE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)//[^\n]*|/\*.*?\*/|""".*?"""|@"(?:[^"]|"")*"|"(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])+'"#)
        .expect("the pattern of comments and literals is a valid regex")
});
/// A class declaration, an attribute block at the start of a declaration, or a method name.
static CSHARP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\bclass\s+(?P<class>\w+)",
        r"|(?:^|[{};\]])\s*(?P<attributes>\[(?:[^\[\]]|\[[^\[\]]*\])*\])",
        r"|\b(?P<method>\w+)\s*(?:<[^<>()]*>)?\s*\(",
    ))
    .expect("the pattern of C# declarations is a valid regex")
});
static TEST_ATTRIBUTE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[\[,]\s*(?:\w+\.)*\w*(?:Fact|Theory)(?:Attribute)?\s*[\](,]")
        .expect("the pattern of a test attribute is a valid regex")
});

/// `(class, method)` of every test method of the C# files among `(path, text)`.
pub fn required_tests(sources: &[(String, String)]) -> Vec<(String, String)> {
    let mut tests = Vec::new();
    for (_, source) in sources.iter().filter(|(path, _)| path.ends_with(".cs")) {
        let text = NOISE.replace_all(source, "\"\"");
        let (mut class, mut marked, mut at) = (String::new(), false, 0);
        while let Some(found) = CSHARP.captures_at(&text, at) {
            at = found.get(0).map_or(text.len(), |all| all.end());
            if let Some(name) = found.name("class") {
                name.as_str().clone_into(&mut class);
            } else if let Some(block) = found.name("attributes") {
                marked |= TEST_ATTRIBUTE.is_match(block.as_str());
                // The `]` that ends this block may start the next one.
                at = block.end() - 1;
            } else if let Some(method) = found.name("method")
                && std::mem::take(&mut marked)
            {
                tests.push((class.clone(), method.as_str().to_owned()));
            }
        }
    }
    tests
}

/// One result of a TRX file, joined to its definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrxResult {
    pub class_name: String,
    pub method: String,
    pub test_name: String,
    pub outcome: String,
}

static ELEMENT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"<(UnitTestResult|UnitTest|TestMethod)((?:\s+[\w:.-]+\s*=\s*(?:"[^"]*"|'[^']*'))*)\s*/?>"#,
    )
    .expect("the pattern of a TRX element is a valid regex")
});
static ATTRIBUTE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"([\w:.-]+)\s*=\s*(?:"([^"]*)"|'([^']*)')"#)
        .expect("the pattern of an XML attribute is a valid regex")
});

fn unescape(value: &str) -> String {
    value
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn attributes(text: &str) -> HashMap<&str, String> {
    ATTRIBUTE
        .captures_iter(text)
        .filter_map(|found| {
            let value = found.get(2).or_else(|| found.get(3))?;
            Some((found.get(1)?.as_str(), unescape(value.as_str())))
        })
        .collect()
}

/// The results of a TRX file in their order. A result without a definition has no class.
pub fn read_trx(xml: &str) -> Vec<TrxResult> {
    let mut definitions: HashMap<String, (String, String)> = HashMap::new();
    let mut results = Vec::new();
    let mut unit_test = None;
    for element in ELEMENT.captures_iter(xml) {
        let (_, [name, text]) = element.extract();
        let mut values = attributes(text);
        let mut take = |key: &str| values.remove(key).unwrap_or_default();
        match name {
            "UnitTest" => unit_test = Some(take("id")),
            "TestMethod" => {
                if let Some(id) = unit_test.take() {
                    definitions.insert(id, (take("className"), take("name")));
                }
            }
            _ => results.push((take("testId"), take("testName"), take("outcome"))),
        }
    }
    results
        .into_iter()
        .map(|(id, test_name, outcome)| {
            let (class_name, method) = definitions.get(&id).cloned().unwrap_or_default();
            TrxResult {
                class_name,
                method,
                test_name,
                outcome,
            }
        })
        .collect()
}

/// The required tests that did not run and pass, as `<class>.<method>`. Requiring nothing is a
/// gap of its own.
pub fn acceptance_gaps(required: &[(String, String)], results: &[TrxResult]) -> Vec<String> {
    if required.is_empty() {
        return vec!["no acceptance test in the QA paths".to_owned()];
    }
    required
        .iter()
        .filter(|(class, method)| {
            let mut found = results
                .iter()
                .filter(|result| {
                    result.method == *method
                        && result.class_name.rsplit(['.', '+']).next() == Some(class)
                })
                .peekable();
            found.peek().is_none() || found.any(|result| result.outcome != "Passed")
        })
        .map(|(class, method)| format!("{class}.{method}"))
        .collect()
}
