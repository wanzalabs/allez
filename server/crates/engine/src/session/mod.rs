//! `Session`: one per client connection.
//!
//! Owns the connection's WebRTC transports and consumers, enforces "join
//! first", turns requests into room commands / media calls, and writes
//! replies. Transport-agnostic: it reads text frames from a channel and writes
//! [`Outbound`] items, so the axum server and the tests drive it the same way.
//!
//! Lifecycle: a connection that ends without `room.leave` is a
//! *disconnect* (the room keeps the participant for the grace period); an
//! expired token is a *leave*; a close requested by the room (replaced, slow)
//! needs no further room message.

mod collab;
mod data;
mod ladder;
mod unstick;
pub use ladder::LadderConfig;
pub use unstick::TrialConfig;
mod layers;
mod moderation;
mod quality;
mod rate;
mod requests;
mod roles;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use allez_auth::TokenVerifier;
use allez_domain as dom;
use allez_media::{MediaEngine, RoomMedia};
use tokio::sync::mpsc;
use tokio::time::{sleep_until, timeout_at, Instant};

use crate::registry::RoomRegistry;
use crate::room_actor::{CloseRequest, RoomCommand, RoomHandle};
use crate::EngineConfig;

/// Something to write to the client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outbound {
    /// A text frame (one envelope).
    Frame(String),
    /// Close the connection with a protocol close code.
    Close(u16, String),
}

type MediaOf<E> = <E as MediaEngine>::Room;

pub(crate) struct Membership<R: RoomMedia> {
    room: RoomHandle<R>,
    user_id: dom::UserId,
    device_caps: Option<R::DeviceCaps>,
    transports: HashMap<String, R::Transport>,
    consumers: HashMap<String, layers::Subscription<R::Consumer>>,
    /// The recv transport (trial-up floors go on it).
    recv: Option<String>,
    /// Topic → this connection's data channel publisher, and the room's
    /// watch on it.
    data_producers: HashMap<String, (<R::Transport as allez_media::Transport>::DataProducer, R::DataSink)>,
    /// Topic → this connection's data channel subscription.
    data_consumers: HashMap<String, <R::Transport as allez_media::Transport>::DataConsumer>,
    /// Transport → bytes sent already reported to the room (metering).
    reported: HashMap<String, u64>,
}

/// When the current token expires, and whether we already warned.
#[derive(Debug, Clone, Copy)]
struct Expiry {
    at: Instant,
    warn_at: Instant,
    warned: bool,
}

impl Expiry {
    fn from_unix(exp: u64, warning: Duration) -> Self {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let at = Instant::now() + Duration::from_secs(exp.saturating_sub(now));
        Self { at, warn_at: at.checked_sub(warning).unwrap_or(at), warned: false }
    }
}

pub(crate) struct Session<E: MediaEngine, V: TokenVerifier> {
    registry: RoomRegistry<E>,
    verifier: Arc<V>,
    config: EngineConfig,
    connection: u64,
    /// The connection's single ordered output: our replies, room events
    /// (the room holds a clone) and the final close all go through it.
    outbox: mpsc::Sender<Outbound>,
    close: mpsc::Sender<CloseRequest>,
    joined: Option<Membership<MediaOf<E>>>,
    expiry: Option<Expiry>,
    left: bool,
    /// The client speaks another protocol version.
    unsupported: bool,
    limiter: rate::RateLimiter,
    /// Frames to send after the current reply (mute reminders after join).
    after_reply: Vec<String>,
    /// This viewer's bandwidth level.
    ladder: ladder::LevelControl,
    /// Trial-up off low layers.
    unstick: unstick::Unstick,
    /// The ladder's priority track (consumer id).
    priority: Option<String>,
    /// The level last sent in `subscription.level`.
    sent_level: u8,
    /// How the connection does.
    quality: quality::Quality,
    /// Downlink estimates from this connection's recv transport.
    bandwidth: mpsc::UnboundedSender<u64>,
}

/// Why the connection ended.
enum End {
    /// The client closed the socket (or it broke).
    SocketClosed,
    /// Nothing received for `silence_timeout`.
    Silent,
    /// The token expired without renewal.
    Expired,
    /// The client sent `room.leave`.
    Left,
    /// The client speaks another protocol version.
    Unsupported,
    /// The room asked us to close (replaced, slow consumer).
    ClosedByRoom(CloseRequest),
}

/// How often a connection reports its bytes to the room.
const USAGE_EVERY: std::time::Duration = std::time::Duration::from_secs(10);

