//! Production adapter: mediasoup workers and routers.
//!
//! Build note: the mediasoup C++ worker needs Python >= 3.10 at build time;
//! set `PYTHON=/path/to/python3.10+` if the default `python3` is older.

use std::net::IpAddr;
use std::num::{NonZeroU16, NonZeroU32, NonZeroU8};
use std::ops::RangeInclusive;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use ::mediasoup::prelude::*;
use serde::{de::DeserializeOwned, Serialize};

use crate::placement::{Seat, Stream};
use crate::{ConsumerInfo, Direction, JsonObject, Kind, MediaEngine, MediaError, RoomMedia, TransportInfo};

mod data;
mod quality;
mod spread;
mod tap;
pub use tap::MsTap;
pub use data::{MsDataConsumer, MsDataProducer, MsDataSink, MsDataSource};

/// Where RTC sockets listen and what address clients are told to use.
#[derive(Debug, Clone)]
pub struct RtcNetwork {
    /// Local bind IP.
    pub listen_ip: IpAddr,
    /// Address advertised in ICE candidates (public IP / hostname).
    pub announced_address: Option<String>,
    /// UDP ports to choose from: each worker takes one.
    pub ports: RangeInclusive<u16>,
}

/// mediasoup engine: a pool of workers.
#[derive(Clone)]
pub struct MediasoupEngine(Arc<spread::Pool>);

impl std::fmt::Debug for MediasoupEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MediasoupEngine").field("workers", &self.0.len()).finish_non_exhaustive()
    }
}

impl MediasoupEngine {
    /// Start `worker_count` mediasoup workers (one per core is typical),
    /// each with one of `network`'s ports, which all its clients share.
    pub async fn start(worker_count: usize, network: RtcNetwork) -> Result<Self, MediaError> {
        Ok(Self(Arc::new(spread::Pool::start(worker_count, &network, crate::placement::FULL).await?)))
    }
}

impl MediaEngine for MediasoupEngine {
    type Room = MsRoom;

    async fn create_room(&self) -> Result<MsRoom, MediaError> {
        let spread = spread::Spread::new(self.0.clone()).await?;
        let router = &spread.home.router;
        let mut level_options = AudioLevelObserverOptions::default();
        level_options.max_entries = NonZeroU16::new(12).unwrap_or(NonZeroU16::MIN);
        level_options.threshold = -55;
        level_options.interval = 400;
        let levels = router.create_audio_level_observer(level_options).await.map_err(|e| MediaError::Engine(format!("audio level observer: {e}")))?;
        let dominant = router.create_active_speaker_observer(ActiveSpeakerObserverOptions::default()).await.map_err(|e| MediaError::Engine(format!("active speaker observer: {e}")))?;
        Ok(MsRoom { spread: Arc::new(spread), levels, dominant })
    }
}

/// Opus + VP8 for v0 (H.264 / VP9 / AV1 later).
fn codecs() -> Vec<RtpCodecCapability> {
    vec![
        RtpCodecCapability::Audio {
            mime_type: MimeTypeAudio::Opus,
            preferred_payload_type: None,
            clock_rate: NonZeroU32::new(48000).unwrap(),
            channels: NonZeroU8::new(2).unwrap(),
            parameters: RtpCodecParametersParameters::from([("useinbandfec", 1_u32.into())]),
            rtcp_feedback: vec![RtcpFeedback::TransportCc],
        },
        RtpCodecCapability::Video {
            mime_type: MimeTypeVideo::Vp8,
            preferred_payload_type: None,
            clock_rate: NonZeroU32::new(90000).unwrap(),
            parameters: RtpCodecParametersParameters::default(),
            rtcp_feedback: vec![RtcpFeedback::Nack, RtcpFeedback::NackPli, RtcpFeedback::CcmFir, RtcpFeedback::GoogRemb, RtcpFeedback::TransportCc],
        },
    ]
}

fn to_object<T: Serialize>(value: &T) -> JsonObject {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::Object(map)) => map,
        _ => JsonObject::new(),
    }
}

