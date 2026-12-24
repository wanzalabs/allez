//! Token verification.
//!
//! The engine depends on [`TokenVerifier`]; [`Hs256`] is the v0 adapter.
//! Tokens are minted by the customer's backend; [`Hs256::sign`] exists for
//! dev tools and tests.
#![deny(missing_docs)]

mod keys;
mod sealed;
mod turn;
pub use keys::{KeyStore, KeysFileError, LiveKeys};
pub use sealed::{SealedError, SecretsKey};
pub use turn::{turn_credential, turn_credentials, TurnCredentials};

use jsonwebtoken::{decode, encode, Algorithm, DecodingKey, EncodingKey, Header, Validation};
use allez_domain::{Capability, ProjectId, Role, RoomId, UserId, MAX_META_BYTES};
use serde::{Deserialize, Serialize};

/// A verified identity and grant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    /// The project of the key that signed the token.
    pub project: ProjectId,
    /// Issuer (customer app id).
    pub issuer: String,
    /// User.
    pub user_id: UserId,
    /// Display name.
    pub name: String,
    /// App metadata others see: a JSON object, as text.
    pub meta: Option<String>,
    /// Room the token is for.
    pub room: RoomId,
    /// Maximum starting role.
    pub role: Role,
    /// Narrowing capabilities, when the token lists them.
    pub caps: Option<Vec<Capability>>,
    /// Expiry (unix seconds).
    pub expires_at: u64,
}

/// Why a token was rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AuthError {
    /// Bad signature, malformed, expired, …
    #[error("invalid token: {0}")]
    Invalid(String),
    /// Wildcard-room tokens are for the Server API only.
    #[error("this token cannot join rooms")]
    NotForRooms,
}

/// Port: verify a client token.
pub trait TokenVerifier: Send + Sync + 'static {
    /// Verify and decode.
    fn verify(&self, token: &str) -> Result<Grant, AuthError>;

    /// Verify a Server API token: `room` `*`, living at most
    /// [`API_TOKEN_MAX_SECS`]. Gives the signing key's project.
    fn verify_api(&self, token: &str) -> Result<ProjectId, AuthError> {
        let _ = token;
        Err(AuthError::Invalid("API tokens are not accepted".into()))
    }

    /// The key a token says it's signed with, and its project if the key is
    /// one there is. Nothing is checked: only for saying whose a refused
    /// token claims to be.
    fn key_named(&self, token: &str) -> Option<(Option<ProjectId>, String)> {
        let _ = token;
        None
    }
}

/// The longest a Server API token may live (`exp - iat`): a leaked one
/// stops working soon.
pub const API_TOKEN_MAX_SECS: u64 = 600;

/// JWT claims on the wire (mirrors `TokenClaims` in the protocol schema).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claims {
    /// Issuer.
    pub iss: String,
    /// User id.
    pub sub: String,
    /// Display name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Room id, or `*`.
    pub room: String,
    /// Role: host | cohost | audience | hidden.
    pub role: String,
    /// Capability strings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caps: Option<Vec<String>>,
    /// App metadata others see: an object, at most 2 KiB as JSON.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<serde_json::Map<String, serde_json::Value>>,
    /// Issued at (unix seconds).
    pub iat: u64,
    /// Expiry (unix seconds).
    pub exp: u64,
}

/// HS256 shared-secret verifier: one key, belonging to one project.
pub struct Hs256 {
    decoding: DecodingKey,
    encoding: EncodingKey,
    project: ProjectId,
    /// The key id, sent in the JWT header when signing.
    kid: Option<String>,
}

impl std::fmt::Debug for Hs256 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hs256").field("project", &self.project).field("kid", &self.kid).finish_non_exhaustive()
    }
}

/// The secret is too short to be safe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("token secret must be at least 32 bytes")]
pub struct WeakSecret;

impl Hs256 {
    /// The default project's key, from a shared secret (at least 32
    /// bytes); its tokens carry no `kid`.
    pub fn new(secret: &[u8]) -> Result<Self, WeakSecret> {
        Self::key(ProjectId::default_project(), None, secret)
    }

    /// Key `kid` of `project`.
    pub fn key(project: ProjectId, kid: Option<String>, secret: &[u8]) -> Result<Self, WeakSecret> {
        if secret.len() < 32 {
            return Err(WeakSecret);
        }
        Ok(Self { decoding: DecodingKey::from_secret(secret), encoding: EncodingKey::from_secret(secret), project, kid })
    }

    /// Sign claims (dev tools and tests), with this key's `kid`.
    pub fn sign(&self, claims: &Claims) -> Result<String, AuthError> {
        let mut header = Header::new(Algorithm::HS256);
        header.kid.clone_from(&self.kid);
        encode(&header, claims, &self.encoding).map_err(|e| AuthError::Invalid(e.to_string()))
    }
}

