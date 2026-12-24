//! Webhooks through a console's Postgres. The queue is there,
//! not here: whichever server is running delivers what's due, so a server
//! that dies takes nothing with it, and the console can resend, test, turn
//! off an endpoint or change its secret at any moment. The contract, for any
//! console, is three functions and a notification:
//! - **`allez_record_webhooks(events jsonb)`** takes `Event`s and queues
//!   each for its project's endpoints, ignoring an `id` it already has;
//! - **`allez_take_webhooks(most integer)`** hands out up to that many
//!   deliveries that are due, as `(delivery bigint, attempt integer, event,
//!   project, endpoint, url text, secrets text[], body text)`. They're this
//!   server's for a minute; without an attempt recorded by then, they're
//!   due again. Secrets are sealed with `<project>/<endpoint>`, and there
//!   are two while one replaces the other;
//! - **`allez_record_webhook_attempts(attempts jsonb)`** takes `Attempt`s
//!   and decides what's next: done, again later, or given up;
//! - **`NOTIFY allez_webhooks`** when something new is due.
//!
//! Delivery is at least once, as ever: receivers go by `Allez-Event-Id`.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use futures_util::{stream, StreamExt};
use allez_auth::SecretsKey;
use allez_domain::ProjectId;
use allez_engine::events::EventSink;
use allez_protocol as wire;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, Notify, OwnedSemaphorePermit, Semaphore};
use tokio::time::{sleep, timeout};
use tokio_postgres::{AsyncMessage, Client};

use crate::outbound::{Failure, Outbound};
use crate::outbox::{self, Destination, Outbox};
use crate::pg::{self, PATIENCE};
use crate::webhooks::signature;

/// Requests in flight at once. The console keeps one endpoint from taking
/// them all.
const IN_FLIGHT: usize = 64;
/// How often to look for retries that have come due.
const LOOK: Duration = Duration::from_secs(2);
/// The longest pause between tries to reconnect.
const MAX_PAUSE: Duration = Duration::from_secs(30);

/// An event for a project's endpoints.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub id: String,
    pub project: String,
    /// A webhook type.
    pub r#type: String,
    pub created_ms: u64,
    /// The request's body: these very bytes are what's signed.
    pub body: String,
}

/// One request, and how it went.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attempt {
    pub id: String,
    pub delivery: i64,
    /// Which one, as `allez_take_webhooks` counted it.
    pub attempt: i32,
    pub at_ms: u64,
    pub duration_ms: u64,
    /// The answer's; none if there wasn't one.
    pub status: Option<u16>,
    /// Why there wasn't.
    pub error: Option<Failure>,
    /// The start of the answer's body.
    pub response: String,
}

/// Where the queue is, and what's needed to work on it.
#[derive(Debug)]
pub struct Config {
    pub database: tokio_postgres::Config,
    /// Opens the endpoints' secrets.
    pub secrets: SecretsKey,
    pub outbound: Outbound,
}

/// The events' way in.
#[derive(Debug)]
pub struct WebhookDb(Outbox<Event>);

/// Start sending events in, and delivering what's due. Both wait on disk
/// under `spool` while the database is away.
pub fn start(config: Config, spool: &Path) -> Result<WebhookDb> {
    let to = |function, what, dir| Destination { database: config.database.clone(), function, spool: spool.join(dir), what };
    let events = outbox::start(to("allez_record_webhooks", "webhook events", "events"))?;
    let attempts = outbox::start(to("allez_record_webhook_attempts", "webhook attempts", "attempts"))?;
    let worker = Worker { config: Arc::new(config), attempts: Arc::new(attempts), slots: Arc::new(Semaphore::new(IN_FLIGHT)), freed: Arc::new(Notify::new()) };
    tokio::spawn(worker.run());
    Ok(WebhookDb(events))
}

