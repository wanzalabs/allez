//! The data router: per topic, who publishes and who
//! receives, the newest / queued / recent samples, and batches at the
//! topic's output rate.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::time::Duration;

use allez_domain as dom;
use allez_media::{DataSource as _, RoomMedia};
use tokio::time::Instant;

mod server;

use super::RoomActor;
use crate::error::EngineError;
use crate::wire::data::{self as wd, Sample};

/// How often due batches are checked.
pub(super) const FLUSH_EVERY: Duration = Duration::from_millis(20);

/// `event` samples kept per topic for late joiners.
const EVENTS_KEPT: usize = 20;

/// Most queued `every` samples per publisher between batches.
const QUEUE_MAX: usize = 1_000;

/// A publisher's input bucket: `rate_in_hz`, bursting one second's worth.
#[derive(Debug)]
struct Bucket {
    tokens: f64,
    rate: f64,
    burst: f64,
    last: Instant,
}

impl Bucket {
    fn new(rate: f64, now: Instant) -> Self {
        let burst = rate.max(1.0);
        Self { tokens: burst, rate, burst, last: now }
    }

    fn take(&mut self, now: Instant) -> bool {
        self.tokens = (self.tokens + (now - self.last).as_secs_f64() * self.rate).min(self.burst);
        self.last = now;
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

#[derive(Debug)]
struct Publisher {
    track_id: String,
    bucket: Bucket,
    /// Newest sample (`latest`), and whether it is new since the last batch.
    latest: Option<Sample>,
    fresh: bool,
    /// Queued samples (`every`).
    queue: Vec<Sample>,
    dropped: u64,
}

#[derive(Debug, Default)]
struct Topic {
    publishers: HashMap<dom::UserId, Publisher>,
    /// Subscriber → over a data channel (`true`) or the WebSocket.
    subscribers: HashMap<dom::UserId, bool>,
    /// Recent samples (`event`).
    events: VecDeque<Sample>,
    next_batch: Option<Instant>,
    /// The aggregate frame last sent (only changes are sent).
    last_agg: Option<ciborium::Value>,
    /// The server's sample sequence (Server API).
    server_seq: u32,
}

/// The server's publisher key: no user id has a space.
fn server_key() -> dom::UserId {
    dom::UserId::new("Allez server".to_owned())
}

/// How far before its arrival a sample's capture time may be (else the
/// arrival time is used).
const TS_BEFORE_MS: u64 = 10_000;

/// How far after its arrival a sample's capture time may be (clocks agree
/// to within this after sync).
const TS_AFTER_MS: u64 = 1_000;

/// All topics of a room, by `topic_id`.
#[derive(Debug, Default)]
pub(super) struct DataRouter(HashMap<u16, Topic>);

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

impl<R: RoomMedia> RoomActor<R> {
    /// One room-side data producer per declared topic, for data channel
    /// subscribers. A topic without one is WebSocket-only.
    pub(super) async fn open_data_sources(&mut self) {
        for (i, topic) in self.room.policy.data.topics().iter().enumerate() {
            let Ok(id) = u16::try_from(i) else { continue };
            match self.media.create_data_source(&topic.name).await {
                Ok(source) => {
                    self.data_sources.insert(id, source);
                }
                Err(e) => tracing::warn!(topic = %topic.name, error = %e, "no data source; WebSocket only"),
            }
        }
    }

    fn topic_decl(&self, name: &str) -> Result<(u16, dom::DataTopic), EngineError> {
        self.room.policy.data.topic(name).map(|(id, t)| (id, t.clone())).ok_or_else(|| EngineError::BadRequest(format!("unknown data topic {name}")))
    }

    fn participant(&self, user_id: &dom::UserId) -> Result<&dom::Participant, EngineError> {
        self.room.participants.get(user_id).ok_or(EngineError::NotJoined)
    }

    /// Whether `user_id` may receive `topic`'s samples now.
    fn may_receive(&self, user_id: &dom::UserId, topic: &dom::DataTopic) -> bool {
        self.room.participants.get(user_id).is_some_and(|p| p.caps.has(&dom::Capability::Subscribe) && topic.fanout.allows(p.role))
    }

    /// Whether `user_id` may subscribe: to receive samples, or (with
    /// `fanout: none`) the topic's aggregates only.
    fn may_subscribe(&self, user_id: &dom::UserId, topic: &dom::DataTopic) -> bool {
        self.may_receive(user_id, topic) || (topic.fanout == dom::Fanout::None && topic.has_aggregates() && self.room.participants.get(user_id).is_some_and(|p| p.caps.has(&dom::Capability::Subscribe)))
    }

    /// `data.open`: start publishing `topic`; returns `(track_id, topic_id)`.
    pub(super) fn data_open(&mut self, user_id: &dom::UserId, name: &str) -> Result<(String, u16), EngineError> {
        let (id, decl) = self.topic_decl(name)?;
        if !self.participant(user_id)?.caps.has(&dom::Capability::PublishData(name.to_owned())) {
            return Err(EngineError::Forbidden(format!("publish:data:{name}")));
        }
        let publishers = &mut self.data.0.entry(id).or_default().publishers;
        let publisher = publishers.entry(user_id.clone()).or_insert_with(|| Publisher {
            track_id: format!("d_{}", uuid::Uuid::new_v4().simple()),
            bucket: Bucket::new(decl.rate_in_hz(), Instant::now()),
            latest: None,
            fresh: false,
            queue: Vec::new(),
            dropped: 0,
        });
        tracing::debug!(user = %user_id, topic = name, "data open");
        Ok((publisher.track_id.clone(), id))
    }

    /// `data.close`: stop publishing; its newest sample goes.
    pub(super) fn data_close(&mut self, user_id: &dom::UserId, name: &str) -> Result<(), EngineError> {
        let (id, _) = self.topic_decl(name)?;
        if let Some(t) = self.data.0.get_mut(&id) {
            t.publishers.remove(user_id);
        }
        Ok(())
    }

    /// `data.send`: route base64 CBOR sample frames.
    pub(super) fn data_send(&mut self, user_id: &dom::UserId, name: &str, frames: &[String]) -> Result<(), EngineError> {
        let (id, decl) = self.topic_decl(name)?;
        let mut decoded = Vec::with_capacity(frames.len());
        for f in frames {
            decoded.push(wd::decode_sample(f, id, decl.max_bytes).map_err(|e| EngineError::BadRequest(format!("data sample: {e:?}")))?);
        }
        self.route(user_id, name, id, &decl, decoded)
    }

    /// One message from a publisher's data channel. Bad frames are dropped
    /// (there is no request to answer).
    pub(super) fn data_in(&mut self, user_id: &dom::UserId, name: &str, frame: &[u8]) {
        let Ok((id, decl)) = self.topic_decl(name) else { return };
        match wd::decode_sample_bytes(frame, id, decl.max_bytes) {
            Ok(sample) => {
                if let Err(e) = self.route(user_id, name, id, &decl, vec![sample]) {
                    tracing::debug!(user = %user_id, topic = name, error = %e, "data channel sample refused");
                }
            }
            Err(e) => tracing::debug!(user = %user_id, topic = name, error = ?e, "bad data channel sample"),
        }
    }

    fn route(&mut self, user_id: &dom::UserId, name: &str, id: u16, decl: &dom::DataTopic, decoded: Vec<wd::Decoded>) -> Result<(), EngineError> {
        let owner = if *user_id == server_key() { dom::SERVER_IDX } else { self.participant(user_id)?.idx };
        if let Some(schema) = &decl.schema {
            for (_, _, payload) in &decoded {
                wd::validate(payload, schema).map_err(|e| EngineError::BadRequest(format!("data sample: {e:?}")))?;
            }
        }
        let now = Instant::now();
        // Recorded as accepted, whoever receives it.
        let record = decl.record && self.records_data();
        let mut recorded = vec![];
        let topic = self.data.0.entry(id).or_default();
        let publisher = topic.publishers.get_mut(user_id).ok_or_else(|| EngineError::BadRequest(format!("data topic {name} not open")))?;
        let mut now_out = vec![];
        // `rate_out_hz: 0` means immediate (room schema): a `latest` topic
        // without a batch rate sends each publisher's newest at once.
        let latest_now = decl.delivery == dom::Delivery::Latest && decl.batch_every().is_none();
        let mut fresh_latest = false;
        for (seq, captured, payload) in decoded {
            if !publisher.bucket.take(now) {
                publisher.dropped += 1;
                tracing::debug!(user = %user_id, topic = name, dropped = publisher.dropped, "over rate_in; dropped");
                continue;
            }
            // The sender's capture time (server time), unless it is
            // implausible: then when it arrived.
            let arrived = now_ms();
            let ts = if captured + TS_BEFORE_MS >= arrived && captured <= arrived + TS_AFTER_MS { captured } else { arrived };
            if record {
                recorded.push((seq, ts, payload.clone()));
            }
            let sample = Sample { owner, seq, ts, payload };
            match decl.delivery {
                dom::Delivery::Latest => {
                    publisher.latest = Some(sample);
                    publisher.fresh = !latest_now;
                    fresh_latest = true;
                }
                dom::Delivery::Every if decl.batch_every().is_some() => {
                    if publisher.queue.len() < QUEUE_MAX {
                        publisher.queue.push(sample);
                    }
                }
                dom::Delivery::Every => now_out.push(sample),
                dom::Delivery::Event => {
                    topic.events.push_back(sample.clone());
                    if topic.events.len() > EVENTS_KEPT {
                        topic.events.pop_front();
                    }
                    now_out.push(sample);
                }
            }
        }
        if latest_now && fresh_latest {
            now_out.extend(publisher.latest.clone());
        }
        if !now_out.is_empty() {
            self.send_batch(id, decl, &now_out);
            if latest_now && decl.has_aggregates() {
                self.send_aggregates(id, decl);
            }
        }
        if !recorded.is_empty() {
            let label = if owner == dom::SERVER_IDX { dom::UserId::new("server".to_owned()) } else { user_id.clone() };
            self.record_samples(name, &label, &recorded);
        }
        Ok(())
    }

    /// `data.subscribe`, over a data channel if `channel`; returns the
    /// `topic_id`, and for a channel what to consume: the topic's data
    /// source, reliable or not, and the subscriber's subchannel (its idx).
    pub(super) fn data_subscribe(&mut self, user_id: &dom::UserId, name: &str, channel: bool) -> Result<(u16, Option<super::handle::ChannelConsume>), EngineError> {
        let (id, decl) = self.topic_decl(name)?;
        if !self.may_subscribe(user_id, &decl) {
            return Err(EngineError::Forbidden(format!("data topic {name}")));
        }
        let consume = if channel {
            let source = self.data_sources.get(&id).ok_or_else(|| EngineError::Media(allez_media::MediaError::Engine(format!("no data source for {name}"))))?;
            Some((source.id(), decl.delivery != dom::Delivery::Latest, self.participant(user_id)?.idx))
        } else {
            None
        };
        self.data.0.entry(id).or_default().subscribers.insert(user_id.clone(), channel);
        Ok((id, consume))
    }

    /// `data.unsubscribe`.
    pub(super) fn data_unsubscribe(&mut self, user_id: &dom::UserId, name: &str) -> Result<(), EngineError> {
        let (id, _) = self.topic_decl(name)?;
        if let Some(t) = self.data.0.get_mut(&id) {
            t.subscribers.remove(user_id);
        }
        Ok(())
    }

    /// Whether any topic may have a batch due.
    pub(super) fn data_active(&self) -> bool {
        self.data.0.values().any(|t| !t.publishers.is_empty())
    }

    /// Send every batch that is due.
    pub(super) fn data_flush(&mut self) {
        let now = Instant::now();
        let topics: Vec<dom::DataTopic> = self.room.policy.data.topics().to_vec();
        for (i, decl) in topics.iter().enumerate() {
            let (Ok(id), Some(every)) = (u16::try_from(i), decl.batch_every()) else { continue };
            let Some(topic) = self.data.0.get_mut(&id) else { continue };
            if topic.next_batch.is_some_and(|t| now < t) {
                continue;
            }
            topic.next_batch = Some(now + every);
            let mut out = vec![];
            for p in topic.publishers.values_mut() {
                match decl.delivery {
                    dom::Delivery::Latest if p.fresh => {
                        p.fresh = false;
                        out.extend(p.latest.clone());
                    }
                    dom::Delivery::Every => out.append(&mut p.queue),
                    _ => {}
                }
            }
            if !out.is_empty() {
                out.sort_by_key(|s| (s.owner, s.seq));
                self.send_batch(id, decl, &out);
                if decl.has_aggregates() {
                    self.send_aggregates(id, decl);
                }
            }
        }
    }

    /// One batch to every subscriber allowed now: a `data.batch` frame per
    /// WebSocket subscriber, and one data channel send addressed to the
    /// channel subscribers' subchannels.
    fn send_batch(&mut self, id: u16, decl: &dom::DataTopic, samples: &[Sample]) {
        self.deliver(id, decl, &wd::batch_bytes(id, now_ms(), samples), false);
    }

    /// Send one frame (CBOR bytes) to the topic's subscribers: samples to
    /// those who may receive them, aggregates (`aggregates`) to everyone
    /// subscribed.
    fn deliver(&mut self, id: u16, decl: &dom::DataTopic, bytes: &[u8], aggregates: bool) {
        let Some(topic) = self.data.0.get(&id) else { return };
        let (mut ws, mut channel) = (vec![], vec![]);
        for (user, &via_channel) in &topic.subscribers {
            let allowed = if aggregates { self.may_subscribe(user, decl) } else { self.may_receive(user, decl) };
            if !self.members.contains_key(user) || !allowed {
                continue;
            }
            if via_channel {
                channel.extend(self.room.participants.get(user).map(|p| p.idx));
            } else {
                ws.push(user.clone());
            }
        }
        if !channel.is_empty() {
            if let Some(source) = self.data_sources.get(&id) {
                if let Err(e) = source.send(bytes.to_vec(), channel) {
                    tracing::warn!(topic = %decl.name, error = %e, "data channel send failed");
                }
            }
        }
        if !ws.is_empty() {
            use base64::Engine as _;
            let frame = crate::wire::data::batch_frame(&decl.name, base64::engine::general_purpose::STANDARD.encode(bytes));
            self.broadcast(&frame, Some(&ws));
        }
    }

    /// The topic's aggregates over each publisher's newest sample, sent
    /// when they changed.
    fn send_aggregates(&mut self, id: u16, decl: &dom::DataTopic) {
        let Some(topic) = self.data.0.get_mut(&id) else { return };
        let latest: Vec<&Sample> = topic.publishers.values().filter_map(|p| p.latest.as_ref()).collect();
        let values = wd::aggregates(&decl.aggregates, &latest);
        if topic.last_agg.as_ref() == Some(&values) {
            return;
        }
        topic.last_agg = Some(values.clone());
        self.deliver(id, decl, &wd::agg_bytes(id, now_ms(), &values), true);
    }

    /// Someone left: their publishing and subscriptions go.
    pub(super) fn data_on_event(&mut self, event: &dom::Event) {
        if let dom::Event::ParticipantLeft { user_id, .. } = event {
            for t in self.data.0.values_mut() {
                t.publishers.remove(user_id);
                t.subscribers.remove(user_id);
            }
        }
    }

    /// `snapshot.data` for a joiner: per receivable topic, a batch frame of
    /// the newest sample per publisher (`latest`) or the recent ones
    /// (`event`).
    pub(super) fn data_snapshot(&self, user_id: &dom::UserId) -> Option<BTreeMap<String, String>> {
        let mut out = BTreeMap::new();
        for (i, decl) in self.room.policy.data.topics().iter().enumerate() {
            let Ok(id) = u16::try_from(i) else { continue };
            let Some(topic) = self.data.0.get(&id) else { continue };
            if !self.may_receive(user_id, decl) {
                continue;
            }
            let mut samples: Vec<Sample> = match decl.delivery {
                dom::Delivery::Latest => topic.publishers.values().filter_map(|p| p.latest.clone()).collect(),
                dom::Delivery::Event => topic.events.iter().cloned().collect(),
                dom::Delivery::Every => vec![],
            };
            if samples.is_empty() {
                continue;
            }
            samples.sort_by_key(|s| (s.owner, s.seq));
            out.insert(decl.name.clone(), wd::batch(id, now_ms(), &samples));
        }
        (!out.is_empty()).then_some(out)
    }
}
