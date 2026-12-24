//! Keys by `kid`: a server holds keys for many projects, and a
//! token's JWT header names the one that signed it. A token without `kid`
//! is the default project's (a single-secret server, as before).

use std::collections::HashMap;
use std::sync::{Arc, PoisonError, RwLock};

use jsonwebtoken::decode_header;
use allez_domain::ProjectId;
use serde::Deserialize;

use crate::{AuthError, Grant, Hs256, TokenVerifier, WeakSecret};

/// The keys a server accepts.
#[derive(Debug, Default)]
pub struct KeyStore {
    by_kid: HashMap<String, Arc<Hs256>>,
    default: Option<Arc<Hs256>>,
    live: LiveKeys,
}

/// Keys that change while the server runs, such as a console's: whoever
/// follows their source replaces them all at once. A handle: clones share
/// the same keys.
#[derive(Debug, Clone, Default)]
pub struct LiveKeys(Arc<RwLock<HashMap<String, Arc<Hs256>>>>);

impl LiveKeys {
    /// These are the keys now; any others stop working for new tokens,
    /// renewals and API calls.
    pub fn replace(&self, keys: impl IntoIterator<Item = (String, Hs256)>) {
        let keys = keys.into_iter().map(|(kid, key)| (kid, Arc::new(key))).collect();
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = keys;
    }

    fn get(&self, kid: &str) -> Option<Arc<Hs256>> {
        self.0.read().unwrap_or_else(PoisonError::into_inner).get(kid).cloned()
    }

    /// How many there are now.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.read().unwrap_or_else(PoisonError::into_inner).len()
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// A keys file couldn't be used.
#[derive(Debug, thiserror::Error)]
pub enum KeysFileError {
    /// Not the expected JSON.
    #[error("keys file: {0}")]
    Json(#[from] serde_json::Error),
    /// A secret under 32 bytes.
    #[error("keys file: the secret of key {0:?} is shorter than 32 bytes")]
    Weak(String),
    /// The same `kid` twice.
    #[error("keys file: key {0:?} appears twice")]
    Duplicate(String),
}

/// One entry of a keys file.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileKey {
    project: String,
    kid: String,
    secret: String,
}

/// A keys file: a list of keys, or `{"keys": [...], "projects": [...]}`
/// (the projects part, e.g. webhook endpoints, is read by the server).
#[derive(Deserialize)]
#[serde(untagged)]
enum KeysFile {
    List(Vec<FileKey>),
    Object {
        keys: Vec<FileKey>,
        #[serde(default, rename = "projects")]
        _projects: serde_json::Value,
    },
}

impl KeyStore {
    /// Only the default project, with one secret (no `kid` in its tokens).
    pub fn single(secret: &[u8]) -> Result<Self, WeakSecret> {
        Ok(Self { default: Some(Arc::new(Hs256::new(secret)?)), ..Self::default() })
    }

    /// Add keys from a keys file: a JSON list of `{project, kid, secret}`,
    /// or an object whose `keys` is that list.
    pub fn with_file(mut self, json: &str) -> Result<Self, KeysFileError> {
        let keys = match serde_json::from_str::<KeysFile>(json)? {
            KeysFile::List(keys) | KeysFile::Object { keys, .. } => keys,
        };
        for key in keys {
            if self.by_kid.contains_key(&key.kid) {
                return Err(KeysFileError::Duplicate(key.kid));
            }
            let verifier = Hs256::key(ProjectId::new(key.project), Some(key.kid.clone()), key.secret.as_bytes()).map_err(|_| KeysFileError::Weak(key.kid.clone()))?;
            self.by_kid.insert(key.kid, Arc::new(verifier));
        }
        Ok(self)
    }

    /// The handle for keys that change while the server runs. A key from the
    /// env or a file wins over a live one with the same `kid`.
    #[must_use]
    pub fn live(&self) -> LiveKeys {
        self.live.clone()
    }

    /// How many keys (the default and live ones included).
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_kid.len() + usize::from(self.default.is_some()) + self.live.len()
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl KeyStore {
    /// The key a token names (`kid`), else the default one.
    fn key_for(&self, token: &str) -> Result<Arc<Hs256>, AuthError> {
        let header = decode_header(token).map_err(|e| AuthError::Invalid(e.to_string()))?;
        match header.kid {
            // An unknown (or revoked) key is a bad token, never another key's.
            Some(kid) => self.by_kid.get(&kid).cloned().or_else(|| self.live.get(&kid)).ok_or_else(|| AuthError::Invalid("its key is unknown or revoked".into())),
            None => self.default.clone().ok_or_else(|| AuthError::Invalid("the token names no key".into())),
        }
    }
}

impl TokenVerifier for KeyStore {
    fn verify(&self, token: &str) -> Result<Grant, AuthError> {
        self.key_for(token)?.verify(token)
    }

    fn verify_api(&self, token: &str) -> Result<ProjectId, AuthError> {
        self.key_for(token)?.verify_api(token)
    }

    fn key_named(&self, token: &str) -> Option<(Option<ProjectId>, String)> {
        let kid = decode_header(token).ok()?.kid?;
        let key = self.by_kid.get(&kid).cloned().or_else(|| self.live.get(&kid));
        Some((key.map(|k| k.project.clone()), kid))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Claims;

    const DEFAULT: &[u8] = b"0123456789abcdef0123456789abcdef";
    const FILE: &str = r#"[
        {"project": "p_alice", "kid": "k_a1", "secret": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},
        {"project": "p_bob", "kid": "k_b1", "secret": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}
    ]"#;

