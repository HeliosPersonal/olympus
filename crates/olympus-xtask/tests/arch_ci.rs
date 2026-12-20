use olympus_xtask::{check_workflows, load_rules};
use std::{fs, path::PathBuf};

struct Fixture(PathBuf);
impl Fixture {
    fn new(name: &str, yaml: &str) -> Self {
        let root = std::env::temp_dir().join(format!("olympus-ci-{}-{name}", std::process::id()));
        let file = root.join(".github/workflows/test.yml");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, yaml).unwrap();
        Self(root)
    }
    fn violations(&self) -> Vec<olympus_xtask::Violation> {
        self.violations_with("[meta]\nrules=[]\n[ci]\nmax_timeout_minutes=60\n")
    }
    fn violations_with(&self, text: &str) -> Vec<olympus_xtask::Violation> {
        let rules = load_rules(text).unwrap();
        check_workflows(&self.0, &rules)
    }
}
const GOOD: &str = include_str!("fixtures/ci/good/.github/workflows/test.yml");
fn has(name: &str, yaml: &str, rule: &str) {
    let v = Fixture::new(name, yaml).violations();
    assert!(
        v.iter().any(|x| x.rule == rule),
        "missing {rule}: {:?}",
        v.iter().map(|x| &x.rule).collect::<Vec<_>>()
    );
}
#[test]
fn workflow_without_name_is_reported() {
    has(
        "workflow_without_name_is_reported",
        &GOOD.replacen("name: CI\n", "", 1),
        "ci-workflow-name",
    );
}
#[test]
fn job_without_name_is_reported() {
    has(
        "job_without_name_is_reported",
        &GOOD.replace("    name: Run tests\n", ""),
        "ci-job-name",
    );
}
#[test]
fn job_name_equal_to_id_is_reported() {
    has(
        "job_name_equal_to_id_is_reported",
        &GOOD.replace("Run tests", "test"),
        "ci-job-name",
    );
}
#[test]
fn lowercase_job_name_is_reported() {
    has(
        "lowercase_job_name_is_reported",
        &GOOD.replace("Run tests", "run tests"),
        "ci-job-name",
    );
}
#[test]
fn step_without_name_is_reported() {
    has(
        "step_without_name_is_reported",
        &GOOD.replace("      - name: Checkout\n", "      - "),
        "ci-step-name",
    );
}
#[test]
fn job_without_timeout_is_reported() {
    has(
        "job_without_timeout_is_reported",
        &GOOD.replace("    timeout-minutes: 60\n", ""),
        "ci-timeout",
    );
}
#[test]
fn timeout_over_sixty_is_reported() {
    has(
        "timeout_over_sixty_is_reported",
        &GOOD.replace("timeout-minutes: 60", "timeout-minutes: 61"),
        "ci-timeout",
    );
}
#[test]
fn missing_permissions_is_reported() {
    has(
        "missing_permissions_is_reported",
        &GOOD.replace("permissions:\n  contents: read\n", ""),
        "ci-permissions",
    );
}
#[test]
fn write_permission_without_permit_is_reported() {
    has(
        "write_permission_without_permit_is_reported",
        &GOOD.replace("  contents: read", "  contents: write"),
        "ci-permissions",
    );
}
#[test]
fn unpinned_action_is_reported() {
    has(
        "unpinned_action_is_reported",
        &GOOD.replace(
            "actions/checkout@0123456789012345678901234567890123456789 # v4",
            "actions/checkout@v4",
        ),
        "ci-pinned-action",
    );
}
#[test]
fn action_without_version_comment_is_reported() {
    has(
        "action_without_version_comment_is_reported",
        &GOOD.replace(" # v4", ""),
        "ci-pinned-action",
    );
}
#[test]
fn unpinned_docker_image_is_reported() {
    has(
        "unpinned_docker_image_is_reported",
        &GOOD.replace(
            "actions/checkout@0123456789012345678901234567890123456789 # v4",
            "docker://alpine:latest",
        ),
        "ci-pinned-action",
    );
}
#[test]
fn pull_request_workflow_without_concurrency_is_reported() {
    has(
        "pull_request_workflow_without_concurrency_is_reported",
        &GOOD.replace("on: push", "on: pull_request"),
        "ci-concurrency",
    );
}
#[test]
fn checkout_with_credentials_is_reported() {
    has(
        "checkout_with_credentials_is_reported",
        &GOOD.replace("persist-credentials: false", "persist-credentials: true"),
        "ci-checkout-credentials",
    );
}
#[test]
fn good_workflow_has_no_violations() {
    assert!(
        Fixture::new("good_workflow_has_no_violations", GOOD)
            .violations()
            .is_empty()
    );
}
#[test]
fn permitted_write_permission_is_accepted() {
    let f = Fixture::new(
        "permitted_write_permission_is_accepted",
        &GOOD.replace(
            "    name: Run tests
",
            "    name: Run tests
    permissions:
      contents: write
",
        ),
    );
    let rules = "[meta]\nrules=[]\n[ci]\nmax_timeout_minutes=60\n[[ci.permit_write]]\nworkflow='.github/workflows/test.yml'\njob='test'\nscope='contents'\n";
    assert!(
        f.violations_with(rules)
            .iter()
            .all(|v| v.rule != "ci-permissions")
    );
}
#[test]
fn local_action_is_accepted() {
    assert!(
        Fixture::new(
            "local_action_is_accepted",
            &GOOD.replace(
                "actions/checkout@0123456789012345678901234567890123456789 # v4",
                "./.github/actions/local"
            )
        )
        .violations()
        .iter()
        .all(|v| v.rule != "ci-pinned-action")
    );
}
#[test]
fn push_only_workflow_needs_no_concurrency() {
    assert!(
        Fixture::new("push_only_workflow_needs_no_concurrency", GOOD)
            .violations()
            .iter()
            .all(|v| v.rule != "ci-concurrency")
    );
}
#[test]
fn violation_carries_repo_relative_path_and_job_line() {
    let v = Fixture::new(
        "violation_carries_repo_relative_path_and_job_line",
        &GOOD.replace("timeout-minutes: 60", "timeout-minutes: 61"),
    )
    .violations();
    let x = v.iter().find(|x| x.rule == "ci-timeout").unwrap();
    assert_eq!(x.path, ".github/workflows/test.yml");
    assert_eq!(x.line, 6);
}
#[test]
fn invalid_yaml_is_a_violation_not_a_panic() {
    has(
        "invalid_yaml_is_a_violation_not_a_panic",
        "jobs: [",
        "ci-parse",
    );
}
#[test]
fn real_workflows_match_committed_baseline() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let rules =
        load_rules(&fs::read_to_string(root.join("tools/arch/rules.toml")).unwrap()).unwrap();
    let violations = check_workflows(&root, &rules);
    let baseline = olympus_xtask::load_baseline(
        &fs::read_to_string(root.join("tools/arch/baseline.toml")).unwrap(),
    )
    .unwrap();
    assert!(olympus_xtask::apply_baseline(violations, &baseline).is_empty());
}
