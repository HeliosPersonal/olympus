//! The GitHub App: installation tokens, the REST requests and `git push`.

mod api;
mod client;
mod merge;
mod minter;
mod push;
mod release;
mod settings;

pub use api::HttpGithub;
pub use minter::{InvalidAppKey, TokenMinter};
pub use push::GitCliRemote;
pub use release::GithubReleaseDispatcher;
pub use settings::{GithubApp, GithubEndpoints};

/// The only branches that Olympus writes.
const BRANCH_PREFIX: &str = "olympus/";

/// A branch name that can be put into a path and a refspec as it is.
fn is_plain_branch(branch: &str) -> bool {
    !branch.is_empty()
        && !branch.contains("..")
        && branch
            .split('/')
            .all(|part| !part.is_empty() && part != ".")
        && branch
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._/-".contains(&b))
}

fn is_olympus_branch(branch: &str) -> bool {
    branch.starts_with(BRANCH_PREFIX) && is_plain_branch(branch)
}

fn is_sha(value: &str) -> bool {
    value.len() == 40 && value.bytes().all(|b| b.is_ascii_hexdigit())
}
