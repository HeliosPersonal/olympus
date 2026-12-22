//! Test-only Azure Blob store backed by Azurite (T9). Compiled only with feature `testing`.

use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bytes::{Bytes, BytesMut};
use futures::{StreamExt, TryStreamExt};
use hmac::{Hmac, KeyInit, Mac};
use reqwest::{Method, Response, StatusCode};
use sha2::{Digest, Sha256};

use olympus_app::artifacts::store::{
    ArtifactStore, ByteStream, ObjectStream, PutLimits, StoreError, StoredObject,
};
use olympus_domain::artifacts::key::StorageKey;

pub const AZURITE_ACCOUNT: &str = "devstoreaccount1";
/// Public development key of the Azurite emulator ("Well-known storage account and key"); not a secret.
const AZURITE_KEY: &str =
    "Eby8vdM02xNOcqFlqUwJPLlmEtlCDXJ1OUzFT50uSRZ6IFsuFq2UVErCz4I6tq/K1SZFPTOtr/KBHBeksoGMGw==";
const API_VERSION: &str = "2023-11-03";

#[derive(Debug)]
pub struct AzuriteStore {
    client: reqwest::Client,
    endpoint: String,
    container: String,
}

fn io_error(message: impl Into<String>) -> StoreError {
    StoreError::Io(std::io::Error::other(message.into()))
}

fn http_error(error: reqwest::Error) -> StoreError {
    io_error(format!("azurite request failed: {error}"))
}

async fn unexpected(operation: &str, response: Response) -> StoreError {
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    io_error(format!("azurite {operation} returned {status}: {text}"))
}

impl AzuriteStore {
    pub async fn connect(endpoint: &str, container: &str) -> Result<AzuriteStore, StoreError> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(http_error)?;
        let store = AzuriteStore {
            client,
            endpoint: endpoint.trim_end_matches('/').to_string(),
            container: container.to_string(),
        };
        let response = store
            .send(Method::PUT, "", &[("restype", "container")], &[], None)
            .await?;
        match response.status() {
            status if status.is_success() || status == StatusCode::CONFLICT => Ok(store),
            _ => Err(unexpected("create container", response).await),
        }
    }

    pub async fn unique(endpoint: &str) -> Result<AzuriteStore, StoreError> {
        let id = crate::ids::new_id();
        // The tail of a v7 UUID is random; the head is a timestamp.
        let suffix = hex::encode(&id.as_bytes()[12..]);
        Self::connect(endpoint, &format!("olympus-test-{suffix}")).await
    }

    /// Test hook: replaces the blob bytes without any check.
    pub async fn overwrite_raw(&self, key: &StorageKey, bytes: Bytes) -> Result<(), StoreError> {
        let response = self
            .send(
                Method::PUT,
                key.as_str(),
                &[],
                &[("x-ms-blob-type", "BlockBlob")],
                Some(bytes),
            )
            .await?;
        if response.status().is_success() {
            Ok(())
        } else {
            Err(unexpected("overwrite", response).await)
        }
    }

    pub async fn drop_container(&self) -> Result<(), StoreError> {
        let response = self
            .send(Method::DELETE, "", &[("restype", "container")], &[], None)
            .await?;
        if response.status().is_success() || response.status() == StatusCode::NOT_FOUND {
            Ok(())
        } else {
            Err(unexpected("delete container", response).await)
        }
    }

    /// Sends a SharedKey-signed request. `blob` is empty for container operations.
    // reason: test harness boundary until T10
    #[allow(clippy::disallowed_methods)]
    async fn send(
        &self,
        method: Method,
        blob: &str,
        query: &[(&str, &str)],
        extra: &[(&str, &str)],
        body: Option<Bytes>,
    ) -> Result<Response, StoreError> {
        let mut url = format!("{}/{}", self.endpoint, self.container);
        if !blob.is_empty() {
            url.push('/');
            url.push_str(blob);
        }
        let parsed = reqwest::Url::parse(&url).map_err(|e| io_error(format!("bad url: {e}")))?;

        let date = httpdate::fmt_http_date(SystemTime::now());
        let mut ms_headers: Vec<(String, String)> = vec![
            ("x-ms-date".into(), date),
            ("x-ms-version".into(), API_VERSION.into()),
        ];
        let mut if_none_match = "";
        for (name, value) in extra {
            if name.eq_ignore_ascii_case("if-none-match") {
                if_none_match = value;
            } else {
                ms_headers.push((name.to_ascii_lowercase(), (*value).to_string()));
            }
        }
        ms_headers.sort();

        let length = match &body {
            Some(bytes) if !bytes.is_empty() => bytes.len().to_string(),
            _ => String::new(),
        };
        let mut canonical_headers = String::new();
        for (name, value) in &ms_headers {
            canonical_headers.push_str(&format!("{name}:{value}\n"));
        }
        let mut sorted_query: Vec<(String, &str)> = query
            .iter()
            .map(|(k, v)| (k.to_ascii_lowercase(), *v))
            .collect();
        sorted_query.sort();
        let mut canonical_resource = format!("/{AZURITE_ACCOUNT}{}", parsed.path());
        for (name, value) in &sorted_query {
            canonical_resource.push_str(&format!("\n{name}:{value}"));
        }
        // VERB, Content-Encoding, Content-Language, Content-Length, Content-MD5, Content-Type,
        // Date, If-Modified-Since, If-Match, If-None-Match, If-Unmodified-Since, Range.
        let to_sign = format!(
            "{method}\n\n\n{length}\n\n\n\n\n\n{if_none_match}\n\n\n{canonical_headers}{canonical_resource}"
        );
        let key = STANDARD
            .decode(AZURITE_KEY)
            .map_err(|e| io_error(format!("bad key: {e}")))?;
        let mut mac = Hmac::<Sha256>::new_from_slice(&key).map_err(|e| io_error(e.to_string()))?;
        mac.update(to_sign.as_bytes());
        let signature = STANDARD.encode(mac.finalize().into_bytes());

        let mut request = self.client.request(method, parsed).query(query).header(
            "Authorization",
            format!("SharedKey {AZURITE_ACCOUNT}:{signature}"),
        );
        for (name, value) in &ms_headers {
            request = request.header(name.as_str(), value.as_str());
        }
        if !if_none_match.is_empty() {
            request = request.header("If-None-Match", if_none_match);
        }
        if let Some(bytes) = body {
            request = request.header("Content-Length", bytes.len()).body(bytes);
        }
        request.send().await.map_err(http_error)
    }
}

