//! Measured simulcast layer bitrates: the ladder costs levels
//! from what publishers actually send, not from their stated maximums.

use std::collections::HashMap;
use std::time::Duration;

use allez_domain as dom;
use allez_media::{Producer, RoomMedia};

use super::RoomActor;

/// How often producers are sampled.
pub(super) const SAMPLE_EVERY: Duration = Duration::from_secs(2);

/// What a viewer's connection asks about a video track.
#[derive(Debug, Clone, Default)]
pub struct TrackRates {
    /// What each simulcast layer costs; empty for a single stream.
    pub layers: Vec<u64>,
    /// Which of them the publisher sends now.
    pub sending: Vec<bool>,
    /// The publisher turned the camera off: nobody misses this video.
    pub paused: bool,
}

/// Last measured per-layer bitrate of each simulcast track.
#[derive(Debug, Default)]
pub(super) struct LayerRates(HashMap<dom::TrackId, Vec<Samples>>, HashMap<dom::TrackId, Vec<bool>>);

/// How many samples a layer's rate is the median of (10 s at one per 2 s).
const WINDOW: usize = 5;

/// One layer's recent rates. The median ignores short bursts: on a lossy
/// downlink viewers ask for keyframes again and again, and a real camera's
/// `r0` measured 3-4× its usual rate for a few seconds, which made the
/// ladder think even `r0` didn't fit.
#[derive(Debug, Default, Clone)]
pub(super) struct Samples(std::collections::VecDeque<u64>);

impl Samples {
    fn push(&mut self, rate: u64) {
        if self.0.len() == WINDOW {
            self.0.pop_front();
        }
        self.0.push_back(rate);
    }

    fn median(&self) -> Option<u64> {
        let mut sorted: Vec<u64> = self.0.iter().copied().collect();
        sorted.sort_unstable();
        sorted.get(sorted.len() / 2).copied()
    }
}

impl<R: RoomMedia> RoomActor<R> {
    /// Sample every simulcast producer. A layer keeps its last rate while it
    /// measures 0 (not flowing yet) or is not measurable: above what the
    /// publisher sends, or ramping (see `measurable_layer`).
    pub(super) async fn sample_layer_rates(&mut self) {
        let tracks: Vec<dom::TrackId> = self.room.tracks.values().filter(|t| t.layers.len() > 1).map(|t| t.id.clone()).collect();
        self.rates.0.retain(|id, _| tracks.contains(id));
        self.rates.1.retain(|id, _| tracks.contains(id));
        for id in tracks {
            let Some(producer) = self.producers.get(&id) else { continue };
            let Ok(measured) = producer.layer_bitrates().await else { continue };
            let top = usize::from(self.measurable_layer(&id));
            self.rates.1.insert(id.clone(), measured.iter().enumerate().map(|(i, r)| *r > 0 && i <= top).collect());
            let known = self.rates.0.entry(id).or_default();
            if known.len() < measured.len() {
                known.resize(measured.len(), Samples::default());
            }
            for (i, (slot, rate)) in known.iter_mut().zip(measured).enumerate() {
                if rate > 0 && i <= top {
                    slot.push(rate);
                }
            }
        }
    }

    /// Per-layer bitrates of `tracks`: the median measured rate where known, else the
    /// publisher's stated maximum, else 150 k / 500 k / 2 M.
    pub(super) fn layer_rates(&self, tracks: &[dom::TrackId]) -> HashMap<dom::TrackId, TrackRates> {
        tracks
            .iter()
            .filter_map(|id| {
                let track = self.room.tracks.get(id)?;
                let measured = self.rates.0.get(id);
                let layers = (0..track.layers.len())
                    .map(|i| {
                        measured.and_then(|m| m.get(i)).and_then(Samples::median).or(track.layers[i].max_bitrate_bps).unwrap_or(match i {
                            0 => 150_000,
                            1 => 500_000,
                            _ => 2_000_000,
                        })
                    })
                    .collect();
                let sending = self.rates.1.get(id).cloned().unwrap_or_default();
                Some((id.clone(), TrackRates { layers, sending, paused: track.paused }))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::Samples;

    #[test]
    fn the_median_of_the_last_five_ignores_a_keyframe_burst() {
        let mut s = Samples::default();
        assert_eq!(s.median(), None);
        for r in [55, 55, 55, 222, 172] {
            s.push(r * 1000);
        }
        assert_eq!(s.median(), Some(55_000), "two burst samples don't move it");
        for r in [60, 60, 60] {
            s.push(r * 1000);
        }
        assert_eq!(s.median(), Some(60_000), "a lasting change does, within 3 samples");
    }
}
