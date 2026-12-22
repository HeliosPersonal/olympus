//! Installs the mounted client credentials and registers them for redaction.

use std::{io, path::Path};

use olympus_domain::redact::SecretRegistry;
use serde_json::Value;
use tokio::io::AsyncWriteExt;

const LABEL: &str = "credential";

/// Every string value of a JSON document.
fn register_strings(registry: &SecretRegistry, value: &Value) {
    match value {
        Value::String(text) => registry.register(LABEL, text),
        Value::Array(items) => items.iter().for_each(|v| register_strings(registry, v)),
        Value::Object(object) => object.values().for_each(|v| register_strings(registry, v)),
        _ => {}
    }
}

fn register(registry: &SecretRegistry, content: &[u8]) {
    let text = String::from_utf8_lossy(content);
    registry.register(LABEL, &text);
    registry.register(LABEL, text.trim());
    if let Ok(value) = serde_json::from_slice::<Value>(content) {
        register_strings(registry, &value);
    }
}

/// A new file that only its owner can read.
async fn write_private(path: &Path, content: &[u8]) -> io::Result<()> {
    match tokio::fs::remove_file(path).await {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .await?;
    file.write_all(content).await?;
    file.flush().await
}

/// Copies each regular file of `from` to `<home>/.claude/`. A missing directory holds none.
pub(crate) async fn install(from: &Path, home: &Path, registry: &SecretRegistry) -> io::Result<()> {
    let mut entries = match tokio::fs::read_dir(from).await {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let target = home.join(".claude");
    while let Some(entry) = entries.next_entry().await? {
        // Follows the links of a mounted Kubernetes secret; its data directories are skipped.
        if !tokio::fs::metadata(entry.path()).await?.is_file() {
            continue;
        }
        let content = tokio::fs::read(entry.path()).await?;
        register(registry, &content);
        tokio::fs::create_dir_all(&target).await?;
        write_private(&target.join(entry.file_name()), &content).await?;
    }
    Ok(())
}