pub(crate) async fn run<E: MediaEngine, V: TokenVerifier>(
    registry: RoomRegistry<E>,
    verifier: Arc<V>,
    config: EngineConfig,
    connection: u64,
    mut inbound: mpsc::Receiver<String>,
    outbound: mpsc::Sender<Outbound>,
) {
    let (close, mut close_rx) = mpsc::channel::<CloseRequest>(1);
    let silence = config.silence_timeout;
    let (bandwidth, mut estimates) = mpsc::unbounded_channel::<u64>();
    let ladder = ladder::LevelControl::new(config.ladder);
    let unstick = unstick::Unstick::new(config.ladder.trial);
    let mut tick = tokio::time::interval(config.ladder.tick);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut usage = tokio::time::interval(USAGE_EVERY);
    usage.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut quality = tokio::time::interval_at(Instant::now() + config.quality_every, config.quality_every);
    quality.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let measured = config.events.quality.is_some();
    let mut s = Session::<E, V> {
        registry,
        verifier,
        config,
        connection,
        outbox: outbound,
        close,
        joined: None,
        expiry: None,
        left: false,
        unsupported: false,
        limiter: rate::RateLimiter::default(),
        after_reply: Vec::new(),
        ladder,
        unstick,
        priority: None,
        sent_level: 0,
        quality: quality::Quality::default(),
        bandwidth,
    };

    let mut last_seen = Instant::now();
    let end = loop {
        let expiry = s.expiry;
        tokio::select! {
            Some(request) = close_rx.recv() => break End::ClosedByRoom(request),
            Some(bps) = estimates.recv() => s.ladder.on_estimate(bps),
            _ = tick.tick(), if s.joined.is_some() => s.ladder_tick().await,
            _ = usage.tick(), if s.joined.is_some() => s.report_usage().await,
            _ = quality.tick(), if measured && s.joined.is_some() => s.measure_quality(last_seen, false).await,
            text = timeout_at(last_seen + silence, inbound.recv()) => match text {
                Err(_) => break End::Silent,
                Ok(None) => break End::SocketClosed,
                Ok(Some(text)) => {
                    last_seen = Instant::now();
                    s.on_text(&text).await;
                    if s.left {
                        break End::Left;
                    }
                    if s.unsupported {
                        break End::Unsupported;
                    }
                }
            },
            () = async { sleep_until(expiry.map_or_else(Instant::now, |e| e.warn_at)).await }, if expiry.is_some_and(|e| !e.warned) => {
                s.warn_expiring().await;
            }
            () = async { sleep_until(expiry.map_or_else(Instant::now, |e| e.at)).await }, if expiry.is_some() => break End::Expired,
        }
    };
    if measured {
        s.measure_quality(last_seen, true).await;
    }
    s.finish(end).await;
}

impl<E: MediaEngine, V: TokenVerifier> Session<E, V> {
    async fn reply(&self, frame: String) {
        let _ = self.outbox.send(Outbound::Frame(frame)).await;
    }

    /// Tell the room how many bytes this connection's transports sent
    /// since the last report (metering).
    async fn report_usage(&mut self) {
        let Some(m) = self.joined.as_mut() else { return };
        let mut delta = 0;
        for (id, t) in &m.transports {
            let Ok(now) = allez_media::Transport::bytes_sent(t).await else { continue };
            let last = m.reported.insert(id.clone(), now).unwrap_or(0);
            delta += now.saturating_sub(last);
        }
        if delta > 0 {
            m.room.tell(RoomCommand::Usage { bytes: delta }).await;
        }
    }

    async fn finish(&mut self, end: End) {
        self.report_usage().await;
        let close = |code: u16, reason: &str| Outbound::Close(code, reason.to_owned());
        let (room_message, close_frame) = match end {
            End::SocketClosed => (Some(None), None),
            End::Silent => (Some(None), Some(close(4008, "keepalive timeout"))),
            End::Expired => (Some(Some(dom::LeaveReason::Timeout)), Some(close(4001, "token expired"))),
            End::Unsupported => (Some(None), Some(close(4400, "unsupported protocol version"))),
            End::Left => (None, Some(close(4000, "left"))),
            End::ClosedByRoom((code, reason)) => (None, Some(close(code, reason))),
        };
        if let (Some(leave_reason), Some(m)) = (room_message, self.joined.as_ref()) {
            let (user_id, connection) = (m.user_id.clone(), self.connection);
            let command = match leave_reason {
                None => RoomCommand::Disconnect { user_id, connection },
                Some(reason) => RoomCommand::Leave { user_id, reason, connection: Some(connection) },
            };
            m.room.tell(command).await;
        }
        if let Some(frame) = close_frame {
            let _ = self.outbox.send(frame).await;
        }
        if let Some(m) = self.joined.take() {
            tracing::info!(room = %m.room.id, user = %m.user_id, connection = self.connection, "connection ended");
            // Dropping `m` closes this connection's consumers and transports.
        }
    }
}
