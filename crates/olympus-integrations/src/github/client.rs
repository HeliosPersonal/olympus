//! One request to the GitHub REST API and what its answer means.

use std::time::Duration;

use olympus_app::tools::GithubError;
use reqwest::{Client, Method, StatusCode, header, redirect::Policy};
use serde_json::Value;

const CONNECT_LIMIT: Duration = Duration::from_secs(10);
pub(super) const TOTAL_LIMIT: Duration = Duration::from_secs(30);

pub(super) fn build() -> Result<Client, reqwest::Error> {
    Client::builder()
        .no_proxy()
        // A redirect could take the token elsewhere.
        .redirect(Policy::none())
        .connect_timeout(CONNECT_LIMIT)
        .user_agent("olympus")
        .build()
}

pub(super) struct Call<'a> {
    pub(super) method: Method,
    pub(super) url: String,
    pub(super) query: &'a [(&'a str, &'a str)],
    pub(super) body: Option<Value>,
    /// The App JWT or an installation token.
    pub(super) bearer: &'a str,
    pub(super) limit: Duration,
}

/// A successful answer. No error holds any text of an answer.
pub(super) struct Answer {
    pub(super) status: u16,
    body: Vec<u8>,
}

impl Answer {
    /// The JSON body of the one status that the request expects.
    pub(super) fn json(&self, expected: u16) -> Result<Value, GithubError> {
        if self.status != expected {
            return Err(GithubError::Unreadable);
        }
        serde_json::from_slice(&self.body).map_err(|_| GithubError::Unreadable)
    }
}

pub(super) async fn send(http: &Client, call: Call<'_>) -> Result<Answer, GithubError> {
    let mut request = http
        .request(call.method, call.url)
        .timeout(call.limit)
        .header(header::ACCEPT, "application/vnd.github+json")
        .header("x-github-api-version", "2022-11-28")
        .bearer_auth(call.bearer);
    if !call.query.is_empty() {
        request = request.query(call.query);
    }
    if let Some(body) = &call.body {
        request = request.json(body);
    }
    let response = request.send().await.map_err(|error| broken(&error))?;
    let status = response.status();
    if !status.is_success() {
        return Err(refusal(status, response.headers()));
    }
    let body = response.bytes().await.map_err(|error| broken(&error))?;
    Ok(Answer {
        status: status.as_u16(),
        body: body.to_vec(),
    })
}

fn broken(error: &reqwest::Error) -> GithubError {
    if error.is_timeout() {
        GithubError::Timeout
    } else {
        GithubError::Transport
    }
}

fn refusal(status: StatusCode, headers: &header::HeaderMap) -> GithubError {
    let limited = headers.contains_key(header::RETRY_AFTER)
        || headers
            .get("x-ratelimit-remaining")
            .is_some_and(|left| left == "0");
    match status.as_u16() {
        401 => GithubError::Unauthorized,
        403 if limited => GithubError::RateLimited,
        403 => GithubError::Forbidden,
        404 => GithubError::NotFound,
        422 => GithubError::Validation,
        429 => GithubError::RateLimited,
        code @ 300..=499 => GithubError::Rejected(code),
        code @ 500..=599 => GithubError::Server(code),
        _ => GithubError::Transport,
    }
}
