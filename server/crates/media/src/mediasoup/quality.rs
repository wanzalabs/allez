//! What mediasoup measures of a client's connection.

use std::sync::{Mutex, PoisonError};

use ::mediasoup::consumer::{ConsumerRtpStreamStat, WeakConsumer};
use ::mediasoup::types::data_structures::IceState;
use ::mediasoup::prelude::*;
use ::mediasoup::producer::WeakProducer;

use crate::{LinkStats, MediaError, StreamStats};

/// What a transport carries. Weak: closing a track stays its owner's to do.
#[derive(Debug, Default)]
pub(super) struct Carried(Mutex<(Vec<WeakProducer>, Vec<WeakConsumer>)>);

impl Carried {
    pub(super) fn sends(&self, producer: &Producer) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).0.push(producer.downgrade());
    }

    pub(super) fn receives(&self, consumer: &Consumer) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).1.push(consumer.downgrade());
    }

    /// Those still open; the others are forgotten.
    fn open(&self) -> (Vec<Producer>, Vec<Consumer>) {
        let mut carried = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        carried.0.retain(|p| p.upgrade().is_some_and(|p| !p.closed()));
        carried.1.retain(|c| c.upgrade().is_some_and(|c| !c.closed()));
        (carried.0.iter().filter_map(WeakProducer::upgrade).collect(), carried.1.iter().filter_map(WeakConsumer::upgrade).collect())
    }
}

pub(super) async fn link_stats(transport: &WebRtcTransport, carried: &Carried) -> Result<LinkStats, MediaError> {
    let failed = |e| MediaError::Engine(format!("transport stats: {e}"));
    let (producers, consumers) = carried.open();
    let mut streams = Vec::new();
    // The transport's average goes when nothing was measured for a second
    // or two; a stream keeps its last.
    let mut last_rtt = None::<f64>;
    let mut heard = |rtt: Option<f32>| last_rtt = last_rtt.max_by(rtt);
    // A track that closes meanwhile has no stats, and isn't missed.
    for p in producers {
        for s in p.get_stats().await.unwrap_or_default() {
            heard(s.round_trip_time);
            streams.push(stream(s.ssrc, s.kind, s.packet_count, s.packets_lost, s.byte_count, s.jitter));
        }
    }
    for c in consumers {
        for s in c.get_stats().await.unwrap_or_default() {
            // The publisher's side of it is that connection's to answer for.
            let ConsumerRtpStreamStat::Outbound(s) = s else { continue };
            heard(s.round_trip_time);
            streams.push(stream(s.ssrc, s.kind, s.packet_count, s.packets_lost, s.byte_count, s.jitter));
        }
    }
    let now = transport.get_stats().await.map_err(failed)?;
    let now = now.first();
    let rtt_ms = now.and_then(|s| s.round_trip_time).map(f64::from).or(last_rtt);
    Ok(LinkStats { rtt_ms, cut: now.is_some_and(|s| s.ice_state == IceState::Disconnected), streams })
}

fn stream(ssrc: u32, kind: MediaKind, packets: u64, lost: i32, bytes: u64, jitter: u32) -> StreamStats {
    // Opus counts time in 48 kHz, whatever it was recorded at.
    let jitter_ms = (kind == MediaKind::Audio).then(|| f64::from(jitter) / 48.0);
    StreamStats { id: ssrc.to_string(), packets, lost: u64::try_from(lost).unwrap_or(0), bytes, jitter_ms }
}

trait MaxBy {
    fn max_by(self, other: Option<f32>) -> Self;
}

impl MaxBy for Option<f64> {
    /// The larger; 0 is mediasoup's "not measured".
    fn max_by(self, other: Option<f32>) -> Self {
        match (self, other.map(f64::from).filter(|v| *v > 0.0)) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        }
    }
}
