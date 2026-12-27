//! `olympus-runner run`, `probe`, the commands of an isolated agent Job and the three commands of
//! a check Job.

mod check_jobs {
    pub(crate) mod wiring;
}
mod isolated {
    pub(crate) mod wiring;
}
mod wiring;

use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Only UTF-8 variables; the adapter passes on a fixed few.
    let env = std::env::vars_os()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
        .collect();
    ExitCode::from(wiring::run(args, env).await)
}
