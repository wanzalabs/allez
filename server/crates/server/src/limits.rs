//! What each project may use at once, from a console
//! (`ALLEZ_LIMITS_DATABASE_URL`). The contract, for any
//! console:
//! - **a view `allez_limits (project, quota, max_participants, max_rooms,
//!   max_egress)`**: projects with the same `quota` share its totals, and a
//!   null is no limit;
//! - **`NOTIFY allez_limits`** whenever it changes;
//! - **a function `allez_record_limits(records jsonb)`** that takes an
//!   array of [`Record`]s, and may get one twice.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use allez_domain::ProjectId;
use allez_engine::limits::{Limit, Limits, ProjectQuotas, Quota, Usage};
use serde::Serialize;
use tokio::time::{interval, timeout, MissedTickBehavior};
use tokio_postgres::Client;

use crate::follow::{self, Followed};
use crate::pg::{self, PATIENCE};

/// How often use is reported.
pub const REPORT_EVERY: Duration = Duration::from_secs(10);
const HOUR_MS: u64 = 3_600_000;
/// Hours a report waits for a database that's away.
const KEEP_HOURS: u64 = 24;

type Quotas = Arc<RwLock<HashMap<String, Quota>>>;

/// Every project's quota, as it is now.
#[derive(Debug)]
struct Current(Quotas);

impl ProjectQuotas for Current {
    fn quota(&self, project: &ProjectId) -> Option<Quota> {
        self.0.read().unwrap_or_else(PoisonError::into_inner).get(project.as_str()).cloned()
    }
}

/// Read them, keep them current, and report what's in use.
pub async fn start(postgres: tokio_postgres::Config, report_every: Duration) -> Result<Limits> {
    let quotas = Quotas::default();
    let mut source = Source { quotas: quotas.clone() };
    let connection = follow::connect(&postgres, &mut source).await.context("reading limits from ALLEZ_LIMITS_DATABASE_URL")?;
    follow::keep(postgres.clone(), source, connection);
    let limits = Limits::new(Arc::new(Current(quotas)));
    tokio::spawn(report(postgres, limits.clone(), report_every));
    Ok(limits)
}

struct Source {
    quotas: Quotas,
}

impl Followed for Source {
    const CHANNEL: &'static str = "allez_limits";
    const WHAT: &'static str = "limits";

    async fn read(&mut self, client: &Client) -> Result<()> {
        let rows = timeout(PATIENCE, client.query("SELECT project, quota, max_participants::bigint, max_rooms::bigint, max_egress::bigint FROM allez_limits", &[])).await.context("no answer")??;
        let mut now = HashMap::with_capacity(rows.len());
        for row in rows {
            let project: String = row.try_get(0)?;
            // The operator's own has none.
            if project == ProjectId::DEFAULT {
                continue;
            }
            // Below zero is as strict as it gets.
            let most = |i: usize| -> Result<Option<usize>> { Ok(row.try_get::<_, Option<i64>>(i)?.map(|n| usize::try_from(n.max(0)).unwrap_or(usize::MAX))) };
            now.insert(project, Quota { id: row.try_get(1)?, participants: most(2)?, rooms: most(3)?, egress: most(4)? });
        }
        let mut quotas = self.quotas.write().unwrap_or_else(PoisonError::into_inner);
        if *quotas != now {
            tracing::info!(projects = now.len(), "limits changed");
            *quotas = now;
        }
        Ok(())
    }
}

/// How much of one limit was used in an hour, so far.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Record {
    /// This run of the server.
    server: String,
    quota: String,
    limit: &'static str,
    /// The hour's start (server ms).
    hour_ms: u64,
    now: usize,
    peak: usize,
    refused: u64,
}

/// What hasn't been reported, or may change yet.
#[derive(Debug, Default)]
struct Hours {
    server: String,
    by: BTreeMap<(u64, String, Limit), Usage>,
}

impl Hours {
    fn add(&mut self, now_ms: u64, read: Vec<(String, Limit, Usage)>) {
        let hour = now_ms - now_ms % HOUR_MS;
        // An hour that's over keeps its peak; what's in use now is the new one's.
        for ((of, _, _), usage) in &mut self.by {
            if *of < hour {
                usage.now = 0;
            }
        }
        for (quota, limit, usage) in read {
            let so_far = self.by.entry((hour, quota, limit)).or_default();
            *so_far = Usage { now: usage.now, peak: so_far.peak.max(usage.peak), refused: so_far.refused + usage.refused };
        }
        self.by.retain(|(of, _, _), _| of + KEEP_HOURS * HOUR_MS > now_ms);
    }

    fn records(&self) -> Vec<Record> {
        self.by.iter().map(|((hour_ms, quota, limit), u)| Record { server: self.server.clone(), quota: quota.clone(), limit: limit.name(), hour_ms: *hour_ms, now: u.now, peak: u.peak, refused: u.refused }).collect()
    }

    /// They were taken: only this hour's can still change.
    fn sent(&mut self, now_ms: u64) {
        let hour = now_ms - now_ms % HOUR_MS;
        self.by.retain(|(of, _, _), _| *of >= hour);
    }
}

async fn report(postgres: tokio_postgres::Config, limits: Limits, every: Duration) {
    let mut hours = Hours { server: format!("sv_{}", uuid::Uuid::new_v4().simple()), ..Hours::default() };
    let mut client: Option<Client> = None;
    let mut failing = false;
    let mut tick = interval(every);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        let now_ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
        hours.add(now_ms, limits.read());
        let records = hours.records();
        if records.is_empty() {
            continue;
        }
        match send(&postgres, &mut client, &records).await {
            Ok(()) => {
                hours.sent(now_ms);
                failing = false;
            }
            Err(error) => {
                client = None;
                if !std::mem::replace(&mut failing, true) {
                    tracing::warn!(error = format!("{error:#}"), "limits: use not reported; trying again");
                }
            }
        }
    }
}

async fn send(postgres: &tokio_postgres::Config, client: &mut Option<Client>, records: &[Record]) -> Result<()> {
    if client.as_ref().is_none_or(Client::is_closed) {
        let (connected, connection) = timeout(PATIENCE, postgres.connect(pg::tls()?)).await.context("no answer")??;
        tokio::spawn(connection);
        *client = Some(connected);
    }
    let Some(client) = client else { return Ok(()) };
    timeout(PATIENCE, client.execute("SELECT allez_record_limits($1::text::jsonb)", &[&serde_json::to_string(records)?])).await.context("no answer")??;
    Ok(())
}

#[cfg(test)]
#[path = "limits_tests.rs"]
mod tests;
