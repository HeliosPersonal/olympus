//! Rules of a project's identity.

/// `^[a-z0-9][a-z0-9-]{0,62}$`, the constraint of `project.slug`.
pub fn is_valid_slug(slug: &str) -> bool {
    let plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    let bytes = slug.as_bytes();
    bytes.len() <= 63
        && bytes.first().is_some_and(|&first| plain(first))
        && bytes.iter().all(|&byte| plain(byte) || byte == b'-')
}

/// 1..=200 characters after trimming.
pub fn is_valid_project_name(name: &str) -> bool {
    (1..=200).contains(&name.trim().chars().count())
}
