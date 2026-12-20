    use super::{ArchOptions, Report, Step, Violation, render, run_arch, run_steps, steps_for};
    use std::{cell::Cell, path::Path};
    #[test]
    fn steps_for_full_run_is_fmt_clippy_arch_test() {
        assert_eq!(
            steps_for(false),
            vec![Step::Fmt, Step::Clippy, Step::Arch, Step::Test]
        );
    }
    #[test]
    fn steps_for_fast_run_skips_test() {
        assert_eq!(steps_for(true), vec![Step::Fmt, Step::Clippy, Step::Arch]);
    }
    #[test]
    fn run_steps_runs_every_step_after_a_failure() {
        let n = Cell::new(0);
        let r = run_steps(&steps_for(false), &|_| {
            n.set(n.get() + 1);
            n.get() != 1
        });
        assert_eq!(n.get(), 4);
        assert_eq!(r.failed(), 1);
    }
    #[test]
    fn summary_counts_failed_steps() {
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
    fn report_with_a_failure_maps_to_exit_1() {
        assert_eq!(
            Report {
                results: vec![(Step::Fmt, false)]
            }
            .exit_code(),
            1
        );
    }
    #[test]
    fn report_without_failure_maps_to_exit_0() {
        assert_eq!(Report { results: vec![] }.exit_code(), 0);
    }
    #[test]
    fn violation_renders_rule_path_line_message_and_doc_link() {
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
        assert!(
            run_arch(
                Path::new(env!("CARGO_MANIFEST_DIR")),
                &ArchOptions { against: None }
            )
            .unwrap()
            .is_empty()
        );
    }
