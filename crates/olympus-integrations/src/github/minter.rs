//! The one component that holds the private key of the App. It signs the short-lived JWT that
//! asks for installation tokens.

use std::fmt;

use jsonwebtoken::{Algorithm, EncodingKey, Header};
use olympus_domain::clock::SharedClock;
use serde_json::json;

use super::settings::GithubApp;
use crate::settings::SettingsError;

const PRIVATE_KEY: &str = "OLYMPUS_GITHUB_APP_PRIVATE_KEY";
/// How far the JWT reaches back, for a GitHub clock that is behind.
const BACKDATE_SECONDS: i64 = 60;
const LIFETIME_SECONDS: i64 = 540;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the App private key is not a usable RSA key in PEM")]
pub struct InvalidAppKey;

pub struct TokenMinter {
    app: GithubApp,
    key: EncodingKey,
    clock: SharedClock,
}

impl fmt::Debug for TokenMinter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TokenMinter(..)")
    }
}

impl TokenMinter {
    pub fn new(
        app: GithubApp,
        private_key_pem: &str,
        clock: SharedClock,
    ) -> Result<Self, InvalidAppKey> {
        let key =
            EncodingKey::from_rsa_pem(private_key_pem.as_bytes()).map_err(|_| InvalidAppKey)?;
        let minter = Self { app, key, clock };
        // A key that reads but cannot sign fails at startup and not at the first operation.
        minter.sign().map_err(|_| InvalidAppKey)?;
        Ok(minter)
    }

    pub fn from_lookup(
        get: &dyn Fn(&str) -> Option<String>,
        clock: SharedClock,
    ) -> Result<Self, SettingsError> {
        let app = GithubApp::from_lookup(get)?;
        let pem = get(PRIVATE_KEY).ok_or(SettingsError::Missing(PRIVATE_KEY))?;
        Self::new(app, &pem, clock).map_err(|_| SettingsError::Invalid(PRIVATE_KEY))
    }

    pub(super) fn app(&self) -> &GithubApp {
        &self.app
    }

    /// The JWT that identifies the App for a few minutes.
    pub(super) fn sign(&self) -> Result<String, jsonwebtoken::errors::Error> {
        let now = self.clock.now().timestamp();
        let claims = json!({
            "iat": now - BACKDATE_SECONDS,
            "exp": now + LIFETIME_SECONDS,
            "iss": self.app.app_id.to_string(),
        });
        jsonwebtoken::encode(&Header::new(Algorithm::RS256), &claims, &self.key)
    }
}
