#[derive(Debug, Clone)]
pub struct RequestKey(String);
impl TryFrom<String> for RequestKey {
    type Error = RequestKeyError;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        if !s.is_empty()
            && s.len() <= 128
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._:-".contains(&c))
        {
            Ok(Self(s))
        } else {
            Err(RequestKeyError::Invalid)
        }
    }
}
impl TryFrom<&str> for RequestKey {
    type Error = RequestKeyError;
    fn try_from(s: &str) -> Result<Self, Self::Error> {
        Self::try_from(s.to_owned())
    }
}

impl RequestKey {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RequestKeyError {
    #[error("invalid request key")]
    Invalid,
}
