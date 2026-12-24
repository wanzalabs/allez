//! Key secrets encrypted at rest, as the console stores them:
//! `v1.<nonce>.<ciphertext + tag>`, base64url without padding.
//! - AES-256-GCM under a 32-byte key kept outside the database;
//! - `<project>/<kid>` is authenticated too, so a secret copied to another
//!   key's row doesn't open.

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine as _;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};

/// The key that opens stored secrets.
pub struct SecretsKey(LessSafeKey);

impl std::fmt::Debug for SecretsKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretsKey")
    }
}

/// A stored secret didn't open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SealedError {
    /// The key isn't 32 bytes of base64.
    #[error("the secrets key must be 32 bytes, base64")]
    BadKey,
    /// Not `v1.<nonce>.<data>`.
    #[error("unknown secret format")]
    Format,
    /// Another key, another row, or changed bytes.
    #[error("the secret doesn't open with this key")]
    Closed,
}

impl SecretsKey {
    /// From 32 bytes in standard base64.
    pub fn from_base64(text: &str) -> Result<Self, SealedError> {
        let bytes = STANDARD.decode(text.trim()).map_err(|_| SealedError::BadKey)?;
        let key = UnboundKey::new(&AES_256_GCM, &bytes).map_err(|_| SealedError::BadKey)?;
        Ok(Self(LessSafeKey::new(key)))
    }

    /// The secret stored for key `kid` of `project`.
    pub fn open(&self, stored: &str, kid: &str, project: &str) -> Result<String, SealedError> {
        let mut parts = stored.split('.');
        let (Some("v1"), Some(nonce), Some(data), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
            return Err(SealedError::Format);
        };
        let decode = |part| URL_SAFE_NO_PAD.decode(part).map_err(|_| SealedError::Format);
        let nonce = Nonce::try_assume_unique_for_key(&decode(nonce)?).map_err(|_| SealedError::Format)?;
        let mut data = decode(data)?;
        let plain = self.0.open_in_place(nonce, Aad::from(format!("{project}/{kid}")), &mut data).map_err(|_| SealedError::Closed)?;
        String::from_utf8(plain.to_vec()).map_err(|_| SealedError::Format)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made by the console's own code (its `test/secrets.test.ts` has the same one).
    const STORED: &str = "v1.5O2EIx16X5for3Mg.VDNQfiUmvYGbjYt6fYVSbIGBUHkPwBeXkRmabp7DPg9ySy6W2udP2PaC4o-p1BwWOOKEdZM";

    #[test]
    fn opens_what_the_console_stored() {
        let key = SecretsKey::from_base64(&STANDARD.encode([7u8; 32])).unwrap();
        assert_eq!(key.open(STORED, "k_vector", "p_vector").unwrap(), "sk_test-vector-0123456789abcdefghijkl");
        // Another row, another key, or not a stored secret at all.
        assert_eq!(key.open(STORED, "k_other", "p_vector"), Err(SealedError::Closed));
        assert_eq!(key.open(STORED, "k_vector", "p_other"), Err(SealedError::Closed));
        assert_eq!(SecretsKey::from_base64(&STANDARD.encode([8u8; 32])).unwrap().open(STORED, "k_vector", "p_vector"), Err(SealedError::Closed));
        for junk in ["", "v1", "v1.AAAA.AAAA", "v2.a.b", "v1.*.*", "v1.a.b.c"] {
            assert!(key.open(junk, "k", "p").is_err(), "{junk}");
        }
        assert_eq!(SecretsKey::from_base64("c2hvcnQ=").unwrap_err(), SealedError::BadKey);
    }
}
