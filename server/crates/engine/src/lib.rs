//! Allez engine: the application layer.
//!
//! - [`Engine`] is the entry point: hand it a connection's inbound frames and
//!   an outbound channel with [`Engine::serve`].
//! - Each room runs as a `RoomActor` (single owner of room state); each
//!   connection as a `Session`.
#![deny(missing_docs)]

mod defaults;
pub mod egress;
mod error;
pub mod events;
pub mod layout;
pub mod limits;
mod project_api;
mod registry;
mod room_actor;
mod session;
mod wire;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use allez_auth::TokenVerifier;
use allez_domain::Policy;
use allez_media::MediaEngine;
use tokio::sync::mpsc;

pub use defaults::ProjectPolicies;
pub use error::EngineError;
pub use project_api::InProject;
pub use registry::RoomRegistry;
pub use session::{LadderConfig, Outbound, TrialConfig};

/// Engine tuning.
#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// Rules every room enforces, unless its project or its creator has others.
    pub policy: Policy,
    /// Projects' own defaults.
    pub project_policies: Option<Arc<dyn ProjectPolicies>>,
    /// What each project may use at once.
    pub limits: limits::Limits,
    /// How long an empty room stays alive before it is closed.
    pub empty_timeout: Duration,
    /// How long a dropped participant may come back (resume) before leaving.
    pub resume_grace: Duration,
    /// Close a connection that sends nothing for this long (clients ping every 5 s).
    pub silence_timeout: Duration,
    /// Warn (`auth.expiring`) this long before a token expires.
    pub expiry_warning: Duration,
    /// Broadcast frames kept per room for resume diffs.
    pub history_len: usize,
    /// How long a lower wanted layer must hold before the publisher is told
    /// to stop the upper ones.
    pub layer_hold: Duration,
    /// The bandwidth ladder.
    pub ladder: session::LadderConfig,
    /// TURN relays for clients; `None`: no ICE servers.
    pub turn: Option<TurnConfig>,
    /// Runs egress outputs; none: egress requests are refused.
    pub egress: Option<Arc<dyn egress::EgressRunner>>,
    /// A join may start a room that isn't live; `false`: only rooms
    /// created over the Server API can be joined.
    pub auto_create: bool,
    /// Where server events go (webhooks).
    pub events: events::Events,
    /// How often each room sends a usage record.
    pub usage_every: Duration,
    /// How long a window of connection quality is.
    pub quality_every: Duration,
}

/// TURN relays and the secret shared with them (coturn `use-auth-secret`).
#[derive(Debug, Clone)]
pub struct TurnConfig {
    /// `turn:` / `turns:` URLs.
    pub urls: Vec<String>,
    /// The shared secret.
    pub secret: Vec<u8>,
    /// How long each transport's credentials stay valid.
    pub ttl: Duration,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            policy: Policy::default(),
            project_policies: None,
            limits: limits::Limits::default(),
            empty_timeout: Duration::from_secs(60),
            resume_grace: Duration::from_secs(30),
            silence_timeout: Duration::from_secs(20),
            expiry_warning: Duration::from_secs(60),
            history_len: 512,
            layer_hold: Duration::from_secs(2),
            ladder: session::LadderConfig::default(),
            turn: None,
            egress: None,
            auto_create: true,
            events: events::Events { sink: None, app: "default".into(), usage: None, quality: None },
            usage_every: Duration::from_secs(60),
            quality_every: Duration::from_secs(10),
        }
    }
}

/// The engine: rooms + token verification + session handling.
#[derive(Debug)]
pub struct Engine<E: MediaEngine, V: TokenVerifier> {
    registry: RoomRegistry<E>,
    verifier: Arc<V>,
    config: EngineConfig,
    connections: Arc<AtomicU64>,
}

impl<E: MediaEngine, V: TokenVerifier> Clone for Engine<E, V> {
    fn clone(&self) -> Self {
        Self { registry: self.registry.clone(), verifier: self.verifier.clone(), config: self.config.clone(), connections: self.connections.clone() }
    }
}

impl<E: MediaEngine, V: TokenVerifier + std::fmt::Debug> Engine<E, V> {
    /// Build an engine over a media adapter and a token verifier.
    pub fn new(media: E, verifier: V, config: EngineConfig) -> Self {
        let timing = room_actor::RoomTiming { empty_timeout: config.empty_timeout, resume_grace: config.resume_grace, history_len: config.history_len, layer_hold: config.layer_hold, usage_every: config.usage_every };
        let defaults = defaults::Defaults { server: config.policy.clone(), projects: config.project_policies.clone() };
        Self { registry: RoomRegistry::new(media, defaults, timing, config.egress.clone(), config.auto_create, config.events.clone(), config.limits.clone()), verifier: Arc::new(verifier), config, connections: Arc::new(AtomicU64::new(1)) }
    }

