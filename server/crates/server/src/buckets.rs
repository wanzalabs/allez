//! Which bucket a project's recordings go to: always its own. A console's
//! projects each connect one there, and can't record without; nobody else's
//! ever holds their files. The operator's own project (`default`: the API
//! secret's, and the only one without a console) has the operator's
//! (`ALLEZ_STORAGE_URL`). The contract, for any console
//! (`ALLEZ_BUCKETS_DATABASE_URL`):
//! - **a view `allez_buckets (id, project, url, region, prefix, key_id,
//!   secret, in_use)`**, each secret sealed as API keys' are, bound to the
//!   row's id. A project has at most one `in_use`; the others are where its
//!   earlier recordings are;
//! - **`NOTIFY allez_buckets`** whenever it changes.
//!
//! Customers choose these addresses, so requests go through `outbound`.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

use anyhow::{Context, Result};
use allez_auth::SecretsKey;
use allez_domain::ProjectId;
use tokio::time::timeout;
use tokio_postgres::Client;

use crate::follow::{self, Followed};
use crate::outbound;
use crate::pg::PATIENCE;
use crate::s3::{self, Bucket};

/// A bucket, and where in it.
#[derive(Debug, Clone)]
pub struct Place {
    /// A console's name for it; `None` is the operator's.
    pub id: Option<String>,
    /// Before every key: empty, or ends with a slash.
    prefix: String,
    /// Or why it can't be used.
    bucket: Result<Bucket, String>,
    in_use: bool,
}

impl Place {
    fn own(bucket: Bucket) -> Self {
        Self { id: None, prefix: String::new(), bucket: Ok(bucket), in_use: true }
    }

    /// Where a recording's file is in the bucket.
    pub fn key(&self, project: &str, egress_id: &str, name: &str) -> String {
        format!("{}{project}/{egress_id}/{name}", self.prefix)
    }

    pub fn bucket(&self) -> Result<&Bucket> {
        self.bucket.as_ref().map_err(|why| anyhow::anyhow!("{why}"))
    }
}

/// Every bucket the server knows, as they are now.
#[derive(Debug, Clone, Default)]
pub struct Buckets {
    /// The operator's.
    own: Option<Bucket>,
    /// A console's, by project. `None`: there's no console.
    projects: Option<Arc<RwLock<HashMap<String, Vec<Place>>>>>,
    changes: Arc<AtomicU64>,
}

impl Buckets {
    pub fn new(own: Option<Bucket>) -> Self {
        Self { own, ..Self::default() }
    }

    /// Whether anything can be stored at all.
    pub fn any(&self) -> bool {
        self.own.is_some() || self.projects.is_some()
    }

    /// Where a project's next recording goes, if it can go anywhere.
    pub fn of(&self, project: &str) -> Option<Place> {
        self.all(project).into_iter().find(|p| p.in_use)
    }

    /// A console's project that has no bucket (now). Without a console, or
    /// for the operator's own, files may stay on this server instead.
    pub fn missing(&self, project: &str) -> bool {
        self.consoles(project) && self.of(project).is_none()
    }

    /// Whether its recordings go to a bucket, now or once it has one.
    pub fn stores(&self, project: &str) -> bool {
        self.consoles(project) || self.own.is_some()
    }

    fn consoles(&self, project: &str) -> bool {
        self.projects.is_some() && project != ProjectId::DEFAULT
    }

    /// Everywhere its recordings may be, the likeliest first.
    pub fn all(&self, project: &str) -> Vec<Place> {
        if !self.consoles(project) {
            return self.own.clone().map(Place::own).into_iter().collect();
        }
        let mut all = self.theirs(project);
        all.sort_by_key(|p| !p.in_use);
        all
    }

    /// Goes up with every change.
    pub fn changes(&self) -> u64 {
        self.changes.load(Ordering::Relaxed)
    }

    fn theirs(&self, project: &str) -> Vec<Place> {
        self.projects.as_ref().and_then(|all| all.read().unwrap_or_else(std::sync::PoisonError::into_inner).get(project).cloned()).unwrap_or_default()
    }

    /// Follow a console's too. `private`: development, where any address goes.
    pub async fn follow(&mut self, postgres: tokio_postgres::Config, secrets: SecretsKey, private: bool) -> Result<()> {
        let projects = Arc::<RwLock<_>>::default();
        self.projects = Some(Arc::clone(&projects));
        let http = s3::client(outbound::client(private).user_agent("allez-storage/0"))?;
        let mut source = Source { projects, changes: Arc::clone(&self.changes), secrets, http, private, complained: HashSet::new(), known: vec![] };
        let connection = follow::connect(&postgres, &mut source).await.context("reading buckets from ALLEZ_BUCKETS_DATABASE_URL")?;
        follow::keep(postgres, source, connection);
        Ok(())
    }
}

/// A row of the view.
#[derive(Clone, PartialEq)]
struct Row {
    id: String,
    project: String,
    url: String,
    region: String,
    prefix: String,
    key_id: String,
    secret: String,
    in_use: bool,
}

struct Source {
    projects: Arc<RwLock<HashMap<String, Vec<Place>>>>,
    changes: Arc<AtomicU64>,
    secrets: SecretsKey,
    http: reqwest::Client,
    private: bool,
    /// Rows already reported unusable: said once, not every 30 s.
    complained: HashSet<String>,
    known: Vec<Row>,
}

impl Followed for Source {
    const CHANNEL: &'static str = "allez_buckets";
    const WHAT: &'static str = "buckets";

    async fn read(&mut self, client: &Client) -> Result<()> {
        let rows = timeout(PATIENCE, client.query("SELECT id, project, url, region, prefix, key_id, secret, in_use FROM allez_buckets ORDER BY id", &[])).await.context("no answer")??;
        let mut now = Vec::with_capacity(rows.len());
        for r in &rows {
            now.push(Row { id: r.try_get(0)?, project: r.try_get(1)?, url: r.try_get(2)?, region: r.try_get(3)?, prefix: r.try_get(4)?, key_id: r.try_get(5)?, secret: r.try_get(6)?, in_use: r.try_get(7)? });
        }
        if now == self.known {
            return Ok(());
        }
        let mut all: HashMap<String, Vec<Place>> = HashMap::new();
        for row in &now {
            let bucket = self.open(row).map_err(|e| format!("{e:#}"));
            if let Err(error) = &bucket {
                if self.complained.insert(row.id.clone()) {
                    tracing::warn!(bucket = row.id, project = row.project, error, "a project's bucket can't be used");
                }
            } else {
                self.complained.remove(&row.id);
            }
            all.entry(row.project.clone()).or_default().push(Place { id: Some(row.id.clone()), prefix: row.prefix.clone(), bucket, in_use: row.in_use });
        }
        tracing::info!(buckets = now.len(), "projects' own buckets changed");
        *self.projects.write().unwrap_or_else(std::sync::PoisonError::into_inner) = all;
        self.known = now;
        self.changes.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

impl Source {
    fn open(&self, row: &Row) -> Result<Bucket> {
        let secret = self.secrets.open(&row.secret, &row.id, &row.project)?;
        outbound::allowed(&row.url, self.private).map_err(s3::Trouble::NotReached)?;
        Bucket::with(self.http.clone(), &row.url, &row.region, &row.key_id, &secret)
    }
}

#[cfg(test)]
#[path = "buckets_tests.rs"]
mod tests;
