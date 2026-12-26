//! The pure rules of a check Job (agent-delivery T13): the pinned image, the kind of an exit,
//! the acceptance tests that QA wrote and what the TRX files of a run say about them.

use olympus_domain::{
    agent_jobs::is_pinned_image,
    evidence::{
        CheckSpec, ExitKind, TrxResult, acceptance_gaps, classify_exit, read_trx, required_tests,
    },
};
use serde_json::{Value, json};

#[test]
fn pinned_image_rule() {
    let digest = "a".repeat(64);
    let image = format!("ghcr.io/heliospersonal/olympus-agent-dotnet@sha256:{digest}");
    assert!(is_pinned_image(&image));
    for refused in [
        "ghcr.io/heliospersonal/olympus-agent-dotnet:latest".to_owned(),
        format!("@sha256:{digest}"),
        format!("Image@sha256:{digest}"),
        format!("image@sha256:{}", "a".repeat(63)),
        format!("image@sha256:{}", "A".repeat(64)),
        format!("bad name@sha256:{digest}"),
    ] {
        assert!(!is_pinned_image(&refused), "{refused}");
    }
}

#[test]
fn exit_kinds_follow_the_first_matching_rule() {
    let sdk = "A compatible .NET SDK was not found.";
    let cases = [
        (Some(0), true, "", ExitKind::Timeout),
        (None, true, "", ExitKind::Timeout),
        (None, false, "error CS1002", ExitKind::InfraError),
        (Some(0), false, "error CS1002", ExitKind::Ok),
        (Some(127), false, "", ExitKind::MissingToolchain),
        (Some(1), false, sdk, ExitKind::MissingToolchain),
        (
            Some(1),
            false,
            "x: error NU1301: no feed",
            ExitKind::InfraError,
        ),
        (
            Some(1),
            false,
            "a.cs(1,1): error CS1002: ;",
            ExitKind::CompileError,
        ),
        (
            Some(1),
            false,
            "error MSB1003: none",
            ExitKind::CompileError,
        ),
        (Some(1), false, "Failed: 1", ExitKind::TestFailed),
    ];
    for (code, timed_out, output, expected) in cases {
        assert_eq!(
            classify_exit(code, timed_out, output),
            expected,
            "{code:?} {timed_out} {output}"
        );
    }
}

fn pair(class: &str, method: &str) -> (String, String) {
    (class.to_owned(), method.to_owned())
}

#[test]
fn required_tests_are_the_methods_under_fact_and_theory() {
    let source = r#"
namespace App.Tests;

public class GreetingTests
{
    [Fact]
    public void Greets() { }

    // [Fact]
    // public void Commented() { }

    public void Helper() { }

    [DockerFact]
    public async Task StoresGreeting() { }
}

public sealed class ListTests
{
    [Theory]
    [InlineData(1)]
    public void Lists(int count) { }
}
"#;
    let sources = [
        ("Tests/GreetingTests.cs".to_owned(), source.to_owned()),
        (
            "Tests/notes.md".to_owned(),
            "[Fact]\nvoid Note()".to_owned(),
        ),
    ];
    let mut found = required_tests(&sources);
    found.sort();
    assert_eq!(
        found,
        [
            pair("App.Tests.GreetingTests", "Greets"),
            pair("App.Tests.GreetingTests", "StoresGreeting"),
            pair("App.Tests.ListTests", "Lists"),
        ]
    );
}

const TRX: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<TestRun xmlns="http://microsoft.com/schemas/VisualStudio/TeamTest/2010">
  <Results>
    <UnitTestResult testId="id-2" testName="App.Tests.ListTests.Lists(name: &quot;a&amp;b&lt;c&gt;&apos;&quot;)" outcome="NotExecuted" />
    <UnitTestResult testId="id-1" testName="App.Tests.GreetingTests.Greets" outcome="Passed">
    </UnitTestResult>
  </Results>
  <TestDefinitions>
    <UnitTest name="App.Tests.GreetingTests.Greets" id="id-1">
      <TestMethod className="App.Tests.GreetingTests" name="Greets" />
    </UnitTest>
    <UnitTest name="Lists" id="id-2">
      <Execution id="e-2" />
      <TestMethod className="App.Tests.Outer+ListTests" name="Lists" />
    </UnitTest>
  </TestDefinitions>
</TestRun>"#;

fn trx(class_name: &str, method: &str, outcome: &str) -> TrxResult {
    TrxResult {
        class_name: class_name.to_owned(),
        method: method.to_owned(),
        test_name: format!("{class_name}.{method}"),
        outcome: outcome.to_owned(),
    }
}

#[test]
fn trx_results_join_their_definitions_by_test_id() {
    let mut results = read_trx(TRX);
    results.sort_by(|left, right| left.method.cmp(&right.method));
    let lists = TrxResult {
        test_name: "App.Tests.ListTests.Lists(name: \"a&b<c>'\")".to_owned(),
        ..trx("App.Tests.Outer+ListTests", "Lists", "NotExecuted")
    };
    assert_eq!(
        results,
        [trx("App.Tests.GreetingTests", "Greets", "Passed"), lists]
    );
}