fn from_object<T: DeserializeOwned>(map: &JsonObject, what: &'static str) -> Result<T, MediaError> {
    serde_json::from_value(serde_json::Value::Object(map.clone())).map_err(|e| MediaError::Invalid { what, detail: e.to_string() })
}

/// A room's routers.
#[derive(Debug, Clone)]
pub struct MsRoom {
    spread: Arc<spread::Spread>,
    /// Who is speaking now (audio levels) and who has the floor.
    levels: AudioLevelObserver,
    dominant: ActiveSpeakerObserver,
}

impl RoomMedia for MsRoom {
    type DeviceCaps = RtpCapabilities;
    type Producer = MsProducer;
    type Consumer = MsConsumer;
    type Transport = MsTransport;
    type DataSource = MsDataSource;
    type DataSink = MsDataSink;
    type Tap = MsTap;

    fn capabilities(&self) -> JsonObject {
        to_object(&self.spread.home.router.rtp_capabilities())
    }

    fn parse_device_caps(&self, caps: &JsonObject) -> Result<RtpCapabilities, MediaError> {
        from_object(caps, "rtp_capabilities")
    }

    async fn create_data_source(&self, label: &str) -> Result<MsDataSource, MediaError> {
        data::create_source(&self.spread, label).await
    }

    async fn watch_data(&self, data_producer_id: &str, watcher: crate::DataWatcher) -> Result<MsDataSink, MediaError> {
        data::watch(&self.spread.home.direct, data_producer_id, watcher).await
    }

    fn watch_speakers(&self, watcher: crate::SpeakerWatcher) {
        let watcher = Arc::new(watcher);
        let w = watcher.clone();
        self.levels.on_volumes(move |volumes| w(crate::SpeakerUpdate::Speaking(volumes.iter().map(|v| v.producer.id().to_string()).collect()))).detach();
        let w = watcher.clone();
        self.levels.on_silence(move || w(crate::SpeakerUpdate::Speaking(vec![]))).detach();
        self.dominant.on_dominant_speaker(move |d| watcher(crate::SpeakerUpdate::Dominant(d.producer.id().to_string()))).detach();
    }

    async fn observe_audio(&self, producer_id: &str) -> Result<(), MediaError> {
        let id: ProducerId = producer_id.parse().map_err(|_| MediaError::NotFound(producer_id.to_owned()))?;
        let err = |e: ::mediasoup::worker::RequestError| MediaError::Engine(format!("observe audio: {e}"));
        self.levels.add_producer(RtpObserverAddProducerOptions::new(id)).await.map_err(err)?;
        self.dominant.add_producer(RtpObserverAddProducerOptions::new(id)).await.map_err(err)
    }

    async fn tap(&self, track_id: &str, rtp_port: u16) -> Result<MsTap, MediaError> {
        tap::tap(&self.spread.home.router, track_id, rtp_port).await
    }

    async fn create_transport(&self, direction: Direction, sctp: bool) -> Result<MsTransport, MediaError> {
        let (place, seat) = match direction {
            Direction::Send => self.spread.publisher(),
            Direction::Recv => self.spread.viewer().await?,
        };
        let mut options = WebRtcTransportOptions::new_with_server(self.spread.server(&place));
        options.enable_tcp = false;
        // mediasoup's default (600 kbps) starts simulcast viewers on a low
        // layer and makes them ramp up; 1 Mbps gives `r1` at once.
        options.initial_available_outgoing_bitrate = 1_000_000;
        options.enable_sctp = sctp;
        let transport = place.router.create_webrtc_transport(options).await.map_err(|e| MediaError::Engine(format!("create transport: {e}")))?;
        if direction == Direction::Recv {
            // Downlink estimate and probing, at debug level for
            // the bandwidth ladder.
            let id = transport.id();
            transport
                .on_trace(Arc::new(move |event| {
                    match event {
                        ::mediasoup::transport::TransportTraceEventData::Bwe { info, .. } => {
                            tracing::debug!(transport = %id, available = info.available_bitrate, desired = info.desired_bitrate, "bwe");
                        }
                        ::mediasoup::transport::TransportTraceEventData::Probation { .. } => tracing::trace!(transport = %id, "probation"),
                    }
                }))
                .detach();
            transport.enable_trace_event(vec![::mediasoup::transport::TransportTraceEventType::Bwe, ::mediasoup::transport::TransportTraceEventType::Probation]).await.map_err(|e| MediaError::Engine(format!("enable bwe trace: {e}")))?;
        }
        Ok(MsTransport { transport, spread: self.spread.clone(), place, seat, carried: quality::Carried::default() })
    }
}

