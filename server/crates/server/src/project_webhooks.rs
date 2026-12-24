//! Webhooks per project: each project's events go to its own
//! endpoint, signed with its own secret, spooled apart. The default
//! project uses `ALLEZ_WEBHOOK_*`; other projects come from the
//! `projects` part of `ALLEZ_KEYS_FILE`:
//! `{"keys": [...], "projects": [{"id", "webhook_url", "webhook_secret"}]}`.
//!
//! A project without an endpoint gets no webhooks: its events never go to
//! another project's endpoint.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use allez_domain::ProjectId;
use allez_engine::events::EventSink;
use allez_protocol as wire;
use serde::Deserialize;

use crate::webhooks::{self, WebhookConfig, Webhooks};

/// Routes each event to its project's delivery queue.
#[derive(Debug, Default)]
pub struct ProjectWebhooks {
    by_project: HashMap<ProjectId, Arc<Webhooks>>,
}

impl EventSink for ProjectWebhooks {
    fn send(&self, project: &ProjectId, _session: &str, event: wire::WebhookEvent) {
        if let Some(hooks) = self.by_project.get(project) {
            hooks.queue(event);
        }
    }
}

impl ProjectWebhooks {
    /// Projects with an endpoint.
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_project.len()
    }

    /// Whether no project has one.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_project.is_empty()
    }
}

#[derive(Deserialize)]
struct File {
    #[serde(default)]
    projects: Vec<ProjectSettings>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectSettings {
    id: String,
    webhook_url: Option<String>,
    webhook_secret: Option<String>,
}

/// One project's endpoint, spooled under `spool_root/<project>`.
fn config(url: &str, secret: &str, spool: std::path::PathBuf, what: &str) -> Result<WebhookConfig> {
    let url = reqwest::Url::parse(url).with_context(|| format!("{what}: webhook_url"))?;
    if !matches!(url.scheme(), "http" | "https") {
        bail!("{what}: webhook_url must be http(s)");
    }
    if secret.len() < 32 {
        bail!("{what}: webhook_secret must be at least 32 bytes");
    }
    Ok(WebhookConfig { url, secret: secret.as_bytes().to_vec(), spool, first_wait: Duration::from_secs(1) })
}

/// Start delivery for the default project (`default`, from the env) and
/// every project in `keys_file` (its JSON) with an endpoint. Spools live
/// under `spool_root/<project>`, except the default's, which stays where
/// `ALLEZ_WEBHOOK_DIR` put it.
pub fn start(default: Option<WebhookConfig>, keys_file: Option<&str>, spool_root: &Path) -> Result<ProjectWebhooks> {
    let mut by_project = HashMap::new();
    if let Some(config) = default {
        by_project.insert(ProjectId::default_project(), webhooks::start(config)?);
    }
    // A plain list of keys has no project settings.
    let projects = match keys_file.map(serde_json::from_str::<serde_json::Value>).transpose().context("ALLEZ_KEYS_FILE")? {
        Some(v @ serde_json::Value::Object(_)) => serde_json::from_value::<File>(v).context("ALLEZ_KEYS_FILE projects")?.projects,
        _ => Vec::new(),
    };
    for p in projects {
        let what = format!("project {}", p.id);
        match (p.webhook_url, p.webhook_secret) {
            (Some(url), Some(secret)) => {
                if p.id == ProjectId::DEFAULT {
                    bail!("{what}: the default project's webhook comes from ALLEZ_WEBHOOK_URL");
                }
                let hooks = webhooks::start(config(&url, &secret, spool_root.join(&p.id), &what)?)?;
                by_project.insert(ProjectId::new(p.id), hooks);
            }
            (None, None) => {}
            _ => bail!("{what}: webhook_url and webhook_secret go together"),
        }
    }
    Ok(ProjectWebhooks { by_project })
}
