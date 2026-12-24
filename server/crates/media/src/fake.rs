//! In-memory media adapter. Deterministic ids, no network. It enforces the
//! same lifecycle rules as the real SFU (connect before produce, unknown
//! tracks cannot be consumed, dropping a producer removes the track) so the
//! engine can be tested without WebRTC.

// The trait methods are async; the fake simply completes immediately.
#![allow(clippy::unused_async_trait_impl)]

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::json;

use crate::{ConsumerInfo, Direction, JsonObject, Kind, MediaEngine, MediaError, RoomMedia, TransportInfo};

mod data;
mod tap;
pub use data::{FakeDataConsumer, FakeDataProducer, FakeDataSink, FakeDataSource};
pub use tap::{FakeTap, TapState};

fn obj(value: serde_json::Value) -> JsonObject {
    match value {
        serde_json::Value::Object(map) => map,
        _ => JsonObject::new(),
    }
}

/// Fake engine.
#[derive(Debug, Clone, Default)]
pub struct FakeEngine {
    ids: Arc<AtomicU64>,
    paused: Arc<Mutex<HashSet<String>>>,
    closed: Arc<Mutex<HashSet<String>>>,
    consumers: Arc<Mutex<HashMap<String, Arc<FakeLayers>>>>,
    bandwidth: Arc<Mutex<BandwidthWatchers>>,
    rates: Arc<Mutex<HashMap<String, Vec<u64>>>>,
    floors: Arc<Mutex<HashMap<String, Vec<u64>>>>,
    bytes: Arc<Mutex<HashMap<String, u64>>>,
    links: Arc<Mutex<HashMap<String, crate::LinkStats>>>,
    data: Arc<data::FakeData>,
    speakers: Arc<Mutex<SpeakerWatchers>>,
    observed: Arc<Mutex<Vec<String>>>,
    taps: tap::Taps,
}

/// The room's speaker watcher, if any.
#[derive(Default)]
struct SpeakerWatchers(Option<crate::SpeakerWatcher>);

impl std::fmt::Debug for SpeakerWatchers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() { "watched" } else { "unwatched" })
    }
}

/// Downlink watchers by transport id.
#[derive(Default)]
struct BandwidthWatchers(HashMap<String, crate::BandwidthWatcher>);

impl std::fmt::Debug for BandwidthWatchers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_set().entries(self.0.keys()).finish()
    }
}

/// Layer state of one fake consumer.
#[derive(Default)]
struct FakeLayers {
    max: Mutex<Option<u8>>,
    watcher: Mutex<Option<crate::LayerWatcher>>,
    paused: AtomicBool,
    priority: std::sync::atomic::AtomicU8,
    /// Resumed and not paused since: media would flow.
    forwarding: AtomicBool,
}

impl FakeLayers {
    fn fire(&self, layer: Option<u8>) {
        if let Some(w) = self.watcher.lock().unwrap().as_ref() {
            w(layer);
        }
    }
}

impl std::fmt::Debug for FakeLayers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeLayers").field("max", &self.max).finish_non_exhaustive()
    }
}

impl FakeEngine {
    /// Whether `consumer_id` currently forwards media (resumed, not paused).
    pub fn forwarding(&self, consumer_id: &str) -> bool {
        self.consumers.lock().unwrap().get(consumer_id).is_some_and(|l| l.forwarding.load(Ordering::Relaxed))
    }

    /// Whether `consumer_id` was paused with `pause` (and not resumed).
    pub fn consumer_paused(&self, consumer_id: &str) -> bool {
        self.consumers.lock().unwrap().get(consumer_id).is_some_and(|l| l.paused.load(Ordering::Relaxed))
    }

    /// The priority last set on `consumer_id` (0 = never set).
    pub fn priority(&self, consumer_id: &str) -> u8 {
        self.consumers.lock().unwrap().get(consumer_id).map_or(0, |l| l.priority.load(Ordering::Relaxed))
    }

    /// Report a downlink estimate for transport `transport_id` (as the SFU
    /// would). Returns whether someone watches it.
    pub fn set_bandwidth(&self, transport_id: &str, bps: u64) -> bool {
        match self.bandwidth.lock().unwrap().0.get(transport_id) {
            Some(w) => {
                w(bps);
                true
            }
            None => false,
        }
    }

    /// Play the room's speaker detection reporting `update`. Returns whether
    /// someone watches.
    pub fn speakers(&self, update: crate::SpeakerUpdate) -> bool {
        match &self.speakers.lock().unwrap().0 {
            Some(w) => {
                w(update);
                true
            }
            None => false,
        }
    }

