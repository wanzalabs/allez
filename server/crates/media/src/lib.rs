//! Allez media port.
//!
//! The engine talks to media only through these traits. Adapters:
//! - [`mediasoup`] (feature `mediasoup`): production SFU.
//! - [`fake`]: in-memory, deterministic; for tests of everything above media.
//!
//! WebRTC negotiation structures (RTP capabilities/parameters, ICE, DTLS) are
//! passed through as opaque JSON objects ([`JsonObject`]); only the adapter
//! interprets them.
#![deny(missing_docs)]

use std::fmt::Debug;
use std::future::Future;

pub mod fake;
mod placement;
mod tap;
pub use tap::{sdp_session, Tap, TapInfo};
#[cfg(feature = "mediasoup")]
pub mod mediasoup;

/// An opaque JSON object (adapter-defined shape).
pub type JsonObject = serde_json::Map<String, serde_json::Value>;

/// Audio or video.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Audio.
    Audio,
    /// Video.
    Video,
}

/// Direction of a WebRTC transport, from the client's point of view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Client sends media to the server.
    Send,
    /// Client receives media from the server.
    Recv,
}

/// What a client needs to open its side of a transport.
#[derive(Debug, Clone, PartialEq)]
pub struct TransportInfo {
    /// Transport id.
    pub id: String,
    /// ICE parameters.
    pub ice_parameters: JsonObject,
    /// ICE candidates.
    pub ice_candidates: Vec<JsonObject>,
    /// DTLS parameters.
    pub dtls_parameters: JsonObject,
    /// SCTP parameters, when the transport carries data channels.
    pub sctp_parameters: Option<JsonObject>,
}

/// What a client needs to open a data consumer.
#[derive(Debug, Clone, PartialEq)]
pub struct DataConsumerInfo {
    /// Data consumer id.
    pub id: String,
    /// The data producer it receives.
    pub data_producer_id: String,
    /// SCTP stream parameters for the client's channel.
    pub sctp_stream_parameters: JsonObject,
    /// Channel label.
    pub label: String,
}

/// Who is talking, by audio producer id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpeakerUpdate {
    /// The dominant speaker changed.
    Dominant(String),
    /// Who is speaking now (empty: silence).
    Speaking(Vec<String>),
}

/// Called with each speaker update.
pub type SpeakerWatcher = Box<dyn Fn(SpeakerUpdate) + Send + Sync>;

/// Called with each message a watched data producer sends.
pub type DataWatcher = Box<dyn Fn(Vec<u8>) + Send + Sync>;

/// A server-side data producer: what it sends reaches every data consumer
/// of it. Dropping it closes it (and its consumers).
pub trait DataSource: Send + Sync + Debug + 'static {
    /// Its id (what `Transport::consume_data` takes).
    fn id(&self) -> String;

    /// Send one binary message to the consumers subscribed to any of
    /// `subchannels`.
    fn send(&self, message: Vec<u8>, subchannels: Vec<u16>) -> Result<(), MediaError>;
}

/// A client's data producer. Dropping it closes it.
pub trait DataProducer: Send + Sync + Debug + 'static {
    /// Its id.
    fn id(&self) -> String;
}

/// A client's data consumer. Dropping it closes it.
pub trait DataConsumer: Send + Sync + Debug + 'static {
    /// What the client needs to open it.
    fn info(&self) -> DataConsumerInfo;
}

/// What a client needs to receive a track.
#[derive(Debug, Clone, PartialEq)]
pub struct ConsumerInfo {
    /// Consumer id.
    pub id: String,
    /// Audio or video.
    pub kind: Kind,
    /// RTP parameters for the client's receiver.
    pub rtp_parameters: JsonObject,
}

/// Media failures, mapped to protocol errors by the engine.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MediaError {
    /// The client sent parameters the adapter cannot parse or accept.
    #[error("invalid {what}: {detail}")]
    Invalid {
        /// Which parameter.
        what: &'static str,
        /// Why.
        detail: String,
    },
    /// Unknown producer / transport / consumer.
    #[error("not found: {0}")]
    NotFound(String),
    /// The device cannot decode the producer's codec.
    #[error("device cannot consume this track")]
    CannotConsume,
    /// Internal adapter or worker failure.
    #[error("media engine: {0}")]
    Engine(String),
}