    /// Serve one connection until `inbound` closes. `outbound` is the
    /// connection's ordered output; its capacity is the slow-consumer limit.
    pub async fn serve(&self, inbound: mpsc::Receiver<String>, outbound: mpsc::Sender<Outbound>) {
        let connection = self.connections.fetch_add(1, Ordering::Relaxed);
        session::run(self.registry.clone(), self.verifier.clone(), self.config.clone(), connection, inbound, outbound).await;
    }

    /// Live rooms (for metrics / health).
    pub async fn room_count(&self) -> usize {
        self.registry.len().await
    }

    /// The session inspector's view of every live room: ids,
    /// people and track counts. Ended rooms are gone.
    pub async fn inspect_rooms(&self) -> Vec<serde_json::Value> {
        let mut rooms = Vec::new();
        for handle in self.registry.handles().await {
            if let Ok(v) = handle.ask(|reply| room_actor::RoomCommand::Inspect { reply }).await {
                rooms.push(serde_json::json!({
                    "project": handle.project.as_str(),
                    "room": v["room"],
                    "participants": v["participants"].as_array().map_or(0, Vec::len),
                    "tracks": v["tracks"].as_array().map_or(0, Vec::len),
                }));
            }
        }
        rooms
    }

    /// The policy `project`'s rooms get unless created with their own.
    pub fn default_policy(&self, project: &allez_domain::ProjectId) -> Policy {
        self.registry.default_policy(project)
    }

    /// The project a Server API token is for, if it's a valid one.
    pub fn api_project(&self, token: &str) -> Result<allez_domain::ProjectId, allez_auth::AuthError> {
        self.verifier.verify_api(token)
    }

    /// The key a token names and its project, if known; unchecked (for the API's log).
    pub fn key_named(&self, token: &str) -> Option<(Option<allez_domain::ProjectId>, String)> {
        self.verifier.key_named(token)
    }

    /// The Server API's view of one project: its rooms only.
    pub fn in_project(&self, project: allez_domain::ProjectId) -> project_api::InProject<'_, E, V> {
        project_api::InProject { engine: self, project }
    }

    fn default_project(&self) -> project_api::InProject<'_, E, V> {
        self.in_project(allez_domain::ProjectId::default_project())
    }

    /// [`InProject::egress_start`](project_api::InProject::egress_start) in the default project.
    pub async fn egress_start(&self, room: &str, request: allez_protocol::EgressStartRequest) -> Result<allez_protocol::Egress, EngineError> {
        self.default_project().egress_start(room, request).await
    }

    /// One output, in the default project.
    pub async fn egress_get(&self, room: &str, id: &str) -> Result<allez_protocol::Egress, EngineError> {
        self.default_project().egress_get(room, id).await
    }

    /// Every output of a room, in the default project.
    pub async fn egress_list(&self, room: &str) -> Result<Vec<allez_protocol::Egress>, EngineError> {
        self.default_project().egress_list(room).await
    }

    /// Stop an output, in the default project.
    pub async fn egress_stop(&self, room: &str, id: &str) -> Result<allez_protocol::Egress, EngineError> {
        self.default_project().egress_stop(room, id).await
    }

    /// Start a room, in the default project.
    pub async fn room_create(&self, room: &str, policy: Policy) -> Result<allez_protocol::RoomResponse, EngineError> {
        self.default_project().room_create(room, policy).await
    }

    /// A live room's state, in the default project.
    pub async fn room_info(&self, room: &str) -> Result<allez_protocol::RoomResponse, EngineError> {
        self.default_project().room_info(room).await
    }

    /// End a room, in the default project.
    pub async fn room_end(&self, room: &str) -> Result<(), EngineError> {
        self.default_project().room_end(room).await
    }

    /// Remove someone, in the default project.
    pub async fn room_kick(&self, room: &str, user: &str, reason: Option<String>, ban_ms: Option<u64>) -> Result<(), EngineError> {
        self.default_project().room_kick(room, user, reason, ban_ms).await
    }

    /// Set and delete state keys, in the default project.
    pub async fn room_state_patch(&self, room: &str, set: Vec<(String, serde_json::Value)>, delete: Vec<String>) -> Result<(), EngineError> {
        self.default_project().room_state_patch(room, set, delete).await
    }

    /// Publish data samples, in the default project.
    pub async fn room_data(&self, room: &str, topic: &str, samples: Vec<(Option<u64>, serde_json::Value)>) -> Result<usize, EngineError> {
        self.default_project().room_data(room, topic, samples).await
    }

    /// The inspector's view of a room, in the default project.
    pub async fn inspect_room(&self, id: &str) -> Option<serde_json::Value> {
        self.default_project().inspect_room(id).await
    }
}
