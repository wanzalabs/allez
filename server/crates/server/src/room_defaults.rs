//! Projects' own room defaults, from a console
//! (`ALLEZ_ROOM_DEFAULTS_DATABASE_URL`). The contract, for
//! any console:
//! - **a view `allez_room_defaults (project, policy)`**, `policy` the
//!   JSON of a `RoomPolicy`, with the same rules as `POST /v0/rooms`. It's
//!   laid over the server's own default;
//! - **`NOTIFY allez_room_defaults`** whenever it changes.
//!
//! A room keeps the policy it started with.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use anyhow::{bail, Context, Result};
use allez_domain::{Policy, ProjectId};
use allez_engine::ProjectPolicies;
use tokio::time::timeout;
use tokio_postgres::Client;

use crate::follow::{self, Followed};
use crate::pg::PATIENCE;
use crate::policy_file::room_policy;

type Policies = Arc<RwLock<HashMap<String, Policy>>>;

/// Every project's own, as they are now.
#[derive(Debug)]
pub struct RoomDefaults(Policies);

impl ProjectPolicies for RoomDefaults {
    fn policy(&self, project: &ProjectId) -> Option<Policy> {
        self.0.read().unwrap_or_else(std::sync::PoisonError::into_inner).get(project.as_str()).cloned()
    }
}

/// Read them, and keep them current; `server` is the default they're laid over.
pub async fn follow(postgres: tokio_postgres::Config, server: Policy) -> Result<RoomDefaults> {
    let policies = Policies::default();
    let mut source = Source { policies: policies.clone(), server, known: Vec::new() };
    let connection = follow::connect(&postgres, &mut source).await.context("reading room defaults from ALLEZ_ROOM_DEFAULTS_DATABASE_URL")?;
    follow::keep(postgres, source, connection);
    Ok(RoomDefaults(policies))
}

struct Source {
    policies: Policies,
    server: Policy,
    known: Vec<(String, String)>,
}

impl Followed for Source {
    const CHANNEL: &'static str = "allez_room_defaults";
    const WHAT: &'static str = "room defaults";

    async fn read(&mut self, client: &Client) -> Result<()> {
        let rows = timeout(PATIENCE, client.query("SELECT project, policy::text FROM allez_room_defaults ORDER BY project", &[])).await.context("no answer")??;
        let now: Vec<(String, String)> = rows.iter().map(|r| Ok((r.try_get(0)?, r.try_get(1)?))).collect::<Result<_>>()?;
        if now == self.known {
            return Ok(());
        }
        let before = self.policies.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let mut all = HashMap::with_capacity(now.len());
        for (project, json) in &now {
            // The operator's own has the server's.
            if project == ProjectId::DEFAULT {
                continue;
            }
            match parse(json, &self.server) {
                Ok(policy) => {
                    all.insert(project.clone(), policy);
                }
                // What it had is likelier right than the server's: a limit
                // must not vanish.
                Err(error) => {
                    if !self.known.iter().any(|(p, j)| p == project && j == json) {
                        tracing::warn!(project, error = format!("{error:#}"), "a project's room defaults can't be used; keeping its last");
                    }
                    if let Some(last) = before.get(project) {
                        all.insert(project.clone(), last.clone());
                    }
                }
            }
        }
        tracing::info!(projects = all.len(), "room defaults changed");
        *self.policies.write().unwrap_or_else(std::sync::PoisonError::into_inner) = all;
        self.known = now;
        Ok(())
    }
}

fn parse(json: &str, server: &Policy) -> Result<Policy> {
    let policy = crate::policy_file::parse(json)?;
    if policy.auto_create.is_some() {
        bail!("auto_create is the server's setting");
    }
    room_policy(&policy, server)
}

#[cfg(test)]
#[path = "room_defaults_tests.rs"]
mod tests;