impl EventSink for WebhookDb {
    fn send(&self, project: &ProjectId, _session: &str, event: wire::WebhookEvent) {
        // The env's project isn't a console's.
        if *project == ProjectId::default_project() {
            return;
        }
        let kind = serde_json::to_value(event.r#type).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
        match serde_json::to_string(&event) {
            Ok(body) => self.0.send(Event { id: event.id, project: project.to_string(), r#type: kind, created_ms: u64::try_from(event.created_at).unwrap_or_default(), body }),
            Err(error) => tracing::warn!(%error, "webhook: event not serializable"),
        }
    }
}

struct Delivery {
    id: i64,
    attempt: i32,
    event: String,
    project: String,
    endpoint: String,
    url: String,
    secrets: Vec<String>,
    body: String,
}

struct Worker {
    config: Arc<Config>,
    attempts: Arc<Outbox<Attempt>>,
    slots: Arc<Semaphore>,
    /// A request finished: there's room, and maybe more to do.
    freed: Arc<Notify>,
}

impl Worker {
    async fn run(self) {
        let mut pause = Duration::from_secs(1);
        loop {
            let started = Instant::now();
            let error = match self.connect().await {
                Ok((client, mut changed)) => {
                    tracing::info!("webhooks database: connected");
                    self.deliver_all(&client, &mut changed).await
                }
                Err(e) => e,
            };
            // It worked for a while: this is a new problem.
            if started.elapsed() > MAX_PAUSE {
                pause = Duration::from_secs(1);
            }
            tracing::warn!(error = format!("{error:#}"), "webhooks database: away; deliveries wait there");
            sleep(pause).await;
            pause = (pause * 2).min(MAX_PAUSE);
        }
    }

    async fn connect(&self) -> Result<(Client, mpsc::Receiver<()>)> {
        let (client, mut connection) = timeout(PATIENCE, self.config.database.connect(pg::tls()?)).await.context("no answer")??;
        let (tell, changed) = mpsc::channel(1);
        tokio::spawn(async move {
            let mut messages = stream::poll_fn(move |cx| connection.poll_message(cx));
            while let Some(Ok(message)) = messages.next().await {
                if matches!(message, AsyncMessage::Notification(_)) {
                    let _ = tell.try_send(());
                }
            }
        });
        timeout(PATIENCE, client.batch_execute("LISTEN allez_webhooks")).await.context("no answer")??;
        Ok((client, changed))
    }

    /// Until the connection fails.
    async fn deliver_all(&self, client: &Client, changed: &mut mpsc::Receiver<()>) -> anyhow::Error {
        loop {
            match self.take(client).await {
                Ok(()) => {}
                Err(e) => return e,
            }
            tokio::select! {
                changed = changed.recv() => if changed.is_none() {
                    return anyhow::anyhow!("connection closed");
                },
                () = self.freed.notified() => {}
                () = sleep(LOOK) => {}
            }
        }
    }

    /// Take as many as there's room for, and send them on their way.
    async fn take(&self, client: &Client) -> Result<()> {
        let room = i32::try_from(self.slots.available_permits()).unwrap_or(i32::MAX);
        if room == 0 {
            return Ok(());
        }
        let rows = timeout(PATIENCE, client.query("SELECT delivery, attempt, event, project, endpoint, url, secrets, body FROM allez_take_webhooks($1)", &[&room])).await.context("no answer")??;
        for r in &rows {
            let delivery = Delivery { id: r.try_get(0)?, attempt: r.try_get(1)?, event: r.try_get(2)?, project: r.try_get(3)?, endpoint: r.try_get(4)?, url: r.try_get(5)?, secrets: r.try_get(6)?, body: r.try_get(7)? };
            // Only this loop takes slots, so there are at least as many as before.
            let slot = self.slots.clone().acquire_owned().await?;
            tokio::spawn(deliver(self.config.clone(), self.attempts.clone(), delivery, slot, self.freed.clone()));
        }
        Ok(())
    }
}

/// One request, and its record.
async fn deliver(config: Arc<Config>, attempts: Arc<Outbox<Attempt>>, d: Delivery, slot: OwnedSemaphorePermit, freed: Arc<Notify>) {
    let secrets: Vec<String> = d.secrets.iter().filter_map(|s| config.secrets.open(s, &d.endpoint, &d.project).ok()).collect();
    if secrets.is_empty() || secrets.len() < d.secrets.len() {
        // Ours to put right, not the customer's: unsigned or half signed
        // would only be refused. It's due again when its minute is up.
        tracing::error!(endpoint = %d.endpoint, project = %d.project, "webhook: its secret doesn't open; is ALLEZ_KEYS_SECRET the console's?");
        // Keep the slot a while, so this can't go round and round.
        sleep(LOOK).await;
        return;
    }
    let (at_ms, started) = (now_ms(), Instant::now());
    let keys: Vec<&[u8]> = secrets.iter().map(String::as_bytes).collect();
    let headers = [("Allez-Event-Id", d.event.clone()), ("Allez-Signature", signature(&keys, at_ms / 1000, d.body.as_bytes()))];
    let outcome = config.outbound.post(&d.url, &headers, d.body).await;
    let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let (status, error, response) = match outcome {
        Ok(answer) => (Some(answer.status), None, answer.body),
        Err(failure) => (None, Some(failure), String::new()),
    };
    // Ids only: the address and the answer are the customer's.
    tracing::debug!(event = %d.event, endpoint = %d.endpoint, attempt = d.attempt, status, ?error, duration_ms, "webhook sent");
    attempts.send(Attempt { id: format!("wa_{}", uuid::Uuid::new_v4().simple()), delivery: d.id, attempt: d.attempt, at_ms, duration_ms, status, error, response });
    drop(slot);
    freed.notify_one();
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

#[cfg(test)]
#[path = "webhook_db_tests.rs"]
mod tests;
