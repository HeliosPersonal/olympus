//! Size of a volume and age of the newest backup.

use std::io;
use std::path::Path;

use chrono::{DateTime, Utc};
use olympus_domain::clock::Clock;

/// Sum of the sizes of the regular files under `root`; symlinks are not followed.
/// Fails when `root` cannot be read; a directory below it that cannot be read is left out.
/// Every step yields to the runtime, so a caller's timeout applies.
pub async fn used_bytes(root: &Path) -> io::Result<u64> {
    let mut total = 0;
    let mut pending = vec![tokio::fs::read_dir(root).await?];
    while let Some(mut entries) = pending.pop() {
        loop {
            let entry = match entries.next_entry().await {
                Ok(Some(entry)) => entry,
                Ok(None) => break,
                Err(error) => {
                    skipped(root, &error);
                    break;
                }
            };
            // Neither call follows a symlink.
            match entry.metadata().await {
                Ok(meta) if meta.is_file() => total += meta.len(),
                Ok(meta) if meta.is_dir() => match tokio::fs::read_dir(entry.path()).await {
                    Ok(below) => pending.push(below),
                    Err(error) => skipped(&entry.path(), &error),
                },
                Ok(_) => {}
                Err(error) => skipped(&entry.path(), &error),
            }
        }
    }
    Ok(total)
}

/// An entry may vanish while the store works; every other failure is reported.
fn skipped(path: &Path, error: &io::Error) {
    if error.kind() != io::ErrorKind::NotFound {
        tracing::warn!(path = %path.display(), %error, "left out of the volume size");
    }
}

/// Seconds since `created_at` of `<root>/LATEST.json`; a future instant gives 0.
/// `None` when the marker is absent or unreadable.
pub fn backup_age_seconds(root: &Path, clock: &dyn Clock) -> Option<u64> {
    let text = std::fs::read_to_string(root.join("LATEST.json")).ok()?;
    let marker: serde_json::Value = serde_json::from_str(&text).ok()?;
    let created: DateTime<Utc> = marker.get("created_at")?.as_str()?.parse().ok()?;
    Some(u64::try_from((clock.now() - created).num_seconds()).unwrap_or(0))
}