/// One WebRTC transport.
pub struct MsTransport {
    transport: WebRtcTransport,
    spread: Arc<spread::Spread>,
    /// Which of the room's routers it's on, and its share of that worker.
    place: Arc<spread::Place>,
    seat: Arc<Seat>,
    /// What it carries, to measure.
    carried: quality::Carried,
}

impl std::fmt::Debug for MsTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MsTransport").field("transport", &self.transport).field("seat", &self.seat).finish_non_exhaustive()
    }
}

impl crate::Transport for MsTransport {
    type DeviceCaps = RtpCapabilities;
    type Producer = MsProducer;
    type Consumer = MsConsumer;
    type DataProducer = MsDataProducer;
    type DataConsumer = MsDataConsumer;

    fn info(&self) -> TransportInfo {
        TransportInfo {
            id: self.transport.id().to_string(),
            ice_parameters: to_object(self.transport.ice_parameters()),
            ice_candidates: self.transport.ice_candidates().iter().map(to_object).collect(),
            dtls_parameters: to_object(&self.transport.dtls_parameters()),
            sctp_parameters: self.transport.sctp_parameters().map(|p| to_object(&p)),
        }
    }

    async fn connect(&self, dtls_parameters: &JsonObject) -> Result<(), MediaError> {
        let dtls_parameters = from_object(dtls_parameters, "dtls_parameters")?;
        self.transport.connect(WebRtcTransportRemoteParameters { dtls_parameters }).await.map_err(|e| MediaError::Invalid { what: "dtls_parameters", detail: e.to_string() })
    }

    async fn produce(&self, kind: Kind, rtp_parameters: &JsonObject) -> Result<MsProducer, MediaError> {
        let kind = match kind {
            Kind::Audio => MediaKind::Audio,
            Kind::Video => MediaKind::Video,
        };
        let rtp_parameters: RtpParameters = from_object(rtp_parameters, "rtp_parameters")?;
        let producer = self.transport.produce(ProducerOptions::new(kind, rtp_parameters)).await.map_err(|e| MediaError::Invalid { what: "rtp_parameters", detail: e.to_string() })?;
        tracing::debug!(producer = %producer.id(), r#type = ?producer.r#type(), "produced");
        self.carried.sends(&producer);
        self.spread.published.fetch_add(1, Ordering::Relaxed);
        Ok(MsProducer(producer, self.spread.published.clone()))
    }

    async fn consume(&self, track_id: &str, caps: &RtpCapabilities) -> Result<MsConsumer, MediaError> {
        let producer_id: ProducerId = track_id.parse().map_err(|_| MediaError::NotFound(track_id.to_owned()))?;
        self.spread.bring_track(&self.place, producer_id).await?;
        if !self.place.router.can_consume(&producer_id, caps) {
            return Err(MediaError::CannotConsume);
        }
        let mut options = ConsumerOptions::new(producer_id, caps.clone());
        options.paused = true;
        let consumer = self.transport.consume(options).await.map_err(|e| MediaError::Engine(format!("consume: {e}")))?;
        self.carried.receives(&consumer);
        Ok(MsConsumer(consumer, self.seat.stream()))
    }

    fn watch_bandwidth(&self, watcher: crate::BandwidthWatcher) {
        // The Bwe trace is enabled when recv transports are created.
        self.transport
            .on_trace(Arc::new(move |event| {
                if let ::mediasoup::transport::TransportTraceEventData::Bwe { info, .. } = event {
                    watcher(info.available_bitrate);
                }
            }))
            .detach();
    }

    async fn set_min_outgoing_bitrate(&self, bps: u64) -> Result<(), MediaError> {
        self.transport.set_min_outgoing_bitrate(bps).await.map_err(|e| MediaError::Engine(format!("min outgoing bitrate: {e}")))
    }

    async fn bytes_sent(&self) -> Result<u64, MediaError> {
        let stats = self.transport.get_stats().await.map_err(|e| MediaError::Engine(format!("transport stats: {e}")))?;
        Ok(stats.iter().map(|s| s.bytes_sent).sum())
    }

    async fn link_stats(&self) -> Result<crate::LinkStats, MediaError> {
        quality::link_stats(&self.transport, &self.carried).await
    }

    async fn produce_data(&self, sctp_stream_parameters: &JsonObject, label: &str) -> Result<MsDataProducer, MediaError> {
        data::produce(&self.transport, sctp_stream_parameters, label).await
    }

    async fn consume_data(&self, data_producer_id: &str, reliable: bool, subchannel: u16) -> Result<MsDataConsumer, MediaError> {
        let id = self.spread.bring_topic(&self.place, data::id(data_producer_id)?).await?;
        data::consume(&self.transport, id, reliable, subchannel).await
    }
}

/// A mediasoup producer. Dropping it closes it.
#[derive(Debug)]
pub struct MsProducer(Producer, Arc<AtomicUsize>);

impl Drop for MsProducer {
    fn drop(&mut self) {
        self.1.fetch_sub(1, Ordering::Relaxed);
    }
}

impl crate::Producer for MsProducer {
    fn id(&self) -> String {
        self.0.id().to_string()
    }

