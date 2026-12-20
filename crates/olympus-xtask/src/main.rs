// reason: developer tool; printing is its interface
#![allow(clippy::print_stdout, clippy::print_stderr)]

use olympus_xtask::{ArchOptions, Step, run_arch, run_steps, steps_for, summarize, write_baseline};
use std::{env, io::Read, path::PathBuf, process::Command};

fn usage() {
    println!(
        "Usage: cargo xtask <check [--fast] | arch [--root <path>] [--quiet] | test-summary [--deny-ignored] | help>"
    );
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn main() -> std::process::ExitCode {
    std::process::ExitCode::from(u8::try_from(run()).expect("exit status fits in a byte"))
}

fn run() -> i32 {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || args == ["help"] {
        usage();
        return 0;
    }
    match args.first().map(String::as_str) {
        Some("test-summary") if args.len() == 1 || args == ["test-summary", "--deny-ignored"] => {
            let mut input = String::new();
            if let Err(e) = std::io::stdin().read_to_string(&mut input) {
                eprintln!("test-summary: {e}");
                return 2;
            }
            let summary = summarize(&input);
            if summary.rows.is_empty() {
                eprintln!("test-summary: no test results found");
                return 1;
            }
            println!("{}", summary.render());
            summary.exit_code(args.len() == 2)
        }
        Some("check") if args.len() == 1 || args == ["check", "--fast"] => {
            let steps = steps_for(args.len() == 2);
            let report = run_steps(&steps, &|step| match step {
                Step::Arch => arch(&["--quiet".to_owned()]) == 0,
                _ => {
                    let (program, args): (&str, &[&str]) = match step {
                        Step::Fmt => ("cargo", &["fmt", "--all", "--", "--check"]),
                        Step::Clippy => (
                            "cargo",
                            &[
                                "clippy",
                                "--workspace",
                                "--all-targets",
                                "--",
                                "-D",
                                "warnings",
                            ],
                        ),
                        Step::Test => ("cargo", &["test", "--workspace"]),
                        Step::Arch => unreachable!(),
                    };
                    Command::new(program)
                        .args(args)
                        .status()
                        .is_ok_and(|s| s.success())
                }
            });
            for (step, ok) in &report.results {
                println!(
                    "step {}: {}",
                    step.name(),
                    if *ok { "ok" } else { "FAILED" }
                );
            }
            println!("{}", report.summary());
            report.exit_code()
        }
        Some("arch") => arch(&args[1..]),
        _ => {
            eprintln!(
                "Usage: cargo xtask <check [--fast] | arch [--root <path>] [--quiet] | help>"
            );
            2
        }
    }
}

fn arch(args: &[String]) -> i32 {
    let mut root = workspace_root();
    let mut quiet = false;
    let mut options = ArchOptions::default();
    let mut init = false;
    let mut shrink = false;
    let mut init_for = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--quiet" => quiet = true,
            "--init-baseline" => init = true,
            "--shrink-baseline" => shrink = true,
            "--init-baseline-for" if i + 1 < args.len() => {
                i += 1;
                init_for = Some(args[i].split(',').map(str::to_owned).collect::<Vec<_>>());
            }
            "--against" if i + 1 < args.len() => {
                i += 1;
                options.against = Some(args[i].clone());
            }
            "--root" if i + 1 < args.len() => {
                i += 1;
                root = PathBuf::from(&args[i]);
            }
            _ => {
                eprintln!(
                    "Usage: cargo xtask <check [--fast] | arch [--root <path>] [--quiet] | help>"
                );
                return 2;
            }
        }
        i += 1;
    }
    if !root.exists() {
        eprintln!("arch: root {} does not exist", root.display());
        return 2;
    }
    if let Some(ids) = init_for {
        return match olympus_xtask::init_baseline_for(&root, &ids) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("arch: {e}");
                2
            }
        };
    }
    if init || shrink {
        return match write_baseline(&root, init) {
            Ok(true) => 0,
            Ok(false) => 1,
            Err(e) => {
                eprintln!("arch: {e}");
                2
            }
        };
    }
    let violations = match run_arch(&root, &options) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("arch: {e}");
            return 2;
        }
    };
    for violation in &violations {
        eprintln!("{}", olympus_xtask::render(violation));
    }
    if !quiet {
        let count = std::fs::read_to_string(root.join("tools/arch/rules.toml"))
            .ok()
            .and_then(|s| olympus_xtask::load_rules(&s).ok())
            .map_or(0, |rules| rules.meta_rules.len());
        println!("arch: {count} rules, {} violations", violations.len());
    }
    i32::from(!violations.is_empty())
}
