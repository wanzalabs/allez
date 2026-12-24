//! Short-lived TURN credentials in coturn's shared-secret scheme
//! (`use-auth-secret`, the "TURN REST API"): username
//! `<expiry unix s>:<random id>`, credential `base64(HMAC-SHA1(secret,
//! username))`. coturn checks them with the same secret; nothing is stored.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use ring::hmac;
use ring::rand::{SecureRandom, SystemRandom};

/// A TURN username and password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnCredentials {
    /// `<expiry unix s>:<random id>` (sent in clear: no user id in it).
    pub username: String,
    /// `base64(HMAC-SHA1(secret, username))`.
    pub credential: String,
}

/// The credential for `username` under `secret`.
pub fn turn_credential(secret: &[u8], username: &str) -> String {
    let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, secret);
    base64::engine::general_purpose::STANDARD.encode(hmac::sign(&key, username.as_bytes()))
}

/// Fresh credentials valid for `ttl` from `now`.
pub fn turn_credentials(secret: &[u8], ttl: Duration, now: SystemTime) -> TurnCredentials {
    let expiry = now.duration_since(UNIX_EPOCH).unwrap_or_default().saturating_add(ttl).as_secs();
    let mut id = [0u8; 8];
    // The system RNG only fails if the OS has none; a fixed id still works.
    let _ = SystemRandom::new().fill(&mut id);
    let hex = id.iter().fold(String::with_capacity(16), |mut s, b| {
        use std::fmt::Write as _;
        let _ = write!(s, "{b:02x}");
        s
    });
    let username = format!("{expiry}:{hex}");
    TurnCredentials { credential: turn_credential(secret, &username), username }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credential_matches_the_turn_rest_api() {
        // HMAC-SHA1("secret", "1700000000:user"), base64; computed with
        // `printf '1700000000:user' | openssl dgst -sha1 -hmac secret -binary | base64`.
        assert_eq!(turn_credential(b"secret", "1700000000:user"), "I/MZeIG6MwzOV8Uubr9liB2556o=");
        assert_ne!(turn_credential(b"secret", "1700000000:user"), turn_credential(b"other", "1700000000:user"));
    }

    #[test]
    fn usernames_carry_the_expiry_and_a_random_id() {
        let now = UNIX_EPOCH + Duration::from_secs(1_000);
        let a = turn_credentials(b"s", Duration::from_secs(60), now);
        let b = turn_credentials(b"s", Duration::from_secs(60), now);
        assert!(a.username.starts_with("1060:"));
        assert_ne!(a.username, b.username, "random ids");
        assert_eq!(a.credential, turn_credential(b"s", &a.username));
    }
}
