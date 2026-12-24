//! Server events for the customer's backend: rooms say what
//! happened; a sink (the server's webhook delivery) takes it from there.
//! Sending never blocks a room.

use std::fmt::Debug;
use std::sync::Arc;

/// Takes server events. Must not block (queue and return).
pub trait EventSink: Send + Sync + Debug + 'static {
    /// One event of `project`'s, ready to deliver (to that project's
    /// endpoint). `session` is this run of the room: a room that
    /// ends and starts again under the same name is another session.
    fn send(&self, project: &allez_domain::ProjectId, session: &str, event: allez_protocol::WebhookEvent);
}

/// Where a room's events go.
#[derive(Debug, Clone, Default)]
pub struct Events {
    /// The sink; `None`: events are dropped.
    pub sink: Option<Arc<dyn EventSink>>,
    /// The app id stamped on every event.
    pub app: String,
    /// Where periodic usage records go; `None`: only the
    /// `usage.room` event at the end.
    pub usage: Option<Arc<dyn UsageSink>>,
    /// Where connection quality goes; `None`: it isn't measured.
    pub quality: Option<Arc<dyn QualitySink>>,
}

/// One room's usage over one window: what it used since its previous
/// record. Records of a room add up to its `usage.room`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct UsageRecord {
    /// Its own id: a record delivered twice is billed once.
    pub id: String,
    /// The project billed.
    pub project: String,
    /// The room.
    pub room: String,
    /// This run of the room, as in `EventSink::send`. Empty in records
    /// written before there were sessions.
    #[serde(default)]
    pub session: String,
    /// The window (server ms): from the previous record (or the room's
    /// start) to now.
    pub from_ms: u64,
    /// Its end.
    pub to_ms: u64,
    /// Participant-minutes while video was published.
    pub video_minutes: f64,
    /// … while only audio was.
    pub audio_minutes: f64,
    /// … while only data flowed.
    pub data_minutes: f64,
    /// Egress output minutes (recordings, HLS, restreams).
    pub egress_minutes: f64,
    /// Bytes the SFU sent to the room's participants.
    pub bytes_out: u64,
    /// The room's last record (it ended).
    pub last: bool,
}

/// Takes usage records. Must not block (queue and return).
pub trait UsageSink: Send + Sync + Debug + 'static {
    /// One record.
    fn record(&self, record: UsageRecord);
}

/// How a connection did over one window. Worst last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Grade {
    /// Nothing to notice.
    Excellent,
    /// Under strain; most people won't notice.
    Good,
    /// Picture or sound suffer.
    Poor,
    /// Nothing gets through.
    Lost,
}

/// What kept a window from being [`Grade::Excellent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// Nothing was heard from the client, or its media had no way through.
    Unreachable,
    /// Packets lost on their way to the server.
    UploadLoss,
    /// Packets lost on their way to the client.
    DownloadLoss,
    /// Too little room for the video it should get.
    Bandwidth,
    /// Packets take long.
    RoundTrip,
    /// Sound arrives unevenly at the server.
    UploadJitter,
    /// … at the client.
    DownloadJitter,
}

/// One direction over one window.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Way {
    /// Bits per second.
    pub bitrate_bps: u64,
    /// Share of packets lost, 0 to 1, retransmitted or not. None: too few
    /// packets to say.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub loss: Option<f64>,
    /// Of audio.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub jitter_ms: Option<f64>,
}

/// One window of one person's connection.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct QualitySample {
    /// The window (server ms).
    pub from_ms: u64,
    /// Its end.
    pub to_ms: u64,
    /// The verdict.
    pub grade: Grade,
    /// Why, worst first; empty when excellent.
    pub reasons: Vec<Reason>,
    /// Round trip.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub rtt_ms: Option<f64>,
    /// What the client sent; none if nothing.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub up: Option<Way>,
    /// What it was sent.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub down: Option<Way>,
}

/// Takes connection quality. Must not block (queue and return).
pub trait QualitySink: Send + Sync + Debug + 'static {
    /// Some windows of `user_id`'s, in order. `session` as in [`EventSink::send`].
    fn quality(&self, project: &allez_domain::ProjectId, session: &str, user_id: &str, samples: Vec<QualitySample>);
}