/// Creates per-room media contexts.
pub trait MediaEngine: Clone + Send + Sync + Debug + 'static {
    /// The per-room context.
    type Room: RoomMedia;

    /// Create the media context for a new room.
    fn create_room(&self) -> impl Future<Output = Result<Self::Room, MediaError>> + Send;
}

/// Per-room media context (an SFU router). Cheap to clone; dropping the last
/// clone releases the room's media resources.
pub trait RoomMedia: Clone + Send + Sync + Debug + 'static {
    /// A client's device capabilities, parsed.
    type DeviceCaps: Clone + Send + Sync + Debug + 'static;
    /// A published track. Dropping it stops the track.
    type Producer: Producer;
    /// A subscription. Dropping it stops delivery.
    type Consumer: Consumer;
    /// A WebRTC transport. Dropping it closes the transport.
    type Transport: Transport<DeviceCaps = Self::DeviceCaps, Producer = Self::Producer, Consumer = Self::Consumer>;

    /// Router RTP capabilities, sent to clients (`media.capabilities`).
    fn capabilities(&self) -> JsonObject;

    /// Parse a client's device capabilities (`media.device`).
    fn parse_device_caps(&self, caps: &JsonObject) -> Result<Self::DeviceCaps, MediaError>;

    /// A room-side data producer (see [`DataSource`]).
    type DataSource: DataSource;
    /// Receives a client data producer's messages; dropping it stops.
    type DataSink: Send + Sync + Debug + 'static;
    /// RTP of one track to a local process (egress).
    type Tap: Tap;

    /// Create a WebRTC transport, with SCTP (data channels) if `sctp`.
    fn create_transport(&self, direction: Direction, sctp: bool) -> impl Future<Output = Result<Self::Transport, MediaError>> + Send;

    /// A room-side data producer labelled `label`.
    fn create_data_source(&self, label: &str) -> impl Future<Output = Result<Self::DataSource, MediaError>> + Send;

    /// Call `watcher` with every message client data producer
    /// `data_producer_id` sends, until the sink is dropped.
    fn watch_data(&self, data_producer_id: &str, watcher: DataWatcher) -> impl Future<Output = Result<Self::DataSink, MediaError>> + Send;

    /// Report who is talking among the observed audio producers
    /// (`observe_audio`) to `watcher`, for the room's lifetime.
    fn watch_speakers(&self, watcher: SpeakerWatcher);

    /// Include audio producer `producer_id` in speaker detection (it drops
    /// out when closed).
    fn observe_audio(&self, producer_id: &str) -> impl Future<Output = Result<(), MediaError>> + Send;

    /// Tap track `track_id`: a paused stream of its RTP to `127.0.0.1:rtp_port`
    /// (RTCP to `rtp_port + 1`), the top layer if simulcast.
    fn tap(&self, track_id: &str, rtp_port: u16) -> impl Future<Output = Result<Self::Tap, MediaError>> + Send;
}

/// One WebRTC transport.
pub trait Transport: Send + Sync + Debug + 'static {
    /// Parsed device capabilities.
    type DeviceCaps;
    /// Producer handle type.
    type Producer;
    /// Consumer handle type.
    type Consumer;

    /// Parameters for the client.
    fn info(&self) -> TransportInfo;

    /// Complete DTLS with the client's parameters.
    fn connect(&self, dtls_parameters: &JsonObject) -> impl Future<Output = Result<(), MediaError>> + Send;

    /// Accept a track the client sends.
    fn produce(&self, kind: Kind, rtp_parameters: &JsonObject) -> impl Future<Output = Result<Self::Producer, MediaError>> + Send;

    /// Start (paused) delivery of `track_id` to this client.
    fn consume(&self, track_id: &str, caps: &Self::DeviceCaps) -> impl Future<Output = Result<Self::Consumer, MediaError>> + Send;

    /// Call `watcher` with the SFU's estimate of this (recv) transport's
    /// downlink, in bits per second, whenever it changes. Kept for the
    /// transport's lifetime.
    fn watch_bandwidth(&self, watcher: BandwidthWatcher);

    /// Make the SFU assume at least `bps` of downlink on this (recv)
    /// transport; 0 removes the floor. For short trials only: the SFU's own
    /// estimate can stall low after congestion.
    fn set_min_outgoing_bitrate(&self, bps: u64) -> impl Future<Output = Result<(), MediaError>> + Send;

    /// Bytes the SFU has sent on this transport so far (metering).
    fn bytes_sent(&self) -> impl Future<Output = Result<u64, MediaError>> + Send;

    /// How this transport's connection does: loss, round trip, jitter.
    fn link_stats(&self) -> impl Future<Output = Result<LinkStats, MediaError>> + Send;

    /// A client data producer on this (send) transport.
    type DataProducer: DataProducer;
    /// A client data consumer on this (recv) transport.
    type DataConsumer: DataConsumer;

    /// Accept a client's data producer (its SCTP stream parameters).
    fn produce_data(&self, sctp_stream_parameters: &JsonObject, label: &str) -> impl Future<Output = Result<Self::DataProducer, MediaError>> + Send;

    /// Deliver data producer `data_producer_id` to this client: reliable
    /// and ordered, or unordered with no retransmits. The client gets the
    /// messages sent to `subchannel`.
    fn consume_data(&self, data_producer_id: &str, reliable: bool, subchannel: u16) -> impl Future<Output = Result<Self::DataConsumer, MediaError>> + Send;
}