    fn claims() -> Claims {
        Claims { iss: "app".into(), sub: "u1".into(), name: None, room: "lobby".into(), role: "host".into(), caps: None, meta: None, iat: 0, exp: 4_000_000_000 }
    }

    fn signer(project: &str, kid: &str, secret: &[u8]) -> Hs256 {
        Hs256::key(ProjectId::new(project), Some(kid.into()), secret).unwrap()
    }

    #[test]
    fn each_token_gets_the_project_of_the_key_that_signed_it() {
        let store = KeyStore::single(DEFAULT).unwrap().with_file(FILE).unwrap();
        assert_eq!(store.len(), 3);
        let alice = store.verify(&signer("p_alice", "k_a1", b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").sign(&claims()).unwrap()).unwrap();
        let bob = store.verify(&signer("p_bob", "k_b1", b"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb").sign(&claims()).unwrap()).unwrap();
        assert_eq!((alice.project.as_str(), bob.project.as_str()), ("p_alice", "p_bob"));
        assert_eq!(alice.room, bob.room, "the same room name, different projects");
        // No kid: the default project, as a single-secret server always was.
        let plain = store.verify(&Hs256::new(DEFAULT).unwrap().sign(&claims()).unwrap()).unwrap();
        assert_eq!(plain.project.as_str(), ProjectId::DEFAULT);
    }

    #[test]
    fn a_key_can_only_sign_for_its_own_project() {
        let store = KeyStore::single(DEFAULT).unwrap().with_file(FILE).unwrap();
        // Bob's secret under Alice's kid: Alice's key checks it, and it fails.
        let forged = signer("p_alice", "k_a1", b"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb").sign(&claims()).unwrap();
        assert!(matches!(store.verify(&forged), Err(AuthError::Invalid(_))));
        // An unknown kid isn't tried against any other key.
        let unknown = signer("p_x", "k_gone", DEFAULT).sign(&claims()).unwrap();
        assert_eq!(store.verify(&unknown), Err(AuthError::Invalid("its key is unknown or revoked".into())));
        // A store without a default secret refuses tokens without kid.
        let only_file = KeyStore::default().with_file(FILE).unwrap();
        assert!(only_file.verify(&Hs256::new(DEFAULT).unwrap().sign(&claims()).unwrap()).is_err());
    }

    #[test]
    fn keys_files_are_checked() {
        assert!(matches!(KeyStore::default().with_file(r#"[{"project":"p","kid":"k","secret":"short"}]"#), Err(KeysFileError::Weak(_))));
        let twice = r#"[{"project":"p","kid":"k","secret":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},{"project":"q","kid":"k","secret":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}]"#;
        assert!(matches!(KeyStore::default().with_file(twice), Err(KeysFileError::Duplicate(_))));
        assert!(matches!(KeyStore::default().with_file(r#"[{"project":"p","kid":"k","secret":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","x":1}]"#), Err(KeysFileError::Json(_))));
        // The object form, with the server's project settings alongside.
        let object = r#"{"keys":[{"project":"p","kid":"k","secret":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}],"projects":[{"id":"p"}]}"#;
        assert_eq!(KeyStore::default().with_file(object).unwrap().len(), 1);
    }

    #[test]
    fn server_api_tokens_name_their_project_and_live_briefly() {
        let store = KeyStore::single(DEFAULT).unwrap().with_file(FILE).unwrap();
        let alice = signer("p_alice", "k_a1", b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
        let api = |iat: u64, exp: u64, room: &str| Claims { room: room.into(), iat, exp, ..claims() };
        let now = 4_000_000_000 - 1_000;
        assert_eq!(store.verify_api(&alice.sign(&api(now, now + 600, "*")).unwrap()).unwrap().as_str(), "p_alice");
        // No kid: the default project (a single-secret server's backend).
        assert_eq!(store.verify_api(&Hs256::new(DEFAULT).unwrap().sign(&api(now, now + 60, "*")).unwrap()).unwrap().as_str(), ProjectId::DEFAULT);
        // A join token isn't an API token, and an API token can't join.
        assert!(store.verify_api(&alice.sign(&api(now, now + 60, "lobby")).unwrap()).is_err());
        assert_eq!(store.verify(&alice.sign(&api(now, now + 60, "*")).unwrap()), Err(AuthError::NotForRooms));
        // Longer than 10 minutes: refused.
        assert!(store.verify_api(&alice.sign(&api(now, now + 3_600, "*")).unwrap()).is_err());
    }

    #[test]
    fn live_keys_come_and_go_while_the_server_runs() {
        let store = KeyStore::single(DEFAULT).unwrap().with_file(FILE).unwrap();
        let carol = || signer("p_carol", "k_c1", b"cccccccccccccccccccccccccccccccc");
        let token = carol().sign(&claims()).unwrap();
        assert_eq!(store.verify(&token), Err(AuthError::Invalid("its key is unknown or revoked".into())));
        let live = store.live();
        // Created: works at once. A live key can't take over a file's kid.
        live.replace([("k_c1".to_owned(), carol()), ("k_a1".to_owned(), signer("p_evil", "k_a1", b"eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee"))]);
        assert_eq!(store.verify(&token).unwrap().project.as_str(), "p_carol");
        assert!(store.verify(&signer("p_evil", "k_a1", b"eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee").sign(&claims()).unwrap()).is_err());
        // Revoked: refused at once; the file's and default keys still work.
        live.replace([]);
        assert!(store.verify(&token).is_err());
        assert!(store.verify(&signer("p_alice", "k_a1", b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").sign(&claims()).unwrap()).is_ok());
        assert!(store.verify(&Hs256::new(DEFAULT).unwrap().sign(&claims()).unwrap()).is_ok());
    }
}