    async fn pause(&self) -> Result<(), MediaError> {
        self.0.pause().await.map_err(|e| MediaError::Engine(format!("pause: {e}")))
    }

    async fn resume(&self) -> Result<(), MediaError> {
        self.0.resume().await.map_err(|e| MediaError::Engine(format!("resume: {e}")))
    }

    async fn layer_bitrates(&self) -> Result<Vec<u64>, MediaError> {
        let stats = self.0.get_stats().await.map_err(|e| MediaError::Engine(format!("producer stats: {e}")))?;
        let mut rates = Vec::new();
        for s in stats {
            let Some(layer) = s.rid.as_deref().and_then(|r| r.strip_prefix('r')).and_then(|n| n.parse::<usize>().ok()) else { continue };
            if rates.len() <= layer {
                rates.resize(layer + 1, 0);
            }
            rates[layer] = s.bitrate;
        }
        Ok(rates)
    }
}

/// A mediasoup consumer. Dropping it closes it.
#[derive(Debug)]
pub struct MsConsumer(Consumer, #[allow(dead_code)] Stream);

impl crate::Consumer for MsConsumer {
    fn info(&self) -> ConsumerInfo {
        ConsumerInfo { id: self.0.id().to_string(), kind: if self.0.kind() == MediaKind::Audio { Kind::Audio } else { Kind::Video }, rtp_parameters: to_object(self.0.rtp_parameters()) }
    }

    async fn resume(&self) -> Result<(), MediaError> {
        self.0.resume().await.map_err(|e| MediaError::Engine(format!("resume: {e}")))
    }

    async fn pause(&self) -> Result<(), MediaError> {
        self.0.pause().await.map_err(|e| MediaError::Engine(format!("pause: {e}")))
    }

    async fn set_priority(&self, priority: u8) -> Result<(), MediaError> {
        self.0.set_priority(priority).await.map_err(|e| MediaError::Engine(format!("set priority: {e}")))
    }

    async fn set_max_layer(&self, layer: u8) -> Result<(), MediaError> {
        if self.0.r#type() != ::mediasoup::consumer::ConsumerType::Simulcast {
            return Ok(());
        }
        self.0.set_preferred_layers(ConsumerLayers { spatial_layer: layer, temporal_layer: None }).await.map_err(|e| MediaError::Engine(format!("set preferred layers: {e}")))
    }

    fn watch_layers(&self, watcher: crate::LayerWatcher) {
        // Detached: the handler lives as long as the consumer.
        self.0.on_layers_change(move |layers| watcher(layers.map(|l| l.spatial_layer))).detach();
    }
}