#[test]
fn acceptance_is_covered_only_when_every_result_passed() {
    let required = [
        pair("App.Tests.GreetingTests", "Greets"),
        pair("App.Tests.ListTests", "Lists"),
    ];
    let greets = trx("App.Tests.GreetingTests", "Greets", "Passed");
    let lists = trx("App.Tests.Outer+ListTests", "Lists", "Passed");
    let covered = [greets.clone(), lists.clone()];
    assert_eq!(acceptance_gaps(&required, &covered), Vec::<String>::new());

    let other_case = trx("App.Tests.Outer+ListTests", "Lists", "NotExecuted");
    let half = [greets.clone(), lists, other_case];
    assert_eq!(
        acceptance_gaps(&required, &half),
        ["App.Tests.ListTests.Lists"]
    );

    // The class is the last segment, never only a suffix of it.
    let other_class = trx("App.Tests.OtherListTests", "Lists", "Passed");
    let wrong = [greets, other_class];
    assert_eq!(
        acceptance_gaps(&required, &wrong),
        ["App.Tests.ListTests.Lists"]
    );

    assert_eq!(
        acceptance_gaps(&[], &covered),
        ["no acceptance test in the QA paths"]
    );
}

/// The methods that `required_tests` finds in the body of one class, whatever it names the class.
fn methods(body: &str) -> Vec<String> {
    let source = format!("namespace App;\npublic class T\n{{\n{body}\n}}\n");
    let found = required_tests(&[("T.cs".to_owned(), source)]);
    found.into_iter().map(|(_, method)| method).collect()
}

#[test]
fn comments_and_directives_do_not_hide_a_test() {
    let test = "[Fact]\npublic void Greets() { }";
    let before = [
        "// comment",
        "/// <summary>\n/// Greets.\n/// </summary>",
        "/* comment */",
        "#region Greetings",
        "public void Helper() { }\n#endregion",
        "#pragma warning disable xUnit1004",
        "#if true",
    ];
    let mut missed = Vec::new();
    for trivia in before {
        let end = if trivia == "#if true" { "\n#endif" } else { "" };
        if methods(&format!("{trivia}\n{test}{end}")) != ["Greets"] {
            missed.push(trivia);
        }
    }
    assert_eq!(missed, Vec::<&str>::new());
}

#[test]
fn a_comment_between_attributes_does_not_hide_a_test() {
    let (fact, category) = ("[Fact]", "[Trait(\"category\", \"acceptance\")]");
    for (first, second) in [(fact, category), (category, fact)] {
        for comment in ["// why", "/* why */"] {
            let body = format!("{first}\n{comment}\n{second}\npublic void Greets() {{ }}");
            assert_eq!(methods(&body), ["Greets"], "{body}");
        }
    }
}

#[test]
fn a_fully_qualified_attribute_marks_a_test() {
    for attribute in [
        "[global::Xunit.Fact]",
        "[global::Xunit.FactAttribute]",
        "[global::Xunit.Theory]",
    ] {
        let body = format!("{attribute}\npublic void Greets() {{ }}");
        assert_eq!(methods(&body), ["Greets"], "{attribute}");
    }
}

#[test]
fn required_classes_carry_their_namespace() {
    let file_scoped = "using Xunit;\n\nnamespace App.Acceptance;\n\n\
        public class GreetingTests { [Fact] public void Greets() { } }\n";
    let blocks = "namespace App.Acceptance\n{\n\
        public class ListTests { [Fact] public void Lists() { } }\n}\n\
        namespace Other { namespace Inner {\n\
        public class ListTests { [Fact] public void Sorts() { } }\n} }\n\
        public class GlobalTests { [Fact] public void Runs() { } }\n";
    let sources = [
        ("A.cs".to_owned(), file_scoped.to_owned()),
        ("B.cs".to_owned(), blocks.to_owned()),
    ];
    let mut found = required_tests(&sources);
    found.sort();
    assert_eq!(
        found,
        [
            pair("App.Acceptance.GreetingTests", "Greets"),
            pair("App.Acceptance.ListTests", "Lists"),
            pair("GlobalTests", "Runs"),
            pair("Other.Inner.ListTests", "Sorts"),
        ]
    );
}

#[test]
fn a_class_of_another_namespace_does_not_cover() {
    for (required, ran) in [
        ("App.Acceptance.GreetingTests", "App.Unit.GreetingTests"),
        (
            "App.Acceptance.GreetingTests",
            "Other.App.Acceptance.GreetingTests",
        ),
        ("App.Acceptance.GreetingTests", "GreetingTests"),
        ("GreetingTests", "App.Unit.GreetingTests"),
    ] {
        let results = [trx(ran, "Greets", "Passed")];
        assert_eq!(
            acceptance_gaps(&[pair(required, "Greets")], &results),
            [format!("{required}.Greets")],
            "{ran}"
        );
    }
    for (required, ran) in [
        (
            "App.Acceptance.GreetingTests",
            "App.Acceptance.GreetingTests",
        ),
        (
            "App.Acceptance.GreetingTests",
            "App.Acceptance.Outer+GreetingTests",
        ),
        ("GreetingTests", "GreetingTests"),
    ] {
        let results = [trx(ran, "Greets", "Passed")];
        let gaps = acceptance_gaps(&[pair(required, "Greets")], &results);
        assert_eq!(gaps, Vec::<String>::new(), "{ran}");
    }
}

#[test]
fn check_spec_keeps_its_field_names() {
    let id = "0190a000-0000-7000-8000-000000000001";
    let value = json!({
        "project_id": id, "run_id": id, "step_id": id, "attempt_id": id,
        "bundle": {"artifact_id": id, "name": "input.bundle"},
        "commit_sha": "c".repeat(40),
        "tree_sha": "d".repeat(40),
        "commands": ["dotnet test"],
        "qa_paths": ["Tests/Acceptance/"],
        "command_timeout_seconds": 900,
        "deadline_seconds": 1800,
    });
    let spec: CheckSpec = serde_json::from_value(value.clone()).expect("a spec");
    let back: Value = serde_json::to_value(&spec).expect("JSON");
    assert_eq!(back, value);
}
