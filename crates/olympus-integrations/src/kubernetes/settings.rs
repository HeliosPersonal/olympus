//! What every agent Job has in common.

use std::net::Ipv4Addr;

use olympus_domain::agent_jobs::is_namespace;

use crate::settings::SettingsError;

const NAMESPACE: &str = "OLYMPUS_AGENT_NAMESPACE";
const IMAGE: &str = "OLYMPUS_AGENT_IMAGE";
const JOB_TTL_SECONDS: &str = "OLYMPUS_AGENT_JOB_TTL_SECONDS";
const API_URL: &str = "OLYMPUS_AGENT_API_URL";
const API_IP: &str = "OLYMPUS_AGENT_API_IP";
const PROXY_IP: &str = "OLYMPUS_AGENT_PROXY_IP";
const PROXY_PORT: &str = "OLYMPUS_AGENT_PROXY_PORT";
const MAX_HOST_CHARS: usize = 253;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentJobSettings {
    pub namespace: String,
    /// Pinned by digest.
    pub image: String,
    /// The namespace quota counts finished Jobs too, so keep it short.
    pub job_ttl_seconds: i64,
    pub api_url: String,
    /// The pod has no DNS, so it learns the address of the API from the Job.
    pub api_ip: Ipv4Addr,
    pub proxy_ip: Ipv4Addr,
    pub proxy_port: u16,
}

impl AgentJobSettings {
    pub fn from_lookup(get: &dyn Fn(&str) -> Option<String>) -> Result<Self, SettingsError> {
        let or = |name: &str, default: &str| get(name).unwrap_or_else(|| default.to_owned());
        let required = |name: &'static str| get(name).ok_or(SettingsError::Missing(name));
        let address = |name: &'static str| {
            required(name)?
                .parse::<Ipv4Addr>()
                .map_err(|_| SettingsError::Invalid(name))
        };
        let check = |value: String, ok: fn(&str) -> bool, name: &'static str| {
            if ok(&value) {
                Ok(value)
            } else {
                Err(SettingsError::Invalid(name))
            }
        };
        Ok(Self {
            namespace: check(or(NAMESPACE, "olympus-agents"), is_namespace, NAMESPACE)?,
            image: check(required(IMAGE)?, is_pinned_image, IMAGE)?,
            job_ttl_seconds: or(JOB_TTL_SECONDS, "3600")
                .parse()
                .ok()
                .filter(|ttl| (60..=604_800).contains(ttl))
                .ok_or(SettingsError::Invalid(JOB_TTL_SECONDS))?,
            api_url: check(
                or(API_URL, "http://olympus-api.olympus.svc.cluster.local:8080"),
                |url| host_of(url).is_some(),
                API_URL,
            )?,
            api_ip: address(API_IP)?,
            proxy_ip: address(PROXY_IP)?,
            proxy_port: or(PROXY_PORT, "3128")
                .parse()
                .ok()
                .filter(|port| *port != 0)
                .ok_or(SettingsError::Invalid(PROXY_PORT))?,
        })
    }
}

/// `<name>@sha256:<64 lower-case hex digits>`.
fn is_pinned_image(image: &str) -> bool {
    let Some((name, digest)) = image.split_once("@sha256:") else {
        return false;
    };
    !name.is_empty()
        && name
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_' | b'/' | b':' | b'-'))
        && digest.len() == 64
        && digest
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The host name of `http(s)://<host>[:<port>]`, `None` for anything else.
pub(super) fn host_of(url: &str) -> Option<&str> {
    let authority = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))?;
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    let port_is_valid = port.is_none_or(|port| {
        port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok_and(|port| port != 0)
    });
    // A name whose last label is a number is read as an address.
    let is_address = host
        .rsplit('.')
        .next()
        .is_some_and(|label| label.bytes().all(|b| b.is_ascii_digit()));
    let is_name = host.len() <= MAX_HOST_CHARS && host.split('.').all(is_namespace) && !is_address;
    (is_name && port_is_valid).then_some(host)
}