    /// Every tap made, in order.
    pub fn taps(&self) -> Vec<TapState> {
        self.taps.lock().unwrap().clone()
    }

    /// Audio producers given to speaker detection, in order.
    pub fn observed_audio(&self) -> Vec<String> {
        self.observed.lock().unwrap().clone()
    }

    /// Pretend `transport_id` has sent `bytes` so far (metering tests).
    pub fn set_bytes_sent(&self, transport_id: &str, bytes: u64) {
        self.bytes.lock().unwrap().insert(transport_id.to_owned(), bytes);
    }

    /// Pretend this is how `transport_id`'s connection does.
    pub fn set_link(&self, transport_id: &str, link: crate::LinkStats) {
        self.links.lock().unwrap().insert(transport_id.to_owned(), link);
    }

    /// Every downlink floor set on transport `transport_id`, in order.
    pub fn floors(&self, transport_id: &str) -> Vec<u64> {
        self.floors.lock().unwrap().get(transport_id).cloned().unwrap_or_default()
    }

    /// Set the measured per-layer bitrates of producer `track_id`.
    pub fn set_layer_bitrates(&self, track_id: &str, rates: Vec<u64>) {
        self.rates.lock().unwrap().insert(track_id.to_owned(), rates);
    }

    /// The cap last set on `consumer_id`, if any.
    pub fn max_layer(&self, consumer_id: &str) -> Option<u8> {
        self.consumers.lock().unwrap().get(consumer_id).and_then(|l| *l.max.lock().unwrap())
    }

    /// Simulate the SFU switching `consumer_id` to `layer` (e.g. on
    /// bandwidth). Returns whether a watcher was registered.
    pub fn switch_layer(&self, consumer_id: &str, layer: Option<u8>) -> bool {
        let layers = self.consumers.lock().unwrap().get(consumer_id).cloned();
        let watcher = layers.as_ref().map(|l| l.watcher.lock().unwrap());
        match watcher.as_deref() {
            Some(Some(w)) => {
                w(layer);
                true
            }
            _ => false,
        }
    }

    /// Producers that were closed (dropped), for tests.
    pub fn closed_producers(&self) -> HashSet<String> {
        self.closed.lock().unwrap().clone()
    }

    /// Producers currently paused (for tests).
    pub fn paused_producers(&self) -> HashSet<String> {
        self.paused.lock().unwrap().clone()
    }

    fn next(&self, prefix: &str) -> String {
        format!("{prefix}-{}", self.ids.fetch_add(1, Ordering::Relaxed) + 1)
    }
}

impl MediaEngine for FakeEngine {
    type Room = FakeRoom;

    async fn create_room(&self) -> Result<FakeRoom, MediaError> {
        Ok(FakeRoom { engine: self.clone(), live: Arc::default() })
    }
}

/// Fake per-room context.
#[derive(Debug, Clone)]
pub struct FakeRoom {
    engine: FakeEngine,
    live: Arc<Mutex<HashMap<String, Kind>>>,
}

/// Fake device capabilities: the codecs the device claims to decode.
#[derive(Debug, Clone)]
pub struct FakeCaps {
    /// Accepts video.
    pub video: bool,
}

impl RoomMedia for FakeRoom {
    type DeviceCaps = FakeCaps;
    type Producer = FakeProducer;
    type Consumer = FakeConsumer;
    type Transport = FakeTransport;
    type DataSource = FakeDataSource;
    type DataSink = FakeDataSink;
    type Tap = FakeTap;

    fn capabilities(&self) -> JsonObject {
        obj(json!({ "codecs": [{ "kind": "audio", "mimeType": "audio/opus" }, { "kind": "video", "mimeType": "video/VP8" }] }))
    }

    fn parse_device_caps(&self, caps: &JsonObject) -> Result<FakeCaps, MediaError> {
        let codecs = caps.get("codecs").and_then(|c| c.as_array()).ok_or(MediaError::Invalid { what: "rtp_capabilities", detail: "codecs missing".into() })?;
        Ok(FakeCaps { video: codecs.iter().any(|c| c.get("kind").and_then(|k| k.as_str()) == Some("video")) })
    }

    async fn create_transport(&self, _direction: Direction, sctp: bool) -> Result<FakeTransport, MediaError> {
        Ok(FakeTransport { id: self.engine.next("tr"), room: self.clone(), connected: Arc::default(), sctp })
    }

    async fn create_data_source(&self, _label: &str) -> Result<FakeDataSource, MediaError> {
        Ok(FakeDataSource { id: self.engine.next("ds"), data: self.engine.data.clone() })
    }

    async fn watch_data(&self, data_producer_id: &str, watcher: crate::DataWatcher) -> Result<FakeDataSink, MediaError> {
        Ok(data::watch(&self.engine.data, data_producer_id, watcher))
    }

