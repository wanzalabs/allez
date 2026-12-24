//! What viewers got: delay, loss and freezes, over one step of the test.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// A picture that stands still for longer than this is a freeze.
pub const FREEZE: Duration = Duration::from_millis(500);

/// Counts of values in ms; from 5 s up they're one bucket.
#[derive(Debug, Clone)]
pub struct Histogram(Vec<u64>);

impl Default for Histogram {
    fn default() -> Self {
        Self(vec![0; 5001])
    }
}

impl Histogram {
    pub fn add(&mut self, ms: u64) {
        let at = usize::try_from(ms).unwrap_or(usize::MAX).min(self.0.len() - 1);
        self.0[at] += 1;
    }

    pub fn merge(&mut self, other: &Self) {
        for (a, b) in self.0.iter_mut().zip(&other.0) {
            *a += b;
        }
    }

    pub fn count(&self) -> u64 {
        self.0.iter().sum()
    }

    /// The value `percent` of them don't exceed.
    pub fn percentile(&self, percent: u64) -> Option<u64> {
        let want = (self.count() * percent).div_ceil(100).max(1);
        let mut seen = 0;
        self.0.iter().position(|n| {
            seen += n;
            seen >= want
        }).map(|ms| ms as u64)
    }
}

/// Packets of one RTP stream, by sequence number.
#[derive(Debug, Default)]
struct Sequence {
    /// The highest so far, counted on past 65535.
    highest: Option<u64>,
    /// `highest` when this step began.
    base: u64,
    received: u64,
}

impl Sequence {
    fn add(&mut self, seq: u16) {
        self.received += 1;
        let Some(highest) = self.highest else {
            self.highest = Some(u64::from(seq) + 65_536);
            self.base = u64::from(seq) + 65_535;
            return;
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)] // the difference, mod 2^16
        let ahead = seq.wrapping_sub(highest as u16) as i16;
        if ahead > 0 {
            self.highest = Some(highest + u64::from(ahead.unsigned_abs()));
        }
    }

    /// (expected, received) since the last call.
    fn take(&mut self) -> (u64, u64) {
        let highest = self.highest.unwrap_or(self.base);
        let expected = highest - self.base;
        self.base = highest;
        (expected, std::mem::take(&mut self.received))
    }
}

/// One step's totals.
#[derive(Debug, Default, Clone)]
pub struct Totals {
    pub delay: Histogram,
    pub expected: u64,
    pub received: u64,
    pub bytes: u64,
    pub freezes: u64,
    /// Streams that got nothing at all.
    pub silent: u64,
    /// Video streams by the size of their last keyframe.
    pub sizes: BTreeMap<String, u64>,
}

impl Totals {
    pub fn merge(&mut self, other: &Self) {
        self.delay.merge(&other.delay);
        self.expected += other.expected;
        self.received += other.received;
        self.bytes += other.bytes;
        self.freezes += other.freezes;
        self.silent += other.silent;
        for (size, n) in &other.sizes {
            *self.sizes.entry(size.clone()).or_default() += n;
        }
    }

    /// Packets that never came, retransmissions included.
    #[allow(clippy::cast_precision_loss)]
    pub fn loss_percent(&self) -> f64 {
        if self.expected == 0 { 0.0 } else { self.expected.saturating_sub(self.received) as f64 * 100.0 / self.expected as f64 }
    }
}

/// What one track brought one viewer.
#[derive(Debug, Default)]
pub struct Received {
    video: bool,
    sequence: Sequence,
    now: Totals,
    last_frame: Option<Instant>,
    size: Option<(u16, u16)>,
}

impl Received {
    pub fn new(video: bool) -> Self {
        Self { video, ..Self::default() }
    }

    /// `delay_ms`: since it was sent, if known.
    pub fn packet(&mut self, seq: u16, bytes: usize, marker: bool, size: Option<(u16, u16)>, delay_ms: Option<u64>, at: Instant) {
        self.sequence.add(seq);
        self.now.bytes += bytes as u64;
        if let Some(ms) = delay_ms {
            self.now.delay.add(ms);
        }
        self.size = size.or(self.size);
        if self.video && marker {
            if self.last_frame.is_some_and(|last| at.saturating_duration_since(last) > FREEZE) {
                self.now.freezes += 1;
            }
            self.last_frame = Some(at);
        }
    }

    /// This step's totals; the next step starts from nothing.
    pub fn take(&mut self, at: Instant) -> Totals {
        let mut totals = std::mem::take(&mut self.now);
        (totals.expected, totals.received) = self.sequence.take();
        totals.silent = u64::from(totals.received == 0);
        if self.video {
            // Still frozen: it hasn't had the frame that would count it.
            if self.last_frame.is_some_and(|last| at.saturating_duration_since(last) > FREEZE) {
                totals.freezes += 1;
                self.last_frame = Some(at);
            }
            totals.sizes.insert(self.size.map_or("none".into(), |(w, h)| format!("{w}x{h}")), 1);
        }
        totals
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles() {
        let mut h = Histogram::default();
        assert_eq!(Histogram::default().percentile(50), None);
        (1..=100).for_each(|ms| h.add(ms));
        assert_eq!((h.percentile(50), h.percentile(95), h.percentile(100)), (Some(50), Some(95), Some(100)));
        h.add(60_000);
        assert_eq!(h.percentile(100), Some(5000));
    }

    #[test]
    fn loss_counts_what_never_came() {
        let start = Instant::now();
        let mut r = Received::new(false);
        // Over the wrap; 65535 comes late and isn't lost, 2 never comes.
        for seq in [65_533, 65_534, 0, 65_535, 1, 3] {
            r.packet(seq, 10, false, None, Some(4), start);
        }
        let first = r.take(start);
        assert_eq!((first.expected, first.received, first.bytes), (7, 6, 60));
        r.packet(4, 10, false, None, None, start);
        let second = r.take(start);
        assert_eq!((second.expected, second.received, second.delay.count()), (1, 1, 0));
        assert_eq!(r.take(start).silent, 1);
    }

    #[test]
    fn freezes_are_gaps_between_frames_even_unfinished_ones() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut r = Received::new(true);
        for (seq, ms) in [(1, 0), (2, 33), (3, 700), (4, 733)] {
            r.packet(seq, 10, true, (seq == 1).then_some((640, 360)), None, at(ms));
        }
        let totals = r.take(at(1000));
        assert_eq!((totals.freezes, totals.sizes.get("640x360")), (1, Some(&1)));
        assert_eq!(r.take(at(2000)).freezes, 1, "nothing since 733");
    }
}
