//! What `keys_db` and `usage_db` share to reach a console's Postgres.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Result};

/// The longest wait for the database to answer.
pub const PATIENCE: Duration = Duration::from_secs(10);

/// The database `url` names, read from the setting `var`.
pub fn config(var: &str, url: &str) -> Result<tokio_postgres::Config> {
    // The URL holds a password: say what's wrong without repeating it.
    let Ok(mut config) = url.parse::<tokio_postgres::Config>() else { bail!("{var} isn't a Postgres URL") };
    config.application_name("allez").connect_timeout(PATIENCE);
    Ok(config)
}

/// TLS as the URL's `sslmode` asks, checked against public roots.
// `ring` is what the rest of the server uses (reqwest, tokens); its
// deprecation is about post-quantum key exchange, which this doesn't need.
#[allow(deprecated)]
pub fn tls() -> Result<tokio_postgres_rustls::MakeRustlsConnect> {
    let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider())).with_safe_default_protocol_versions()?.with_root_certificates(roots).with_no_client_auth();
    Ok(tokio_postgres_rustls::MakeRustlsConnect::new(config))
}
