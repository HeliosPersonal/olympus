use olympus_xtask::{Report, Step, Violation, render, run_arch, run_steps, steps_for};
use std::{cell::Cell, path::Path};
#[test]
fn full_step_order() {
    assert_eq!(
        steps_for(false),
        vec![Step::Fmt, Step::Clippy, Step::Arch, Step::Test]
    );
}
#[test]
fn fast_skips_test() {
    assert_eq!(steps_for(true), vec![Step::Fmt, Step::Clippy, Step::Arch]);
}
#[test]
fn runs_all_steps_after_failure() {
    let n = Cell::new(0);
    let r = run_steps(&steps_for(false), &|_| {
        n.set(n.get() + 1);
        n.get() != 1
    });
    assert_eq!(n.get(), 4);
    assert_eq!(r.failed(), 1);
}
#[test]
fn summary_counts_failures() {
    let r = Report {
        results: vec![
            (Step::Fmt, true),
            (Step::Clippy, false),
            (Step::Arch, true),
            (Step::Test, true),
        ],
    };
    assert_eq!(r.summary(), "check: 4 steps, 1 failed");
}
#[test]
fn exit_codes_reflect_failures() {
    assert_eq!(
        Report {
            results: vec![(Step::Fmt, false)]
        }
        .exit_code(),
        1
    );
    assert_eq!(Report { results: vec![] }.exit_code(), 0);
}
#[test]
fn violation_format() {
    let v = Violation {
        rule: "R1".into(),
        path: "src/a.rs".into(),
        line: 7,
        message: "bad".into(),
    };
    assert_eq!(
        render(&v),
        "R1 src/a.rs:7 bad (docs/rust-architecture.md#rules)"
    );
}
#[test]
fn arch_empty_for_workspace() {
    assert!(run_arch(Path::new(env!("CARGO_MANIFEST_DIR"))).is_empty());
}