    fn watch_speakers(&self, watcher: crate::SpeakerWatcher) {
        self.engine.speakers.lock().unwrap().0 = Some(watcher);
    }

    async fn observe_audio(&self, producer_id: &str) -> Result<(), MediaError> {
        self.engine.observed.lock().unwrap().push(producer_id.to_owned());
        Ok(())
    }

    async fn tap(&self, track_id: &str, rtp_port: u16) -> Result<FakeTap, MediaError> {
        let kind = self.live.lock().unwrap().get(track_id).copied().ok_or_else(|| MediaError::NotFound(track_id.to_owned()))?;
        Ok(tap::tap(&self.engine.taps, track_id, kind, rtp_port))
    }
}

/// Fake transport.
#[derive(Debug)]
pub struct FakeTransport {
    id: String,
    room: FakeRoom,
    connected: Arc<AtomicBool>,
    sctp: bool,
}

impl crate::Transport for FakeTransport {
    type DeviceCaps = FakeCaps;
    type Producer = FakeProducer;
    type Consumer = FakeConsumer;
    type DataProducer = FakeDataProducer;
    type DataConsumer = FakeDataConsumer;

    fn info(&self) -> TransportInfo {
        TransportInfo {
            id: self.id.clone(),
            ice_parameters: obj(json!({ "usernameFragment": "fake", "password": "fake", "iceLite": true })),
            ice_candidates: vec![obj(json!({ "ip": "127.0.0.1", "port": 40000, "protocol": "udp", "type": "host" }))],
            dtls_parameters: obj(json!({ "role": "auto", "fingerprints": [] })),
            sctp_parameters: self.sctp.then(|| obj(json!({ "port": 5000, "OS": 1024, "MIS": 1024, "maxMessageSize": 262_144 }))),
        }
    }

    async fn connect(&self, dtls_parameters: &JsonObject) -> Result<(), MediaError> {
        if !dtls_parameters.contains_key("fingerprints") {
            return Err(MediaError::Invalid { what: "dtls_parameters", detail: "fingerprints missing".into() });
        }
        self.connected.store(true, Ordering::Relaxed);
        Ok(())
    }

    async fn produce(&self, kind: Kind, rtp_parameters: &JsonObject) -> Result<FakeProducer, MediaError> {
        if !self.connected.load(Ordering::Relaxed) {
            return Err(MediaError::Invalid { what: "transport", detail: "not connected".into() });
        }
        if !rtp_parameters.contains_key("codecs") {
            return Err(MediaError::Invalid { what: "rtp_parameters", detail: "codecs missing".into() });
        }
        let id = self.room.engine.next("prod");
        self.room.live.lock().unwrap().insert(id.clone(), kind);
        Ok(FakeProducer { id, kind, live: self.room.live.clone(), paused: self.room.engine.paused.clone(), closed: self.room.engine.closed.clone(), rates: self.room.engine.rates.clone() })
    }

    async fn consume(&self, track_id: &str, caps: &FakeCaps) -> Result<FakeConsumer, MediaError> {
        let kind = self.room.live.lock().unwrap().get(track_id).copied().ok_or_else(|| MediaError::NotFound(track_id.to_owned()))?;
        if kind == Kind::Video && !caps.video {
            return Err(MediaError::CannotConsume);
        }
        let id = self.room.engine.next("cons");
        let layers = Arc::<FakeLayers>::default();
        self.room.engine.consumers.lock().unwrap().insert(id.clone(), layers.clone());
        Ok(FakeConsumer { id, kind, resumed: Arc::default(), layers, registry: self.room.engine.consumers.clone() })
    }

    fn watch_bandwidth(&self, watcher: crate::BandwidthWatcher) {
        self.room.engine.bandwidth.lock().unwrap().0.insert(self.id.clone(), watcher);
    }

    async fn set_min_outgoing_bitrate(&self, bps: u64) -> Result<(), MediaError> {
        self.room.engine.floors.lock().unwrap().entry(self.id.clone()).or_default().push(bps);
        Ok(())
    }

    async fn bytes_sent(&self) -> Result<u64, MediaError> {
        Ok(self.room.engine.bytes.lock().unwrap().get(&self.id).copied().unwrap_or(0))
    }

    async fn link_stats(&self) -> Result<crate::LinkStats, MediaError> {
        Ok(self.room.engine.links.lock().unwrap().get(&self.id).cloned().unwrap_or_default())
    }

