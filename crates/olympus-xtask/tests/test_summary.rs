use olympus_xtask::summarize;
use std::io::Write;
use std::process::{Command, Stdio};

const OK: &str = include_str!("fixtures/test-summary/ok.log");

fn run(input: &str, args: &[&str]) -> std::process::Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg("test-summary")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn xtask");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(input.as_bytes())
        .expect("write stdin");
    child.wait_with_output().expect("wait for xtask")
}

#[test]
fn renders_one_row_per_test_target() {
    let table = summarize(OK).render();
    assert!(table.contains("| tests/claims.rs | 3 | 0 | 0 |"));
    assert!(table.contains("| Doc-tests olympus_core | 1 | 0 | 0 |"));
    assert!(table.contains("| Test target | Passed | Failed | Ignored |"));
}
#[test]
fn renders_unit_tests_as_unittests_row() {
    assert!(
        summarize(OK)
            .render()
            .contains("| unittests src/lib.rs | 2 | 0 | 0 |")
    );
}
#[test]
fn totals_add_all_targets() {
    assert!(
        summarize(OK)
            .render()
            .contains("| **Total** | **6** | **0** | **0** |")
    );
}
#[test]
fn failed_tests_exit_1() {
    let input = "test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out\n";
    assert_eq!(summarize(input).exit_code(false), 1);
    let output = run(input, &[]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stdout).contains("| (unknown) | 1 | 1 | 0 |"));
}
#[test]
fn ignored_tests_exit_1_with_deny_ignored() {
    let input = "test result: ok. 1 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out\n";
    assert_eq!(summarize(input).exit_code(true), 1);
    assert_eq!(run(input, &["--deny-ignored"]).status.code(), Some(1));
}
#[test]
fn ignored_tests_exit_0_without_the_flag() {
    let input = "test result: ok. 1 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out\n";
    assert_eq!(summarize(input).exit_code(false), 0);
    assert_eq!(run(input, &[]).status.code(), Some(0));
}
#[test]
fn empty_input_exits_1_with_message() {
    assert_eq!(summarize("").exit_code(false), 1);
    let output = run("", &[]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("test-summary: no test results found")
    );
}

#[test]
fn renders_ansi_colored_cargo_target_names() {
    let input = include_str!("fixtures/test-summary/colored.log");
    let table = summarize(input).render();
    for row in [
        "| unittests src/lib.rs | 2 | 0 | 0 |",
        "| tests/claims.rs | 3 | 0 | 0 |",
        "| Doc-tests olympus_core | 1 | 0 | 0 |",
        "| **Total** | **6** | **0** | **0** |",
    ] {
        assert!(table.contains(row), "missing {row} in {table}");
    }
    assert!(!table.contains("(unknown)"));
}