/// What the SFU knows of one transport's connection.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LinkStats {
    /// Round trip to the client and back, if measured lately.
    pub rtt_ms: Option<f64>,
    /// It worked, and then the client could no longer be reached.
    pub cut: bool,
    /// Every RTP stream on it now: one per simulcast layer.
    pub streams: Vec<StreamStats>,
}

/// One RTP stream. Counts are since it started.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StreamStats {
    /// Tells it from the transport's others, for its whole life.
    pub id: String,
    /// Packets that arrived (from the client), or were sent (to it).
    pub packets: u64,
    /// Packets lost on the way between the client and the SFU, whether or
    /// not a retransmission made up for them. What a publisher's own
    /// connection lost isn't counted against its viewers.
    pub lost: u64,
    /// Bytes, as `packets`.
    pub bytes: u64,
    /// How unevenly packets arrive. Audio only: a video frame's packets
    /// share a timestamp, which looks like jitter and isn't.
    pub jitter_ms: Option<f64>,
}

/// Called with a downlink estimate in bits per second.
pub type BandwidthWatcher = Box<dyn Fn(u64) + Send + Sync>;

/// A published track.
pub trait Producer: Send + Sync + Debug + 'static {
    /// Track id (unique within the server).
    fn id(&self) -> String;

    /// Stop forwarding this track (moderation / owner pause).
    fn pause(&self) -> impl Future<Output = Result<(), MediaError>> + Send;

    /// Forward this track again.
    fn resume(&self) -> impl Future<Output = Result<(), MediaError>> + Send;

    /// Measured bitrate of each simulcast layer, indexed by layer (0 =
    /// not measured or not flowing); empty for a single stream.
    fn layer_bitrates(&self) -> impl Future<Output = Result<Vec<u64>, MediaError>> + Send;
}

/// Called with the spatial layer a consumer now forwards (`None` = none).
pub type LayerWatcher = Box<dyn Fn(Option<u8>) + Send + Sync>;

/// A subscription to a track.
pub trait Consumer: Send + Sync + Debug + 'static {
    /// Parameters for the client.
    fn info(&self) -> ConsumerInfo;

    /// Start delivering media (consumers start paused).
    fn resume(&self) -> impl Future<Output = Result<(), MediaError>> + Send;

    /// Stop delivering (e.g. the viewer's tile is hidden).
    fn pause(&self) -> impl Future<Output = Result<(), MediaError>> + Send;

    /// Bandwidth priority among this transport's consumers (1 = lowest).
    fn set_priority(&self, priority: u8) -> impl Future<Output = Result<(), MediaError>> + Send;

    /// Forward at most spatial layer `layer` (simulcast only; a no-op
    /// otherwise). Less is forwarded when bandwidth is short.
    fn set_max_layer(&self, layer: u8) -> impl Future<Output = Result<(), MediaError>> + Send;

    /// Call `watcher` whenever the forwarded spatial layer changes. Kept
    /// for the consumer's lifetime.
    fn watch_layers(&self, watcher: LayerWatcher);
}
