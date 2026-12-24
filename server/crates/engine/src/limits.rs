//! What a customer may use at once: people, rooms and egress,
//! over every project that shares a quota. A [`Permit`] is one of them in
//! use; dropping it gives it back.

use std::collections::HashMap;
use std::fmt::Debug;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use allez_domain::ProjectId;

use crate::error::EngineError;

/// What is limited.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Limit {
    /// People in rooms, those within their resume grace too.
    Participants,
    /// Live rooms.
    Rooms,
    /// Recordings and restreams running.
    Egress,
}

impl Limit {
    /// Its name on the wire.
    pub fn name(self) -> &'static str {
        match self {
            Self::Participants => "participants",
            Self::Rooms => "rooms",
            Self::Egress => "egress",
        }
    }
}

/// A quota, as it is now. `None` is no limit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quota {
    /// Projects with the same one share its totals.
    pub id: String,
    /// Most people at once.
    pub participants: Option<usize>,
    /// Most live rooms.
    pub rooms: Option<usize>,
    /// Most recordings and restreams at once.
    pub egress: Option<usize>,
}

impl Quota {
    fn most(&self, limit: Limit) -> Option<usize> {
        match limit {
            Limit::Participants => self.participants,
            Limit::Rooms => self.rooms,
            Limit::Egress => self.egress,
        }
    }
}

/// Which quota each project has. They may change while the server runs.
pub trait ProjectQuotas: Send + Sync + Debug + 'static {
    /// `project`'s; `None`: it has no limits.
    fn quota(&self, project: &ProjectId) -> Option<Quota>;
}

/// How much of a quota's limit is in use.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Usage {
    /// Now.
    pub now: usize,
    /// The most since the last [`Limits::read`].
    pub peak: usize,
    /// How many were refused since then.
    pub refused: u64,
}

type Key = (String, Limit);

/// Every quota's use. Its lock is never held across an await.
#[derive(Debug, Clone, Default)]
pub struct Limits {
    quotas: Option<Arc<dyn ProjectQuotas>>,
    used: Arc<Mutex<HashMap<Key, Usage>>>,
}

/// One in use, until dropped.
#[derive(Debug)]
pub(crate) struct Permit {
    used: Arc<Mutex<HashMap<Key, Usage>>>,
    /// `None`: nobody counts it.
    key: Option<Key>,
}

impl Permit {
    /// It came to something: it counts for the peak.
    pub(crate) fn used(self) -> Self {
        if let Some(key) = &self.key {
            if let Some(usage) = lock(&self.used).get_mut(key) {
                usage.peak = usage.peak.max(usage.now);
            }
        }
        self
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        let Some(key) = &self.key else { return };
        if let Some(usage) = lock(&self.used).get_mut(key) {
            usage.now = usage.now.saturating_sub(1);
        }
    }
}

impl Limits {
    /// Limits from `quotas`.
    pub fn new(quotas: Arc<dyn ProjectQuotas>) -> Self {
        Self { quotas: Some(quotas), used: Arc::default() }
    }

    /// One more for `project`, or `QuotaExceeded`. It holds the place;
    /// [`Permit::used`] once it's taken for good.
    pub(crate) fn take(&self, project: &ProjectId, limit: Limit) -> Result<Permit, EngineError> {
        let quota = self.quotas.as_ref().and_then(|q| q.quota(project));
        let Some(quota) = quota else { return Ok(Permit { used: self.used.clone(), key: None }) };
        let key = (quota.id.clone(), limit);
        let mut used = lock(&self.used);
        let usage = used.entry(key.clone()).or_default();
        if let Some(most) = quota.most(limit).filter(|most| usage.now >= *most) {
            usage.refused += 1;
            drop(used);
            tracing::info!(%project, quota = quota.id, limit = limit.name(), most, "limit reached; refused");
            return Err(EngineError::QuotaExceeded { limit, most });
        }
        usage.now += 1;
        drop(used);
        Ok(Permit { used: self.used.clone(), key: Some(key) })
    }

    /// Every quota's use since the last call; peaks start again from now.
    pub fn read(&self) -> Vec<(String, Limit, Usage)> {
        let mut used = lock(&self.used);
        let read = used.iter().map(|((quota, limit), usage)| (quota.clone(), *limit, usage.clone())).collect();
        used.retain(|_, usage| usage.now > 0);
        for usage in used.values_mut() {
            *usage = Usage { now: usage.now, peak: usage.now, refused: 0 };
        }
        read
    }
}

fn lock(used: &Mutex<HashMap<Key, Usage>>) -> MutexGuard<'_, HashMap<Key, Usage>> {
    used.lock().unwrap_or_else(PoisonError::into_inner)
}
