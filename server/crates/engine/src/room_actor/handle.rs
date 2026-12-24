//! The room's public face: commands sessions send, and the handle to send
//! them with.

use allez_domain as dom;
use allez_media::RoomMedia;
use allez_protocol as wire;
use tokio::sync::{mpsc, oneshot};

use crate::error::EngineError;

/// A close the room asks a connection to perform.
pub type CloseRequest = (u16, &'static str);

/// What an admitted connection gets back.
#[derive(Debug)]
pub struct Admitted {
    /// The member as the room sees them.
    pub participant: dom::Participant,
    /// How it was admitted.
    pub outcome: dom::ConnectOutcome,
    /// Diff since the client's rev (resume), as envelope JSON values.
    pub diff: Option<Vec<serde_json::Value>>,
    /// Full snapshot when no diff is possible.
    pub snapshot: Option<wire::Snapshot>,
    /// Frames to send right after the join reply (mute reminders, which a
    /// snapshot can't carry).
    pub after: Vec<String>,
    /// The room's policy (rooms created over the Server API have their own).
    pub policy: wire::RoomPolicy,
    /// When the room started (server ms).
    pub started_at: u64,
}

/// Outgoing channel to one connection.
#[derive(Debug, Clone)]
pub struct MemberLink {
    /// The member connection's ordered output.
    pub outbox: mpsc::Sender<crate::Outbound>,
    /// The room uses this to close the connection (slow consumer, replaced).
    pub close: mpsc::Sender<CloseRequest>,
}

type Reply<T> = oneshot::Sender<Result<T, EngineError>>;

/// What a data channel subscriber consumes: `(data source id, reliable, subchannel)`.
pub type ChannelConsume = (String, bool, u16);

/// Commands a session can send.
#[derive(Debug)]
pub enum RoomCommand<R: RoomMedia> {
    /// Admit a connection (join / resume / takeover / replace).
    Connect { request: dom::ConnectRequest, resume_rev: Option<u64>, link: MemberLink, reply: Reply<Admitted> },
    /// A connection dropped without leaving: start the grace period.
    Disconnect { user_id: dom::UserId, connection: u64 },
    /// Grace timer fired (sent by the actor to itself).
    GraceExpired { user_id: dom::UserId, connection: u64 },
    /// Leave now (fire and forget).
    Leave { user_id: dom::UserId, reason: dom::LeaveReason, connection: Option<u64> },
    /// May this member publish this kind of track?
    AuthorizePublish { user_id: dom::UserId, kind: dom::MediaKind, source: dom::TrackSource, reply: Reply<()> },
    /// Record a producer the media layer accepted. The room keeps it alive.
    Publish {
        user_id: dom::UserId,
        connection: u64,
        producer: R::Producer,
        kind: dom::MediaKind,
        source: dom::TrackSource,
        orientation: Option<dom::Orientation>,
        paused: bool,
        layers: Vec<dom::Layer>,
        reply: Reply<dom::TrackId>,
    },
    /// May this member subscribe to this track?
    /// Replies with the track's simulcast layers.
    AuthorizeSubscribe { user_id: dom::UserId, track_id: dom::TrackId, reply: Reply<Vec<dom::Layer>> },
    /// A viewer's consumer now wants this layer of a track (`None`: nothing).
    Want { user_id: dom::UserId, connection: u64, track_id: dom::TrackId, consumer_id: String, layer: Option<u8> },
    /// Per-layer bitrates of these tracks (measured where known).
    LayerRates { track_ids: Vec<dom::TrackId>, reply: Reply<std::collections::HashMap<dom::TrackId, super::rates::TrackRates>> },
    /// A lowering hold expired (sent by the actor to itself).
    LayersCheck { track_id: dom::TrackId, hold: u64 },
    /// Apply a state/chat-moderation command; replies with the room revision after it.
    Apply { command: dom::Command, reply: Reply<u64> },
    /// Post a chat message; replies with the stored (or original, for a repeat) message.
    PostChat { post: dom::ChatPost, reply: Reply<dom::ChatMessage> },
    /// `data.open`: replies with `(track_id, topic_id)`.
    DataOpen { user_id: dom::UserId, topic: String, reply: Reply<(String, u16)> },
    /// `data.close`.
    DataClose { user_id: dom::UserId, topic: String, reply: Reply<()> },
    /// `data.send`: base64 CBOR sample frames.
    DataSend { user_id: dom::UserId, topic: String, samples: Vec<String>, reply: Reply<()> },
    /// `data.subscribe`, over a data channel if `channel`: replies with the
    /// `topic_id` and, for a channel, `(data source id, reliable, subchannel)`.
    DataSubscribe { user_id: dom::UserId, topic: String, channel: bool, reply: Reply<(u16, Option<ChannelConsume>)> },
    /// A session saw something for the inspector.
    Note { user_id: dom::UserId, kind: &'static str, detail: serde_json::Value },
    /// A participant's latest `stats.report`.
    Stats { user_id: dom::UserId, report: serde_json::Value },
    /// Start an egress output.
    EgressStart { request: allez_protocol::EgressStartRequest, reply: Reply<allez_protocol::Egress> },
    /// One output's state.
    EgressGet { id: String, reply: Reply<allez_protocol::Egress> },
    /// Every output of the room.
    EgressList { reply: Reply<Vec<allez_protocol::Egress>> },
    /// Stop an output.
    EgressStop { id: String, reply: Reply<allez_protocol::Egress> },
    /// An output's process should be listening: start its streams, ask
    /// for a keyframe.
    EgressKick { id: String, generation: u64 },
    /// Bytes a connection's transports sent since its last report (metering).
    Usage { bytes: u64 },
    /// How a member's connection did lately.
    Quality { user_id: dom::UserId, samples: Vec<crate::events::QualitySample> },
    /// Samples from the server (Server API): (ts, JSON payload).
    ServerData { topic: String, samples: Vec<(Option<u64>, serde_json::Value)>, reply: Reply<usize> },
    /// The Server API's view of the room (`GET /v0/rooms/{room}`).
    Info { reply: Reply<allez_protocol::RoomResponse> },
    /// The inspector's view of the room.
    Inspect { reply: Reply<serde_json::Value> },
    /// Speaker detection reported (sent by the actor to itself).
    Speakers(allez_media::SpeakerUpdate),
    /// One message from a publisher's data channel.
    DataIn { user_id: dom::UserId, topic: String, frame: Vec<u8> },
    /// `data.unsubscribe`.
    DataUnsubscribe { user_id: dom::UserId, topic: String, reply: Reply<()> },
    /// Read chat history.
    ChatHistory { before: Option<String>, limit: usize, reply: Reply<(Vec<wire::ChatMessage>, bool)> },
    /// Create a co-host request or invite; replies with the (pending) invitation.
    CreateInvite { request: dom::InviteCreate, reply: Reply<dom::Invite> },
    /// Answer or cancel an invitation; replies with it and its final status.
    CloseInvite { invite_id: String, command: dom::Command, reply: Reply<(dom::Invite, dom::InviteStatus)> },
}

/// Cheap, cloneable access to a running room.
#[derive(Debug)]
pub struct RoomHandle<R: RoomMedia> {
    /// The project the room belongs to.
    pub project: dom::ProjectId,
    /// Room id (unique within the project).
    pub id: dom::RoomId,
    /// Media context (for creating transports).
    pub media: R,
    pub(super) tx: mpsc::Sender<RoomCommand<R>>,
}

impl<R: RoomMedia> Clone for RoomHandle<R> {
    fn clone(&self) -> Self {
        Self { project: self.project.clone(), id: self.id.clone(), media: self.media.clone(), tx: self.tx.clone() }
    }
}

impl<R: RoomMedia> RoomHandle<R> {
    /// Send a command and wait for its reply.
    pub async fn ask<T>(&self, make: impl FnOnce(Reply<T>) -> RoomCommand<R>) -> Result<T, EngineError> {
        let (tx, rx) = oneshot::channel();
        self.tx.send(make(tx)).await.map_err(|_| EngineError::RoomClosed)?;
        rx.await.map_err(|_| EngineError::RoomClosed)?
    }

    /// Whether the actor has exited.
    pub fn is_closed(&self) -> bool {
        self.tx.is_closed()
    }

    /// Send a command without waiting.
    pub async fn tell(&self, command: RoomCommand<R>) {
        let _ = self.tx.send(command).await;
    }

    /// Send a command without waiting, from sync code (dropped if full).
    pub fn try_tell(&self, command: RoomCommand<R>) {
        let _ = self.tx.try_send(command);
    }
}
