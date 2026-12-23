//! The digest of content that is checked while it is read.

use sha2::{Digest, Sha256};

/// SHA-256 of bytes that arrive in pieces.
#[derive(Default)]
pub struct ContentDigest(Sha256);

impl ContentDigest {
    pub fn update(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    /// Whether the bytes so far have this digest, in lower case hex.
    pub fn matches(self, sha256_hex: &str) -> bool {
        let hex: String = self
            .0
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        hex == sha256_hex
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_have_the_digest_of_the_whole() {
        let mut digest = ContentDigest::default();
        digest.update(b"a");
        digest.update(b"bc");

        assert!(digest.matches("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"));
    }
}
