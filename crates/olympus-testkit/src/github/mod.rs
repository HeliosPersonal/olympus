//! A GitHub that runs on the loopback interface: App tokens, the REST requests that Olympus
//! makes and `git push` into bare repositories.
//!
//! The server has its own thread and runtime, so a test may run a blocking `git` against it.

mod git_http;
mod keys;
mod listing;
mod rest;
mod state;

use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, mpsc},
    thread::JoinHandle,
};

use axum::{
    Router,
    body::Bytes,
    extract::State,
    http::{HeaderMap, Method, Uri},
    response::Response,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use hmac::{Hmac, KeyInit, Mac};
use olympus_domain::clock::SharedClock;
use serde_json::Value;
use sha2::Sha256;
use tokio::sync::oneshot;

pub use keys::{AppKey, app_keys};
use state::{Fault, Shared};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Endpoint {
    Token,
    Push,
    BranchHead,
    PrCreate,
    PrUpdate,
    PrRead,
    PrFind,
    CheckRuns,
    Reviews,
    Dispatch,
    Runs,
    /// The runs of one workflow file.
    WorkflowRuns,
}

/// A request that the fake received.
#[derive(Debug, Clone, PartialEq)]
pub struct FakeCall {
    pub endpoint: Endpoint,
    pub repository: String,
    /// 0 when the request never got an answer.
    pub status: u16,
    /// Null for `git` and `GET`.
    pub body: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dispatch {
    pub workflow: String,
    pub git_ref: String,
    pub inputs: BTreeMap<String, String>,
    pub run_id: u64,
    pub display_title: String,
    pub head_sha: String,
}

/// `sha256=<hex>`, as GitHub signs a webhook.
pub fn sign(secret: &str, body: &[u8]) -> String {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC takes a key of any size");
    mac.update(body);
    format!("sha256={}", hex::encode(mac.finalize().into_bytes()))
}

pub struct FakeGithub {
    shared: Arc<Shared>,
    stop: Option<oneshot::Sender<()>>,
    server: Option<JoinHandle<()>>,
}

impl FakeGithub {
    /// Each repository has one commit with `files` on `main`. Accepts `app_keys()[0]`.
    pub async fn start(clock: SharedClock, repositories: &[&str], files: &[(&str, &str)]) -> Self {
        crate::git::require_git();
        let root =
            std::env::temp_dir().join(format!("olympus-github-{}", crate::new_id().simple()));
        for repository in repositories {
            state::create_repository(&root.join(format!("{repository}.git")), files);
        }
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
        listener
            .set_nonblocking(true)
            .expect("make the listener nonblocking");
        let address = listener.local_addr().expect("the bound address");
        let shared = Arc::new(Shared::new(
            clock,
            root,
            repositories.iter().map(|&name| name.to_owned()).collect(),
            format!("http://{address}"),
            vec![app_keys()[0].public_pem.clone()],
        ));
        let (stop, stopped) = oneshot::channel();
        let (ready, started) = mpsc::channel();
        let state = shared.clone();
        let server = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("fake server runtime");
            runtime.block_on(async move {
                let listener = tokio::net::TcpListener::from_std(listener).expect("listener");
                let app = Router::new().fallback(route).with_state(state);
                ready.send(()).expect("the test waits");
                tokio::select! {
                    served = axum::serve(listener, app) => served.expect("serve the fake"),
                    _ = stopped => {}
                }
            });
        });
        started.recv().expect("the fake server starts");
        Self {
            shared,
            stop: Some(stop),
            server: Some(server),
        }
    }

    pub fn api_url(&self) -> String {
        self.shared.base_url.clone()
    }

    pub fn git_url(&self) -> String {
        format!("{}/git", self.shared.base_url)
    }

    pub fn repo_dir(&self, repository: &str) -> PathBuf {
        self.shared.repo_dir(repository)
    }

    pub fn branch_tip(&self, repository: &str, branch: &str) -> Option<String> {
        self.shared.tip(repository, branch)
    }

    /// Replaces the accepted App keys.
    pub fn accept_keys(&self, keys: &[&AppKey]) {
        self.shared.lock().keys = keys.iter().map(|key| key.public_pem.clone()).collect();
    }

    pub fn calls(&self) -> Vec<FakeCall> {
        self.shared.lock().calls.clone()
    }

    /// The bearer of every token request.
    pub fn app_jwts(&self) -> Vec<String> {
        self.shared.lock().app_jwts.clone()
    }

    pub fn token_requests(&self) -> Vec<Value> {
        self.shared.lock().token_requests.clone()
    }

    pub fn issued_tokens(&self) -> Vec<String> {
        self.shared.lock().issued_tokens.clone()
    }

    pub fn pull_requests(&self, repository: &str) -> Vec<Value> {
        self.shared.refresh(repository);
        let inner = self.shared.lock();
        inner
            .pulls
            .iter()
            .filter(|pull| pull.repository == repository)
            .map(|pull| self.shared.pull_json(pull))
            .collect()
    }

    pub fn dispatches(&self) -> Vec<Dispatch> {
        let inner = self.shared.lock();
        inner
            .dispatches
            .iter()
            .map(|(_, run)| run.clone())
            .collect()
    }

    /// A queued run on `main` that no dispatch created. It is listed, but `dispatches` does
    /// not count it.
    pub fn add_run(&self, repository: &str, workflow: &str, display_title: &str) -> u64 {
        let head_sha = self.shared.tip(repository, "main").unwrap_or_default();
        let now = self.shared.clock.now();
        let mut inner = self.shared.lock();
        let run_id = inner.next_run_id();
        inner.run_times.insert(run_id, now);
        inner.added_runs.push((
            repository.to_owned(),
            Dispatch {
                workflow: workflow.to_owned(),
                git_ref: "main".to_owned(),
                inputs: BTreeMap::new(),
                run_id,
                display_title: display_title.to_owned(),
                head_sha,
            },
        ));
        run_id
    }

    /// The query of every listing of the runs of one workflow, percent-decoded.
    pub fn run_listing_queries(&self) -> Vec<String> {
        self.shared.lock().run_listings.clone()
    }

    /// Ends a dispatched workflow run: it lists `completed` with this conclusion. Until then
    /// it lists `queued` with a null conclusion.
    pub fn complete_run(&self, repository: &str, run_id: u64, conclusion: &str) {
        self.shared
            .lock()
            .conclusions
            .insert((repository.to_owned(), run_id), conclusion.to_owned());
    }

    pub fn set_check_runs(&self, repository: &str, head_sha: &str, runs: &[(&str, Option<&str>)]) {
        let runs = runs
            .iter()
            .map(|(status, conclusion)| ((*status).to_owned(), conclusion.map(str::to_owned)))
            .collect();
        self.shared
            .lock()
            .check_runs
            .insert((repository.to_owned(), head_sha.to_owned()), runs);
    }

    pub fn add_review(&self, repository: &str, number: i32, user: &str, state: &str) {
        self.shared
            .lock()
            .reviews
            .entry((repository.to_owned(), number))
            .or_default()
            .push((user.to_owned(), state.to_owned()));
    }

    pub fn merge(&self, repository: &str, number: i32) {
        let now = self.shared.clock.now();
        let mut inner = self.shared.lock();
        let pull = inner
            .pulls
            .iter_mut()
            .find(|pull| pull.repository == repository && pull.number == number)
            .expect("the pull request exists");
        pull.merged_at = Some(now);
        pull.updated_at = now;
    }

    fn inject(&self, endpoint: Endpoint, fault: Fault) {
        self.shared
            .lock()
            .faults
            .entry(endpoint)
            .or_default()
            .push_back(fault);
    }

    pub fn fail_next(&self, endpoint: Endpoint, status: u16) {
        self.inject(endpoint, Fault::Status(status));
    }

    /// A 403 with `x-ratelimit-remaining: 0`.
    pub fn rate_limit_next(&self, endpoint: Endpoint) {
        self.inject(endpoint, Fault::RateLimit);
    }

    pub fn hang_next(&self, endpoint: Endpoint) {
        self.inject(endpoint, Fault::Hang);
    }

    /// The next token answer holds `contents: write` and a second repository.
    pub fn widen_next_token(&self) {
        self.shared.lock().widen_next = true;
    }

    /// Dispatches answer 204 without a run id from now on.
    pub fn legacy_dispatch(&self) {
        self.shared.lock().legacy_dispatch = true;
    }

    /// The effect is applied and the body of the answer breaks.
    pub fn lose_response(&self, endpoint: Endpoint, times: u32) {
        self.shared.lock().lost.insert(endpoint, times);
    }
}

impl Drop for FakeGithub {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            // The server may be gone already.
            let _ = stop.send(());
        }
        if let Some(server) = self.server.take() {
            let _ = server.join();
        }
    }
}

async fn route(
    State(shared): State<Arc<Shared>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let path = uri.path().to_owned();
    if path.starts_with("/git/") {
        return git_http::handle(shared, &method, &path, &headers, body).await;
    }
    let query = uri.query().unwrap_or_default();
    rest::handle(&shared, &method, &path, query, &headers, &body).await
}

/// The `Authorization` value that `git` sends for `token`.
pub fn basic_authorization(token: &str) -> String {
    format!(
        "Basic {}",
        STANDARD.encode(format!("x-access-token:{token}"))
    )
}