    async fn produce_data(&self, sctp_stream_parameters: &JsonObject, _label: &str) -> Result<FakeDataProducer, MediaError> {
        if !self.sctp {
            return Err(MediaError::Invalid { what: "transport", detail: "SCTP not enabled".into() });
        }
        if !sctp_stream_parameters.contains_key("streamId") {
            return Err(MediaError::Invalid { what: "sctp_stream_parameters", detail: "streamId missing".into() });
        }
        Ok(FakeDataProducer { id: self.room.engine.next("dp") })
    }

    async fn consume_data(&self, data_producer_id: &str, reliable: bool, subchannel: u16) -> Result<FakeDataConsumer, MediaError> {
        if !self.sctp {
            return Err(MediaError::Invalid { what: "transport", detail: "SCTP not enabled".into() });
        }
        Ok(data::consume(&self.room.engine.data, self.room.engine.next("dc"), &self.id, data_producer_id, reliable, subchannel))
    }
}

/// Fake producer. Dropping it removes the track from the room.
#[derive(Debug)]
pub struct FakeProducer {
    id: String,
    /// Kind it was produced with.
    pub kind: Kind,
    live: Arc<Mutex<HashMap<String, Kind>>>,
    paused: Arc<Mutex<HashSet<String>>>,
    closed: Arc<Mutex<HashSet<String>>>,
    rates: Arc<Mutex<HashMap<String, Vec<u64>>>>,
}

impl crate::Producer for FakeProducer {
    fn id(&self) -> String {
        self.id.clone()
    }

    async fn pause(&self) -> Result<(), MediaError> {
        self.paused.lock().unwrap().insert(self.id.clone());
        Ok(())
    }

    async fn resume(&self) -> Result<(), MediaError> {
        self.paused.lock().unwrap().remove(&self.id);
        Ok(())
    }

    async fn layer_bitrates(&self) -> Result<Vec<u64>, MediaError> {
        Ok(self.rates.lock().unwrap().get(&self.id).cloned().unwrap_or_default())
    }
}

impl Drop for FakeProducer {
    fn drop(&mut self) {
        if let Ok(mut live) = self.live.lock() {
            live.remove(&self.id);
        }
        if let Ok(mut paused) = self.paused.lock() {
            paused.remove(&self.id);
        }
        if let Ok(mut closed) = self.closed.lock() {
            closed.insert(self.id.clone());
        }
    }
}

/// Fake consumer.
#[derive(Debug)]
pub struct FakeConsumer {
    id: String,
    kind: Kind,
    /// Whether `resume` was called.
    pub resumed: Arc<AtomicBool>,
    layers: Arc<FakeLayers>,
    registry: Arc<Mutex<HashMap<String, Arc<FakeLayers>>>>,
}

/// Like a closed mediasoup consumer, drops its layer watcher.
impl Drop for FakeConsumer {
    fn drop(&mut self) {
        if let Ok(mut registry) = self.registry.lock() {
            registry.remove(&self.id);
        }
        if let Ok(mut watcher) = self.layers.watcher.lock() {
            watcher.take();
        }
    }
}

impl crate::Consumer for FakeConsumer {
    fn info(&self) -> ConsumerInfo {
        ConsumerInfo { id: self.id.clone(), kind: self.kind, rtp_parameters: obj(json!({ "codecs": [] })) }
    }

    /// Like mediasoup, a consumer resumed after `pause` reports its layer
    /// again (the cap, or the top); the initial resume reports nothing.
    async fn resume(&self) -> Result<(), MediaError> {
        self.resumed.store(true, Ordering::Relaxed);
        self.layers.forwarding.store(true, Ordering::Relaxed);
        if self.layers.paused.swap(false, Ordering::Relaxed) {
            self.layers.fire(Some(self.layers.max.lock().unwrap().unwrap_or(2)));
        }
        Ok(())
    }

    async fn pause(&self) -> Result<(), MediaError> {
        self.layers.forwarding.store(false, Ordering::Relaxed);
        if !self.layers.paused.swap(true, Ordering::Relaxed) {
            self.layers.fire(None);
        }
        Ok(())
    }

    async fn set_priority(&self, priority: u8) -> Result<(), MediaError> {
        self.layers.priority.store(priority, Ordering::Relaxed);
        Ok(())
    }

    /// Records the cap and, like the SFU, switches to it.
    async fn set_max_layer(&self, layer: u8) -> Result<(), MediaError> {
        *self.layers.max.lock().unwrap() = Some(layer);
        if !self.layers.paused.load(Ordering::Relaxed) {
            self.layers.fire(Some(layer));
        }
        Ok(())
    }

    fn watch_layers(&self, watcher: crate::LayerWatcher) {
        *self.layers.watcher.lock().unwrap() = Some(watcher);
    }
}
