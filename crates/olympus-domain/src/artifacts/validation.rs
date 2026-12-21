#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ArtifactValidationError {
    #[error("invalid artifact name")]
    InvalidName,
    #[error("invalid media type")]
    InvalidMediaType,
}
/// Checks an already percent-decoded artifact name.
pub fn validate_name(name: &str) -> Result<(), ArtifactValidationError> {
    let chars = name.chars().count();
    if chars == 0 || chars > 255 || name.contains(['/', '\\', '\0']) || name == "." || name == ".."
    {
        return Err(ArtifactValidationError::InvalidName);
    }
    Ok(())
}

/// `^[a-z0-9.+-]+/[a-z0-9.+-]+$`
pub fn validate_media_type(value: &str) -> Result<(), ArtifactValidationError> {
    let part = |s: &str| {
        !s.is_empty()
            && s.bytes().all(|b| {
                b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'+' | b'-')
            })
    };
    match value.split_once('/') {
        Some((a, b)) if part(a) && part(b) => Ok(()),
        _ => Err(ArtifactValidationError::InvalidMediaType),
    }
}
