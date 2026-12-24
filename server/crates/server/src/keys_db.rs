//! Keys from a console's Postgres, followed while the server
//! runs. The contract, for any console:
//! - **a view `allez_keys (kid, project, secret)`**, all text: the active
//!   keys only, each secret sealed as `allez_auth::SecretsKey` opens it;
//! - **`NOTIFY allez_keys`** whenever it changes. The server re-reads the
//!   view then, and every 30 s in case a notification was missed.
//!
//! The database must answer at startup. If it goes away later, the server
//! keeps the last keys it read and reconnects: live rooms go on, but a key
//! revoked meanwhile works until it's back.

use std::collections::HashSet;

use anyhow::{bail, Context, Result};
use allez_auth::{Hs256, LiveKeys, SecretsKey};
use allez_domain::ProjectId;
use tokio::time::timeout;
use tokio_postgres::Client;

use crate::follow::{self, Followed};
use crate::pg::{self, PATIENCE};

/// Where the keys are, and what opens their secrets.
#[derive(Debug)]
pub struct Config {
    postgres: tokio_postgres::Config,
    secrets: SecretsKey,
}

impl Config {
    /// `ALLEZ_KEYS_DATABASE_URL` and `ALLEZ_KEYS_SECRET`, together;
    /// `None` without them.
    pub fn from_env() -> Result<Option<Self>> {
        match (std::env::var("ALLEZ_KEYS_DATABASE_URL"), std::env::var("ALLEZ_KEYS_SECRET")) {
            (Ok(url), Ok(secret)) => Self::new(&url, &secret).map(Some),
            (Err(_), Err(_)) => Ok(None),
            _ => bail!("ALLEZ_KEYS_DATABASE_URL and ALLEZ_KEYS_SECRET go together"),
        }
    }

    fn new(url: &str, secret: &str) -> Result<Self> {
        let postgres = pg::config("ALLEZ_KEYS_DATABASE_URL", url)?;
        Ok(Self { postgres, secrets: SecretsKey::from_base64(secret).context("ALLEZ_KEYS_SECRET")? })
    }
}

/// Read the keys into `live`, then keep them current in the background.
pub async fn follow(config: Config, live: LiveKeys) -> Result<()> {
    let postgres = config.postgres.clone();
    let mut source = Source { config, live, complained: HashSet::new(), known: None };
    let connection = follow::connect(&postgres, &mut source).await.context("reading keys from ALLEZ_KEYS_DATABASE_URL")?;
    // Only at startup: later, no usable key can simply mean they were revoked.
    if source.live.is_empty() && !source.complained.is_empty() {
        bail!("none of the keys in ALLEZ_KEYS_DATABASE_URL can be used: is ALLEZ_KEYS_SECRET the console's?");
    }
    follow::keep(postgres, source, connection);
    Ok(())
}

struct Source {
    config: Config,
    live: LiveKeys,
    /// Keys already reported unusable: said once, not every 30 s.
    complained: HashSet<String>,
    /// The key ids last read: only a change is worth a log line.
    known: Option<HashSet<String>>,
}

impl Followed for Source {
    const CHANNEL: &'static str = "allez_keys";
    const WHAT: &'static str = "keys";

    async fn read(&mut self, client: &Client) -> Result<()> {
        let rows = timeout(PATIENCE, client.query("SELECT kid, project, secret FROM allez_keys", &[])).await.context("no answer")??;
        let mut keys = Vec::with_capacity(rows.len());
        for row in &rows {
            let (kid, project, stored): (String, String, String) = (row.try_get(0)?, row.try_get(1)?, row.try_get(2)?);
            match self.usable(&kid, &project, &stored) {
                Ok(key) => keys.push((kid, key)),
                Err(error) => {
                    // One bad row mustn't take everyone's keys down.
                    if self.complained.insert(kid.clone()) {
                        tracing::warn!(kid, project, %error, "keys database: key skipped");
                    }
                }
            }
        }
        let kids = Some(keys.iter().map(|(kid, _)| kid.clone()).collect());
        if kids != self.known {
            tracing::info!(keys = keys.len(), "keys database: keys changed");
            self.known = kids;
        }
        self.live.replace(keys);
        Ok(())
    }
}

impl Source {
    fn usable(&self, kid: &str, project: &str, stored: &str) -> Result<Hs256> {
        // The env secret's project: a console can't issue keys for it.
        if project == ProjectId::DEFAULT {
            bail!("the default project's key comes from ALLEZ_TOKEN_SECRET");
        }
        let secret = self.config.secrets.open(stored, kid, project)?;
        Ok(Hs256::key(ProjectId::new(project), Some(kid.to_owned()), secret.as_bytes())?)
    }
}

#[cfg(test)]
#[path = "keys_db_tests.rs"]
mod tests;
