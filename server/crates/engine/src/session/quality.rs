//! Connection quality, as the server sees it: every
//! `quality_every`, what this connection's transports lost, how long packets
//! took, and a verdict. The room gets them a few at a time.

use std::collections::HashMap;
use std::time::Duration;

use allez_media::{LinkStats, MediaEngine, Transport};
use tokio::time::Instant;

use crate::events::{Grade, QualitySample, Reason, Way};
use crate::room_actor::RoomCommand;

/// Windows sent together: with 10 s each, once a minute.
const TOGETHER: usize = 6;

/// Clients ping every 5 s. Quiet for this long, one is missing and late.
const QUIET: Duration = Duration::from_secs(8);

/// Fewer packets than this say nothing about loss.
const ENOUGH_PACKETS: u64 = 50;

/// This many seconds without video are felt.
const NO_VIDEO_TICKS: u32 = 3;

/// A shorter window than this isn't worth a verdict.
const SHORTEST_MS: u64 = 1000;

/// From where a measure makes a window `Good`, and from where `Poor`. Loss
/// and round trip as in the Studio's stream health.
const LOSS: (f64, f64) = (0.02, 0.05);
const ROUND_TRIP_MS: (f64, f64) = (200.0, 400.0);
const JITTER_MS: (f64, f64) = (30.0, 100.0);

/// What a stream had counted: packets, lost, bytes.
type Counts = (u64, u64, u64);

#[derive(Debug, Default)]
pub(super) struct Quality {
    /// The current window's start (server ms); 0: none yet.
    since: u64,
    /// (transport, stream) → its counts at the last window's end.
    seen: HashMap<(String, String), Counts>,
    /// Seconds of the current window: all, without video for lack of
    /// bandwidth, and with less video than it should be.
    ticks: (u32, u32, u32),
    waiting: Vec<QualitySample>,
}

impl Quality {
    /// They're in: the first window begins.
    pub(super) fn start(&mut self) {
        self.since = crate::wire::now_ms();
    }

    /// The ladder looked, as it does every second.
    pub(super) fn tick(&mut self, no_video: bool, less_video: bool) {
        self.ticks.0 += 1;
        self.ticks.1 += u32::from(no_video);
        self.ticks.2 += u32::from(less_video);
    }

    /// Close the window at `now_ms`. `links`: every transport, and whether
    /// it's the one the client receives on. None if there was nothing to
    /// measure.
    fn close(&mut self, now_ms: u64, quiet: bool, links: Vec<(String, bool, LinkStats)>) -> Option<QualitySample> {
        let from_ms = std::mem::replace(&mut self.since, now_ms);
        let (ticks, no_video, less_video) = std::mem::take(&mut self.ticks);
        let length = now_ms.saturating_sub(from_ms);
        let cut = links.iter().any(|(_, _, l)| l.cut && !l.streams.is_empty());
        let rtt_ms = links.iter().filter_map(|(_, _, l)| l.rtt_ms).reduce(f64::max);
        let mut ways = [None, None];
        let mut seen = HashMap::new();
        for (id, down, link) in links {
            let mut sum: Counts = (0, 0, 0);
            let mut jitter = None::<f64>;
            for s in link.streams {
                let key = (id.clone(), s.id);
                let before = self.seen.get(&key).copied().unwrap_or_default();
                let new = (s.packets.saturating_sub(before.0), s.lost.saturating_sub(before.1), s.bytes.saturating_sub(before.2));
                sum = (sum.0 + new.0, sum.1 + new.1, sum.2 + new.2);
                if new.0 > 0 {
                    jitter = s.jitter_ms.into_iter().chain(jitter).reduce(f64::max);
                }
                seen.insert(key, (s.packets, s.lost, s.bytes));
            }
            if sum.0 + sum.1 > 0 {
                ways[usize::from(down)] = Some(way(sum, jitter, down, length));
            }
        }
        self.seen = seen;
        if from_ms == 0 || length < SHORTEST_MS {
            return None;
        }
        let [up, down] = ways;
        // No media and no video for lack of bandwidth is the worst of it.
        if !quiet && !cut && no_video < NO_VIDEO_TICKS && up.is_none() && down.is_none() {
            return None;
        }
        // A lower layer is felt only if it lasts.
        let video = if no_video >= NO_VIDEO_TICKS { Grade::Poor } else if ticks > 0 && less_video * 2 >= ticks { Grade::Good } else { Grade::Excellent };
        let loss = |w: &Option<Way>| w.as_ref().and_then(|w| w.loss);
        let jitter = |w: &Option<Way>| w.as_ref().and_then(|w| w.jitter_ms);
        let mut found = vec![
            (if quiet || cut { Grade::Lost } else { Grade::Excellent }, Reason::Unreachable),
            (judge(loss(&up), LOSS), Reason::UploadLoss),
            (judge(loss(&down), LOSS), Reason::DownloadLoss),
            (video, Reason::Bandwidth),
            (judge(rtt_ms, ROUND_TRIP_MS), Reason::RoundTrip),
            (judge(jitter(&up), JITTER_MS), Reason::UploadJitter),
            (judge(jitter(&down), JITTER_MS), Reason::DownloadJitter),
        ];
        found.retain(|(grade, _)| *grade > Grade::Excellent);
        found.sort_by_key(|(grade, _)| std::cmp::Reverse(*grade));
        let grade = found.first().map_or(Grade::Excellent, |(grade, _)| *grade);
        Some(QualitySample { from_ms, to_ms: now_ms, grade, reasons: found.into_iter().map(|(_, r)| r).collect(), rtt_ms: rtt_ms.map(f64::round), up, down })
    }
}

fn judge(value: Option<f64>, (good, poor): (f64, f64)) -> Grade {
    match value {
        Some(v) if v >= poor => Grade::Poor,
        Some(v) if v >= good => Grade::Good,
        _ => Grade::Excellent,
    }
}

#[allow(clippy::cast_precision_loss)]
fn way((packets, lost, bytes): Counts, jitter: Option<f64>, down: bool, length_ms: u64) -> Way {
    // The server counts what it sent, and what arrived.
    let expected = if down { packets.max(lost) } else { packets + lost };
    let loss = (expected >= ENOUGH_PACKETS).then(|| (lost as f64 / expected as f64 * 10_000.0).round() / 10_000.0);
    Way { bitrate_bps: bytes * 8000 / length_ms.max(1), loss, jitter_ms: jitter.map(f64::round) }
}

impl<E: MediaEngine, V: allez_auth::TokenVerifier> super::Session<E, V> {
    /// Close a window, and tell the room now and then; `last`: the
    /// connection ended, tell what's left.
    pub(super) async fn measure_quality(&mut self, last_seen: Instant, last: bool) {
        let Some(m) = self.joined.as_ref() else { return };
        let mut links = Vec::new();
        for (id, transport) in &m.transports {
            if let Ok(stats) = transport.link_stats().await {
                links.push((id.clone(), m.recv.as_ref() == Some(id), stats));
            }
        }
        let sample = self.quality.close(crate::wire::now_ms(), last_seen.elapsed() >= QUIET, links);
        self.quality.waiting.extend(sample);
        if self.quality.waiting.len() >= TOGETHER || (last && !self.quality.waiting.is_empty()) {
            let samples = std::mem::take(&mut self.quality.waiting);
            m.room.tell(RoomCommand::Quality { user_id: m.user_id.clone(), samples }).await;
        }
    }
}

#[cfg(test)]
#[path = "quality_tests.rs"]
mod tests;
