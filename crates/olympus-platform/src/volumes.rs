//! Size of a volume and age of the newest backup, read with `std::fs`.

use std::io;
use std::path::Path;

use chrono::{DateTime, Utc};
use olympus_domain::clock::Clock;

/// Sum of the sizes of the regular files under `root`; symlinks are not followed.
pub fn used_bytes(root: &Path) -> io::Result<u64> {
    let mut total = 0;
    for entry in std::fs::read_dir(root)? {
        let entry = entry?;
        // Neither call follows a symlink. An entry may vanish while the store works.
        let size = entry.metadata().and_then(|meta| {
            if meta.is_dir() {
                used_bytes(&entry.path())
            } else if meta.is_file() {
                Ok(meta.len())
            } else {
                Ok(0)
            }
        });
        match size {
            Ok(size) => total += size,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(total)
}

/// Seconds since `created_at` of `<root>/LATEST.json`; a future instant gives 0.
/// `None` when the marker is absent or unreadable.
pub fn backup_age_seconds(root: &Path, clock: &dyn Clock) -> Option<u64> {
    let text = std::fs::read_to_string(root.join("LATEST.json")).ok()?;
    let marker: serde_json::Value = serde_json::from_str(&text).ok()?;
    let created: DateTime<Utc> = marker.get("created_at")?.as_str()?.parse().ok()?;
    Some(u64::try_from((clock.now() - created).num_seconds()).unwrap_or(0))
}
