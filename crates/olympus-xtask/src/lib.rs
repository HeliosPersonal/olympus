use std::path::Path;

pub struct Violation {
    pub rule: String,
    pub path: String,
    pub line: u32,
    pub message: String,
}

pub fn render(v: &Violation) -> String {
    format!(
        "{} {}:{} {} (docs/rust-architecture.md#rules)",
        v.rule, v.path, v.line, v.message
    )
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Step {
    Fmt,
    Clippy,
    Arch,
    Test,
}

impl Step {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Fmt => "fmt",
            Self::Clippy => "clippy",
            Self::Arch => "arch",
            Self::Test => "test",
        }
    }
}

pub fn steps_for(fast: bool) -> Vec<Step> {
    let mut steps = vec![Step::Fmt, Step::Clippy, Step::Arch];
    if !fast {
        steps.push(Step::Test);
    }
    steps
}

pub struct Report {
    pub results: Vec<(Step, bool)>,
}

pub fn run_steps(steps: &[Step], runner: &dyn Fn(Step) -> bool) -> Report {
    Report {
        results: steps.iter().map(|step| (*step, runner(*step))).collect(),
    }
}

impl Report {
    pub fn failed(&self) -> usize {
        self.results.iter().filter(|(_, ok)| !ok).count()
    }
    pub fn summary(&self) -> String {
        format!(
            "check: {} steps, {} failed",
            self.results.len(),
            self.failed()
        )
    }
    pub fn exit_code(&self) -> i32 {
        i32::from(self.failed() != 0)
    }
}

pub fn run_arch(_root: &Path) -> Vec<Violation> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::{Report, Step, Violation, render, run_arch, run_steps, steps_for};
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
        assert!(run_arch(Path::new(env!("CARGO_MANIFEST_DIR"))).is_empty());
    }
}