fn parse_role(role: &str) -> Result<Role, AuthError> {
    Ok(match role {
        "host" => Role::Host,
        "cohost" => Role::Cohost,
        "audience" => Role::Audience,
        "hidden" => Role::Hidden,
        other => return Err(AuthError::Invalid(format!("unknown role {other:?}"))),
    })
}

impl Hs256 {
    fn claims(&self, token: &str) -> Result<Claims, AuthError> {
        let mut validation = Validation::new(Algorithm::HS256);
        validation.set_required_spec_claims(&["exp", "sub", "iss"]);
        validation.leeway = 30;
        Ok(decode::<Claims>(token, &self.decoding, &validation)
            .map_err(|e| {
                use jsonwebtoken::errors::ErrorKind;
                AuthError::Invalid(match e.kind() {
                    ErrorKind::ExpiredSignature => "it has expired".into(),
                    ErrorKind::InvalidSignature => "it was signed with another secret".into(),
                    _ => e.to_string(),
                })
            })?
            .claims)
    }
}

impl TokenVerifier for Hs256 {
    fn verify_api(&self, token: &str) -> Result<ProjectId, AuthError> {
        let claims = self.claims(token)?;
        if claims.room != "*" {
            return Err(AuthError::Invalid("not a Server API token (room must be \"*\")".into()));
        }
        if claims.exp.saturating_sub(claims.iat) > API_TOKEN_MAX_SECS {
            return Err(AuthError::Invalid(format!("Server API tokens live at most {API_TOKEN_MAX_SECS} s")));
        }
        Ok(self.project.clone())
    }

    fn verify(&self, token: &str) -> Result<Grant, AuthError> {
        let claims = self.claims(token)?;
        if claims.room == "*" {
            return Err(AuthError::NotForRooms);
        }
        let caps = claims
            .caps
            .map(|caps| caps.iter().map(|c| c.parse::<Capability>().map_err(|e| AuthError::Invalid(e.to_string()))).collect::<Result<Vec<_>, _>>())
            .transpose()?;
        let meta = claims.meta.map(|m| serde_json::Value::Object(m).to_string());
        if meta.as_ref().is_some_and(|m| m.len() > MAX_META_BYTES) {
            return Err(AuthError::Invalid(format!("its meta is over {MAX_META_BYTES} bytes")));
        }
        Ok(Grant {
            project: self.project.clone(),
            issuer: claims.iss,
            name: claims.name.unwrap_or_else(|| claims.sub.clone()),
            meta,
            user_id: claims.sub.into(),
            room: claims.room.into(),
            role: parse_role(&claims.role)?,
            caps,
            expires_at: claims.exp,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &[u8] = b"0123456789abcdef0123456789abcdef";

    fn claims(room: &str, exp: u64) -> Claims {
        Claims { iss: "app".into(), sub: "u1".into(), name: None, room: room.into(), role: "host".into(), caps: Some(vec!["subscribe".into()]), meta: None, iat: 0, exp }
    }

    #[test]
    fn round_trip() {
        let hs = Hs256::new(SECRET).unwrap();
        let token = hs.sign(&claims("r1", 4_000_000_000)).unwrap();
        let grant = hs.verify(&token).unwrap();
        assert_eq!(grant.user_id.as_str(), "u1");
        assert_eq!(grant.role, Role::Host);
        assert_eq!(grant.caps, Some(vec![Capability::Subscribe]));
    }

    #[test]
    fn meta_is_an_object_of_at_most_2_kib() {
        let hs = Hs256::new(SECRET).unwrap();
        let with = |text: String| {
            let meta = serde_json::json!({ "a": text }).as_object().cloned();
            hs.verify(&hs.sign(&Claims { meta, ..claims("r1", 4_000_000_000) }).unwrap())
        };
        assert_eq!(with("x".into()).unwrap().meta.as_deref(), Some(r#"{"a":"x"}"#));
        assert!(with("x".repeat(MAX_META_BYTES - 8)).is_ok());
        assert_eq!(with("x".repeat(MAX_META_BYTES - 7)).unwrap_err().to_string(), AuthError::Invalid("its meta is over 2048 bytes".into()).to_string());
    }

    #[test]
    fn rejects_expired_wrong_key_wildcard_and_weak_secret() {
        let hs = Hs256::new(SECRET).unwrap();
        assert!(matches!(hs.verify(&hs.sign(&claims("r1", 1)).unwrap()), Err(AuthError::Invalid(_))));
        let other = Hs256::new(b"ffffffffffffffffffffffffffffffff").unwrap();
        assert!(matches!(other.verify(&hs.sign(&claims("r1", 4_000_000_000)).unwrap()), Err(AuthError::Invalid(_))));
        assert_eq!(hs.verify(&hs.sign(&claims("*", 4_000_000_000)).unwrap()), Err(AuthError::NotForRooms));
        assert_eq!(Hs256::new(b"short").unwrap_err(), WeakSecret);
    }
}
