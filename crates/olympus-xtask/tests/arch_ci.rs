use olympus_xtask::{check_workflows, load_rules};
use std::{fs, path::PathBuf};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ci")
        .join(name)
}
fn violations(name: &str, text: &str) -> Vec<olympus_xtask::Violation> {
    check_workflows(
        &fixture(name),
        &load_rules(text).expect("valid fixture rules"),
    )
}
const RULES: &str = "[meta]\nrules=[]\n[ci]\nmax_timeout_minutes=60\n";
fn has(name: &str, rule: &str) {
    let v = violations(name, RULES);
    assert!(
        v.iter().any(|x| x.rule == rule),
        "missing {rule}: {:?}",
        v.iter().map(|x| &x.rule).collect::<Vec<_>>()
    );
}
#[test]
fn workflow_without_name_is_reported() {
    has("workflow_without_name_is_reported", "ci-workflow-name");
}
#[test]
fn job_without_name_is_reported() {
    has("job_without_name_is_reported", "ci-job-name");
}
#[test]
fn job_name_equal_to_id_is_reported() {
    has("job_name_equal_to_id_is_reported", "ci-job-name");
}
#[test]
fn lowercase_job_name_is_reported() {
    has("lowercase_job_name_is_reported", "ci-job-name");
}
#[test]
fn step_without_name_is_reported() {
    has("step_without_name_is_reported", "ci-step-name");
}
#[test]
fn job_without_timeout_is_reported() {
    has("job_without_timeout_is_reported", "ci-timeout");
}
#[test]
fn timeout_over_sixty_is_reported() {
    has("timeout_over_sixty_is_reported", "ci-timeout");
}
#[test]
fn missing_permissions_is_reported() {
    has("missing_permissions_is_reported", "ci-permissions");
}
#[test]
fn write_permission_without_permit_is_reported() {
    has(
        "write_permission_without_permit_is_reported",
        "ci-permissions",
    );
}
#[test]
fn unpinned_action_is_reported() {
    has("unpinned_action_is_reported", "ci-pinned-action");
}
#[test]
fn action_without_version_comment_is_reported() {
    has(
        "action_without_version_comment_is_reported",
        "ci-pinned-action",
    );
}
#[test]
fn unpinned_docker_image_is_reported() {
    has("unpinned_docker_image_is_reported", "ci-pinned-action");
}
#[test]
fn pull_request_workflow_without_concurrency_is_reported() {
    has(
        "pull_request_workflow_without_concurrency_is_reported",
        "ci-concurrency",
    );
}
#[test]
fn checkout_with_credentials_is_reported() {
    has(
        "checkout_with_credentials_is_reported",
        "ci-checkout-credentials",
    );
}
#[test]
fn invalid_yaml_is_a_violation_not_a_panic() {
    has("invalid_yaml_is_a_violation_not_a_panic", "ci-parse");
}
#[test]
fn good_workflow_has_no_violations() {
    assert!(violations("good_workflow_has_no_violations", RULES).is_empty());
}
#[test]
fn permitted_write_permission_is_accepted() {
    let rules = "[meta]\nrules=[]\n[ci]\nmax_timeout_minutes=60\n[[ci.permit_write]]\nworkflow='.github/workflows/test.yml'\njob='test'\nscope='contents'\n";
    assert!(
        violations("permitted_write_permission_is_accepted", rules)
            .iter()
            .all(|v| v.rule != "ci-permissions")
    );
}
#[test]
fn local_action_is_accepted() {
    assert!(
        violations("local_action_is_accepted", RULES)
            .iter()
            .all(|v| v.rule != "ci-pinned-action")
    );
}
#[test]
fn push_only_workflow_needs_no_concurrency() {
    assert!(
        violations("push_only_workflow_needs_no_concurrency", RULES)
            .iter()
            .all(|v| v.rule != "ci-concurrency")
    );
}
#[test]
fn violation_carries_repo_relative_path_and_job_line() {
    let v = violations("violation_carries_repo_relative_path_and_job_line", RULES);
    let x = v
        .iter()
        .find(|x| x.rule == "ci-timeout")
        .expect("timeout violation");
    assert_eq!(x.path, ".github/workflows/test.yml");
    assert_eq!(x.line, 6);
}
#[test]
fn real_workflows_match_committed_baseline() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let rules =
        load_rules(&fs::read_to_string(root.join("tools/arch/rules.toml")).expect("read rules"))
            .expect("parse configuration");
    let mut baseline = olympus_xtask::load_baseline(
        &fs::read_to_string(root.join("tools/arch/baseline.toml")).expect("read baseline"),
    )
    .expect("parse baseline");
    baseline.allow.retain(|entry| entry.rule.starts_with("ci-"));
    let remaining = olympus_xtask::apply_baseline(check_workflows(&root, &rules), &baseline);
    assert!(
        remaining.is_empty(),
        "CI baseline mismatch: {:?}",
        remaining
            .iter()
            .map(|v| (&v.rule, &v.path, &v.detail))
            .collect::<Vec<_>>()
    );
}

#[test]
fn job_write_all_is_reported() {
    has("job_write_all_is_reported", "ci-permissions");
}
#[test]
fn pull_request_cancel_false_is_reported() {
    has("pull_request_cancel_false_is_reported", "ci-concurrency");
}
#[test]
fn pull_request_empty_group_is_reported() {
    has("pull_request_empty_group_is_reported", "ci-concurrency");
}
#[test]
fn second_action_without_comment_is_reported() {
    has(
        "second_action_without_comment_is_reported",
        "ci-pinned-action",
    );
}
#[test]
fn mixed_case_checkout_with_credentials_is_reported() {
    has(
        "mixed_case_checkout_with_credentials_is_reported",
        "ci-checkout-credentials",
    );
}

#[test]
fn comment_before_action_does_not_count() {
    has("comment_before_action_does_not_count", "ci-pinned-action");
}

#[test]
fn action_comment_follows_textual_job_order() {
    has(
        "action_comment_follows_textual_job_order",
        "ci-pinned-action",
    );
}

#[test]
fn env_reference_cannot_supply_action_version() {
    has(
        "env_reference_cannot_supply_action_version",
        "ci-pinned-action",
    );
}
#[test]
fn preceding_comment_does_not_invalidate_pinned_action() {
    assert!(
        violations("preceding_comment_does_not_invalidate_pinned_action", RULES)
            .iter()
            .all(|v| v.rule != "ci-pinned-action")
    );
}

#[test]
fn block_scalar_cannot_supply_action_version() {
    has(
        "block_scalar_cannot_supply_action_version",
        "ci-pinned-action",
    );
}

#[test]
fn env_uses_cannot_supply_action_version() {
    has("env_uses_cannot_supply_action_version", "ci-pinned-action");
}

#[test]
fn yaml_alias_does_not_corrupt_action_path() {
    assert!(violations("yaml_alias_does_not_corrupt_action_path", RULES).is_empty());
}

#[test]
fn pull_request_cancel_expression_is_accepted() {
    assert!(
        violations("pull_request_cancel_expression_is_accepted", RULES)
            .iter()
            .all(|v| v.rule != "ci-concurrency")
    );
}
#[test]
fn pull_request_unknown_cancel_expression_is_reported() {
    has(
        "pull_request_unknown_cancel_expression_is_reported",
        "ci-concurrency",
    );
}
