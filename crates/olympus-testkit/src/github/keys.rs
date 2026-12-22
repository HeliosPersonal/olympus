//! The GitHub App of a test: its RSA keys, generated once per process and never stored, and the
//! installation tokens that a JWT signed by one of them buys.

use std::{
    collections::BTreeMap,
    fmt,
    io::Write,
    process::{Command, Stdio},
    sync::OnceLock,
};

use axum::{http::HeaderMap, response::Response};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use jsonwebtoken::{Algorithm, DecodingKey, Validation};
use serde_json::{Map, Value, json};

use super::{
    Endpoint,
    rest::{bearer, broken, failure, injected, reply},
    state::{APP_ID, INSTALLATION_ID, Shared},
};

/// An App key pair in PEM.
pub struct AppKey {
    pub private_pem: String,
    pub public_pem: String,
}

impl fmt::Debug for AppKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AppKey(..)")
    }
}

/// Two different keys, so that a test can rotate from one to the other.
pub fn app_keys() -> &'static [AppKey; 2] {
    static KEYS: OnceLock<[AppKey; 2]> = OnceLock::new();
    KEYS.get_or_init(|| [generate(), generate()])
}

fn generate() -> AppKey {
    let private_pem = openssl(&["genrsa", "2048"], None);
    let public_pem = openssl(&["rsa", "-pubout"], Some(&private_pem));
    AppKey {
        private_pem,
        public_pem,
    }
}

fn openssl(args: &[&str], input: Option<&str>) -> String {
    let mut child = Command::new("openssl")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("openssl is required for agent-delivery tests");
    let mut stdin = child.stdin.take().expect("stdin is piped");
    stdin
        .write_all(input.unwrap_or_default().as_bytes())
        .expect("write to openssl");
    drop(stdin);
    let output = child.wait_with_output().expect("run openssl");
    assert!(output.status.success(), "openssl {args:?} failed");
    String::from_utf8(output.stdout).expect("PEM is text")
}

pub(super) async fn token(
    shared: &Shared,
    installation: &str,
    headers: &HeaderMap,
    body: Value,
) -> Response {
    let jwt = bearer(headers).unwrap_or_default().to_owned();
    let fault = {
        let mut inner = shared.lock();
        inner.app_jwts.push(jwt.clone());
        inner.token_requests.push(body.clone());
        inner.fault(Endpoint::Token)
    };
    let name = body["repositories"][0].as_str().unwrap_or_default();
    let repository = shared
        .repositories
        .iter()
        .find(|known| known.split('/').nth(1) == Some(name))
        .cloned();
    let lost = shared.lock().loses(Endpoint::Token);
    let response = if let Some(fault) = fault {
        injected(fault).await
    } else if !valid_jwt(shared, &jwt) {
        failure(401)
    } else if installation != INSTALLATION_ID {
        failure(404)
    } else if let Some(repository) = &repository {
        issued(shared, repository, &body)
    } else {
        failure(422)
    };
    let status = response.status().as_u16();
    shared.lock().record(
        Endpoint::Token,
        repository.as_deref().unwrap_or_default(),
        status,
        body,
    );
    if lost {
        broken(status, "application/json")
    } else {
        response
    }
}

fn valid_jwt(shared: &Shared, jwt: &str) -> bool {
    let keys = shared.lock().keys.clone();
    let signed = keys.iter().any(|pem| {
        let mut validation = Validation::new(Algorithm::RS256);
        // The clock of the test decides about the times, not the clock of the host.
        validation.validate_exp = false;
        validation.validate_aud = false;
        validation.required_spec_claims.clear();
        DecodingKey::from_rsa_pem(pem.as_bytes())
            .is_ok_and(|key| jsonwebtoken::decode::<Value>(jwt, &key, &validation).is_ok())
    });
    let claims: Value = jwt
        .split('.')
        .nth(1)
        .and_then(|part| URL_SAFE_NO_PAD.decode(part).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or(Value::Null);
    let now = shared.clock.now().timestamp();
    let (Some(iat), Some(exp)) = (claims["iat"].as_i64(), claims["exp"].as_i64()) else {
        return false;
    };
    signed && claims["iss"] == APP_ID && iat <= now && now < exp && exp <= now + 600
}

fn issued(shared: &Shared, repository: &str, body: &Value) -> Response {
    let mut permissions: BTreeMap<String, String> = body["permissions"]
        .as_object()
        .map(|map| {
            map.iter()
                .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default();
    permissions.insert("metadata".to_owned(), "read".to_owned());
    let widen = std::mem::take(&mut shared.lock().widen_next);
    let mut repositories = vec![repository.to_owned()];
    if widen {
        permissions.insert("contents".to_owned(), "write".to_owned());
        repositories.extend(
            shared
                .repositories
                .iter()
                .filter(|known| *known != repository)
                .take(1)
                .cloned(),
        );
    }
    let token = shared.issue(repository, permissions.clone());
    let repositories: Vec<Value> = repositories
        .iter()
        .map(|full| json!({"name": full.split('/').nth(1), "full_name": full}))
        .collect();
    let permissions: Map<String, Value> = permissions
        .into_iter()
        .map(|(key, value)| (key, Value::String(value)))
        .collect();
    reply(
        201,
        &json!({"token": token, "permissions": permissions, "repositories": repositories}),
    )
}
