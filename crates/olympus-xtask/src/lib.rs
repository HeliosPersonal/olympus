mod arch;
mod ci;
mod source;
pub use arch::*;
pub use ci::check_workflows;
pub use source::{
    ByteSpan, ItemSpanError, SourceFinding, extract_movable_item, scan_source_findings,
    scan_sources,
};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub rows: Vec<(String, usize, usize, usize)>,
}

fn strip_terminal_colors(line: &str) -> String {
    let mut chars = line.chars().peekable();
    let mut plain = String::new();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for code in chars.by_ref() {
                if ('@'..='~').contains(&code) {
                    break;
                }
            }
        } else {
            plain.push(ch);
        }
    }
    plain
}

pub fn summarize(input: &str) -> Summary {
    let mut rows = Vec::new();
    let mut target: Option<String> = None;
    for line in input.lines() {
        let plain = strip_terminal_colors(line);
        let line = plain.trim();
        if let Some(name) = line.strip_prefix("Running ") {
            target = Some(name.split_once(" (").map_or(name, |(n, _)| n).to_owned());
        } else if line.starts_with("Doc-tests ") {
            target = Some(line.to_owned());
        } else if let Some(result) = line.strip_prefix("test result: ") {
            let counts = |key: &str| {
                result
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .windows(2)
                    .find(|w| w[1] == key)
                    .and_then(|w| w[0].parse().ok())
                    .unwrap_or(0)
            };
            rows.push((
                target.take().unwrap_or_else(|| "(unknown)".into()),
                counts("passed;"),
                counts("failed;"),
                counts("ignored;"),
            ));
        }
    }
    Summary { rows }
}
impl Summary {
    pub fn render(&self) -> String {
        let mut out =
            "| Test target | Passed | Failed | Ignored |\n|---|---:|---:|---:|\n".to_owned();
        let (mut p, mut f, mut i) = (0, 0, 0);
        for (n, a, b, c) in &self.rows {
            p += a;
            f += b;
            i += c;
            out.push_str(&format!("| {n} | {a} | {b} | {c} |\n"));
        }
        out.push_str(&format!("| **Total** | **{p}** | **{f}** | **{i}** |"));
        out
    }
    pub fn exit_code(&self, deny_ignored: bool) -> i32 {
        i32::from(
            self.rows.is_empty()
                || self.rows.iter().any(|r| r.2 > 0)
                || (deny_ignored && self.rows.iter().any(|r| r.3 > 0)),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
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
