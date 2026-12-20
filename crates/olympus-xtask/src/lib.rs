mod arch;
mod ci;
mod source;
pub use arch::*;
pub use ci::check_workflows;
pub use source::scan_sources;

pub struct Violation {
    pub rule: String,
    pub path: String,
    pub line: u32,
    pub message: String,
    pub detail: String,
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

#[cfg(test)]
mod tests;
