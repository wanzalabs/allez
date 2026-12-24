//! Session history to a console's Postgres: what happens in
//! each run of a room, as it happens. The contract, for any console: a
//! function `allez_record_events(events jsonb)` that takes an array of
//! `SessionEvent`s, in any order, and ignores an `id` it already has.
//!
//! While a session runs, a `room.alive` goes out every `alive_every`: a
//! server that dies can't say its rooms ended, but they stop being alive.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use allez_domain::ProjectId;
use allez_engine::events::{EventSink, QualitySample, QualitySink};
use allez_protocol as wire;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::outbox::{self, Destination, Outbox};

/// How often a running session says so.
pub const ALIVE_EVERY: Duration = Duration::from_secs(60);

/// One thing that happened in a session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionEvent {
    pub id: String,
    pub project: String,
    /// This run of the room.
    pub session: String,
    pub room: String,
    /// When the session started (server ms): on every event, so that any
    /// one of them is enough to know the session.
    pub started_ms: u64,
    /// A webhook type, `room.alive` or `connection.quality`.
    pub r#type: String,
    pub at_ms: u64,
    /// As in the webhook, less what's above.
    pub data: Value,
}

#[derive(Debug, Clone)]
struct Running {
    project: String,
    room: String,
    started_ms: u64,
}

#[derive(Debug)]
struct Shared {
    out: Outbox<SessionEvent>,
    running: Mutex<HashMap<String, Running>>,
}

impl Shared {
    fn running(&self) -> std::sync::MutexGuard<'_, HashMap<String, Running>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn send(&self, id: String, session: &str, of: Running, r#type: String, at_ms: u64, data: Value) {
        self.out.send(SessionEvent { id, project: of.project, session: session.to_owned(), room: of.room, started_ms: of.started_ms, r#type, at_ms, data });
    }
}

/// The history's sink.
#[derive(Debug)]
pub struct SessionDb(Arc<Shared>);

/// Start sending: what an earlier run left in `spool` first.
pub fn start(database: tokio_postgres::Config, spool: PathBuf, alive_every: Duration) -> Result<SessionDb> {
    let out = outbox::start(Destination { database, function: "allez_record_events", spool, what: "sessions" })?;
    let shared = Arc::new(Shared { out, running: Mutex::default() });
    let weak = Arc::downgrade(&shared);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(alive_every).await;
            let Some(shared) = weak.upgrade() else { return };
            let running = shared.running().clone();
            for (session, of) in running {
                shared.send(new_id(), &session, of, "room.alive".into(), now_ms(), Value::Null);
            }
        }
    });
    Ok(SessionDb(shared))
}

impl EventSink for SessionDb {
    fn send(&self, project: &ProjectId, session: &str, event: wire::WebhookEvent) {
        let at_ms = u64::try_from(event.created_at).unwrap_or_default();
        let of = match (&event.r#type, &event.data) {
            // Minutes have records of their own.
            (wire::WebhookType::UsageRoom, _) => return,
            (wire::WebhookType::RoomStarted, wire::WebhookEventData::WhRoom(room)) => {
                let of = Running { project: project.to_string(), room: room.room_id.clone(), started_ms: u64::try_from(room.started_at).unwrap_or(at_ms) };
                self.0.running().insert(session.to_owned(), of.clone());
                Some(of)
            }
            (wire::WebhookType::RoomEnded, _) => self.0.running().remove(session),
            _ => self.0.running().get(session).cloned(),
        };
        let Some(of) = of else {
            tracing::debug!(session, r#type = ?event.r#type, "session history: event outside its session");
            return;
        };
        let kind = serde_json::to_value(event.r#type).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
        self.0.send(event.id, session, of, kind, at_ms, details(&event.data));
    }
}

impl QualitySink for SessionDb {
    fn quality(&self, _project: &ProjectId, session: &str, user_id: &str, samples: Vec<QualitySample>) {
        let (Some(of), Some(at_ms)) = (self.0.running().get(session).cloned(), samples.last().map(|s| s.to_ms)) else { return };
        self.0.send(new_id(), session, of, "connection.quality".into(), at_ms, serde_json::json!({ "user_id": user_id, "samples": samples }));
    }
}

/// An event's data without what `SessionEvent` already says. Of an egress,
/// only what names it and what went wrong: no files, no playback address.
fn details(data: &wire::WebhookEventData) -> Value {
    if let wire::WebhookEventData::Egress(e) = data {
        return serde_json::json!({ "egress_id": e.egress_id, "type": e.r#type, "error": e.error });
    }
    let mut value = serde_json::to_value(data).unwrap_or_default();
    if let Some(fields) = value.as_object_mut() {
        for known in ["room_id", "started_at", "ended_at", "at"] {
            fields.remove(known);
        }
    }
    value
}

/// Several sinks as one.
#[derive(Debug)]
pub struct Every(pub Vec<Arc<dyn EventSink>>);

impl EventSink for Every {
    fn send(&self, project: &ProjectId, session: &str, event: wire::WebhookEvent) {
        for sink in &self.0 {
            sink.send(project, session, event.clone());
        }
    }
}

fn new_id() -> String {
    format!("ev_{}", uuid::Uuid::new_v4().simple())
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

#[cfg(test)]
#[path = "session_db_tests.rs"]
mod tests;