#[async_trait]
impl ArtifactStore for AzuriteStore {
    async fn put(
        &self,
        key: &StorageKey,
        mut body: ByteStream,
        limits: PutLimits,
    ) -> Result<StoredObject, StoreError> {
        let mut buffer = BytesMut::new();
        while let Some(chunk) = body.next().await {
            let chunk = chunk?;
            if buffer.len() as u64 + chunk.len() as u64 > limits.max_bytes {
                return Err(StoreError::TooLarge {
                    limit: limits.max_bytes,
                });
            }
            buffer.extend_from_slice(&chunk);
        }
        let sha256: [u8; 32] = Sha256::digest(&buffer).into();
        if limits.expected_sha256.is_some_and(|want| want != sha256) {
            return Err(StoreError::ChecksumMismatch);
        }
        let size = buffer.len() as u64;
        let response = self
            .send(
                Method::PUT,
                key.as_str(),
                &[],
                &[("x-ms-blob-type", "BlockBlob"), ("If-None-Match", "*")],
                Some(buffer.freeze()),
            )
            .await?;
        match response.status() {
            status if status.is_success() => Ok(StoredObject { size, sha256 }),
            StatusCode::CONFLICT | StatusCode::PRECONDITION_FAILED => {
                Err(StoreError::AlreadyExists)
            }
            _ => Err(unexpected("put", response).await),
        }
    }

    async fn get(&self, key: &StorageKey) -> Result<ObjectStream, StoreError> {
        let response = self.send(Method::GET, key.as_str(), &[], &[], None).await?;
        match response.status() {
            StatusCode::NOT_FOUND => Err(StoreError::NotFound),
            status if status.is_success() => {
                let size = response.content_length().unwrap_or_default();
                let stream = response
                    .bytes_stream()
                    .map_err(|e| std::io::Error::other(e.to_string()));
                Ok(ObjectStream {
                    size,
                    stream: Box::pin(stream),
                })
            }
            _ => Err(unexpected("get", response).await),
        }
    }

    async fn head(&self, key: &StorageKey) -> Result<Option<StoredObject>, StoreError> {
        let object = match self.get(key).await {
            Ok(object) => object,
            Err(StoreError::NotFound) => return Ok(None),
            Err(other) => return Err(other),
        };
        let mut hasher = Sha256::new();
        let mut size = 0u64;
        let mut stream = object.stream;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            size += chunk.len() as u64;
            hasher.update(&chunk);
        }
        Ok(Some(StoredObject {
            size,
            sha256: hasher.finalize().into(),
        }))
    }

    async fn delete(&self, key: &StorageKey) -> Result<(), StoreError> {
        let response = self
            .send(Method::DELETE, key.as_str(), &[], &[], None)
            .await?;
        if response.status().is_success() || response.status() == StatusCode::NOT_FOUND {
            Ok(())
        } else {
            Err(unexpected("delete", response).await)
        }
    }
}
