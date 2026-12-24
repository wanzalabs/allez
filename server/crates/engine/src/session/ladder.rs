//! The bandwidth ladder: each viewer connection gets a
//! level. mediasoup already picks layers from its downlink estimate within
//! about 3 s, so bandwidth only decides video (L0) or none (L4, when even the
//! priority track's `r0` doesn't fit); L1/L2 come from the data saver. The
//! trial-up (`unstick`) gets viewers off low layers mediasoup leaves them on.

use std::time::Duration;

use tokio::time::Instant;

/// Ladder settings.
#[derive(Debug, Clone, Copy)]
pub struct LadderConfig {
    /// Off: every viewer stays at L0 (for comparisons).
    pub enabled: bool,
    /// How often the level is reconsidered.
    pub tick: Duration,
    /// How long pressure must last before going down.
    pub down_hold: Duration,
    /// How long headroom must last before going up.
    pub up_hold: Duration,
    /// Trial-up timing.
    pub trial: super::unstick::TrialConfig,
}

impl Default for LadderConfig {
    fn default() -> Self {
        Self { enabled: true, tick: Duration::from_secs(1), down_hold: Duration::from_secs(2), up_hold: Duration::from_secs(10), trial: super::unstick::TrialConfig::default() }
    }
}

/// The worst level: no video.
pub const NO_VIDEO: u8 = 4;

/// No audio either: data only.
pub const DATA_ONLY: u8 = 5;

/// Longest wait between L4 trials.
const MAX_TRIAL_WAIT: Duration = Duration::from_secs(60);

/// Upward moves need the cost within this share of the estimate.
const UP_HEADROOM: f64 = 0.85;

/// What a level allows one video subscription.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LevelCap {
    /// No limit from the ladder.
    Free,
    /// At most this layer.
    Cap(u8),
    /// No video.
    Off,
}

/// The cap level `level` gives a shown video subscription, depending on
/// whether it is the priority track. L0 caps nothing: mediasoup shares the
/// estimate itself.
pub fn cap_for(level: u8, priority: bool) -> LevelCap {
    match (level, priority) {
        (0, _) => LevelCap::Free,
        (1, true) => LevelCap::Cap(1),
        (1, false) | (2, true) => LevelCap::Cap(0),
        _ => LevelCap::Off,
    }
}

/// One viewer connection's level state.
#[derive(Debug)]
pub struct LevelControl {
    cfg: LadderConfig,
    /// mediasoup's starting value; no downs until the estimate leaves it.
    first: Option<u64>,
    estimate: Option<u64>,
    /// The level chosen from bandwidth.
    level: u8,
    /// The data saver's best allowed level.
    saver: u8,
    down_since: Option<Instant>,
    up_since: Option<Instant>,
    /// Since when at the current level below L0.
    below_since: Option<Instant>,
    trial_wait: Duration,
    /// A trial up a rung: started at, floor, floor released, the level
    /// to fall back to.
    trial: Option<(Instant, u64, bool, u8)>,
}

/// Below this share of what the least video needs, it goes (the estimate
/// wanders around `r0` on a link that just carries it).
const DOWN_SHARE: f64 = 0.8;

/// A trial worked if the estimate keeps this share of the floor.
const HELD: f64 = 0.85;

/// The floor asks this much over what the least video needs.
const FLOOR_MARGIN: f64 = 1.15;

impl LevelControl {
    pub fn new(cfg: LadderConfig) -> Self {
        Self { cfg, first: None, estimate: None, level: 0, saver: 0, down_since: None, up_since: None, below_since: None, trial_wait: cfg.up_hold, trial: None }
    }

    /// A new downlink estimate (bits per second).
    pub fn on_estimate(&mut self, bps: u64) {
        match self.first {
            None => self.first = Some(bps),
            Some(first) if self.estimate.is_none() && bps == first => {}
            Some(_) => self.estimate = Some(bps),
        }
    }

    /// Whether bandwidth alone would leave this viewer without video.
    pub fn no_video(&self) -> bool {
        self.cfg.enabled && self.level >= NO_VIDEO
    }

    /// The current downlink estimate, once it has left the start value.
    pub fn estimate(&self) -> Option<u64> {
        self.estimate
    }

    /// The data saver's best allowed level (3 acts as 4: still frames
    /// aren't built).
    pub fn set_saver(&mut self, max_level: u8) {
        self.saver = match max_level {
            3 | 4 => NO_VIDEO,
            0..=2 => max_level,
            _ => DATA_ONLY,
        };
    }

    /// The level in effect: the worse of bandwidth and data saver.
    pub fn level(&self) -> u8 {
        if self.cfg.enabled {
            self.level.max(self.saver)
        } else {
            self.saver
        }
    }

    fn set(&mut self, level: u8, now: Instant) {
        self.level = level;
        self.down_since = None;
        self.up_since = None;
        self.below_since = (level > 0).then_some(now);
    }

    /// Whether a trial up a rung is running.
    pub fn in_trial(&self) -> bool {
        self.trial.is_some()
    }

    /// Reconsider the level. `video_cost` is what the least video needs
    /// (the priority track's `r0` and audio), `audio_cost` what audio
    /// alone needs (0: no audio, so no reason for L5). Returns a downlink
    /// floor to set (0: remove it) for a trial up a rung.
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn step(&mut self, now: Instant, video_cost: u64, audio_cost: u64) -> Option<u64> {
        let estimate = self.estimate.filter(|_| self.cfg.enabled)?;
        if let Some((started, floor, released, back_to)) = self.trial {
            // After congestion the estimate stalls low with nothing to
            // raise it: the rung above comes back with a floor, judged
            // afterwards.
            if !released && now - started >= self.cfg.trial.length {
                self.trial = Some((started, floor, true, back_to));
                return Some(0);
            }
            if released && now - started >= self.cfg.trial.length + self.cfg.trial.judge_after {
                self.trial = None;
                if estimate as f64 >= floor as f64 * HELD {
                    self.trial_wait = self.cfg.up_hold;
                    self.down_since = None;
                } else {
                    self.trial_wait = (self.trial_wait * 2).min(MAX_TRIAL_WAIT);
                    self.set(back_to, now);
                }
                tracing::debug!(floor, estimate, level = self.level, next_wait = ?self.trial_wait, "trial up judged");
            }
            return None;
        }
        let fits = |cost: u64| cost as f64 <= estimate as f64 * UP_HEADROOM;
        let under = |cost: u64| (estimate as f64) < cost as f64 * DOWN_SHARE;
        // The rung below this level and what staying here needs; the rung
        // above and what it needs.
        let (down, keep) = match self.level {
            0 => (Some(NO_VIDEO), video_cost),
            NO_VIDEO if audio_cost > 0 => (Some(DATA_ONLY), audio_cost),
            _ => (None, 0),
        };
        let up = match self.level {
            NO_VIDEO => Some((0, video_cost)),
            DATA_ONLY => Some((NO_VIDEO, audio_cost)),
            _ => None,
        };
        if let Some(down) = down.filter(|_| under(keep)) {
            let since = *self.down_since.get_or_insert(now);
            if now - since >= self.cfg.down_hold {
                self.set(down, now);
            }
            return None;
        }
        self.down_since = None;
        let (up, needs) = up?;
        if fits(needs) {
            let since = *self.up_since.get_or_insert(now);
            if now - since >= self.cfg.up_hold {
                self.set(up, now);
            }
            return None;
        }
        self.up_since = None;
        if self.below_since.is_some_and(|t| now - t >= self.trial_wait) {
            let floor = (needs as f64 * FLOOR_MARGIN).round() as u64;
            self.trial = Some((now, floor, false, self.level));
            self.set(up, now);
            return Some(floor);
        }
        None
    }
}

/// Per audio subscription, in bits per second.
const AUDIO_COST: u64 = 40_000;

/// A single-stream video subscription's assumed cost.
const SINGLE_STREAM_COST: u64 = 300_000;

impl<E: allez_media::MediaEngine, V: allez_auth::TokenVerifier> super::Session<E, V> {
    /// Reconsider this viewer's level and apply it, then the trial-up
    /// (once per tick).
    pub(super) async fn ladder_tick(&mut self) {
        let Some(m) = self.joined.as_ref() else { return };
        let views: Vec<(String, super::layers::LadderView)> = m.consumers.iter().map(|(id, s)| (id.clone(), s.ladder_view())).collect();
        let videos: Vec<_> = views.iter().filter(|(_, v)| v.video).map(|(_, v)| v.track_id.clone()).collect();
        let rates = if videos.is_empty() {
            std::collections::HashMap::new()
        } else {
            let room = m.room.clone();
            room.ask(|reply| crate::room_actor::RoomCommand::LayerRates { track_ids: videos, reply }).await.unwrap_or_default()
        };
        let priority = pick_priority(&views, self.priority.clone());
        let rate = |v: &super::layers::LadderView, layer: u8| -> u64 {
            if v.layers <= 1 {
                return SINGLE_STREAM_COST;
            }
            rates.get(&v.track_id).and_then(|r| r.layers.get(usize::from(layer))).copied().unwrap_or(SINGLE_STREAM_COST)
        };
        // The least video: the priority track at r0, plus audio.
        let video_cost: u64 = views
            .iter()
            .map(|(id, v)| match (v.video, priority.as_deref() == Some(id.as_str()) && v.shown) {
                (false, _) => AUDIO_COST,
                (true, true) => rate(v, 0),
                (true, false) => 0,
            })
            .sum();
        let audio_cost: u64 = views.iter().filter(|(_, v)| !v.video).map(|_| AUDIO_COST).sum();
        let l4_floor = self.ladder.step(Instant::now(), video_cost, audio_cost);
        // Trial-up candidate: the priority track, below what it may have.
        let candidate = priority.as_ref().and_then(|id| {
            let (_, v) = views.iter().find(|(c, _)| c == id)?;
            let layer = v.current.filter(|l| v.layers > 1 && v.shown && *l < v.allowed)?;
            Some(super::unstick::Candidate { consumer: id.clone(), layer, rate: rate(v, layer), next_rate: rate(v, layer + 1) })
        });
        // Is there video this viewer should have, that only its downlink
        // keeps away? Not what the publisher doesn't send.
        let track = |v: &super::layers::LadderView| rates.get(&v.track_id);
        let missing = views.iter().any(|(_, v)| v.video && v.shown && track(v).is_some_and(|t| !t.paused));
        let next_sent = candidate.as_ref().and_then(|c| views.iter().find(|(id, _)| *id == c.consumer).map(|(_, v)| (v, usize::from(c.layer) + 1)));
        let next_sent = next_sent.and_then(|(v, next)| track(v)?.sending.get(next).copied()).unwrap_or(false);
        self.quality.tick(self.ladder.no_video() && missing, next_sent);
        let candidate = candidate.filter(|_| (self.ladder.level() == 0 && !self.ladder.in_trial()) || self.unstick.on_trial().is_some());
        tracing::debug!(connection = self.connection, estimate = self.ladder.estimate(), video_cost, level = self.ladder.level(), ?candidate, "ladder tick");
        let action = self.unstick.step(Instant::now(), self.ladder.estimate(), candidate);
        self.apply_level().await;
        if let Some(floor) = l4_floor {
            tracing::info!(connection = self.connection, floor, "L4 trial");
            self.set_floor(floor).await;
        }
        self.trial(action).await;
    }

    async fn set_floor(&self, floor: u64) {
        let Some(m) = self.joined.as_ref() else { return };
        if let Some(t) = m.recv.as_ref().and_then(|id| m.transports.get(id)) {
            if let Err(e) = allez_media::Transport::set_min_outgoing_bitrate(t, floor).await {
                tracing::warn!(error = %e, "trial floor failed");
            }
        }
    }

    async fn trial(&mut self, action: super::unstick::Action) {
        use super::unstick::Action;
        let Some(m) = self.joined.as_ref() else { return };
        let (consumer, cap, floor) = match action {
            Action::None => return,
            Action::Start { consumer, layer, floor } => (consumer, Some(layer), floor),
            Action::Release { consumer } => (consumer, None, 0),
        };
        tracing::info!(connection = self.connection, consumer = %consumer, ?cap, floor, "trial-up");
        if let Some(sub) = m.consumers.get(&consumer) {
            if let Err(e) = sub.set_trial_cap(cap).await {
                tracing::warn!(consumer = %consumer, error = %e, "trial cap failed");
            }
        }
        self.set_floor(floor).await;
    }

    /// Put the current level's caps on every subscription and tell the
    /// viewer when the level changes.
    pub(super) async fn apply_level(&mut self) {
        let level = self.ladder.level();
        let Some(m) = self.joined.as_ref() else { return };
        let views: Vec<(String, super::layers::LadderView)> = m.consumers.iter().map(|(id, s)| (id.clone(), s.ladder_view())).collect();
        self.priority = pick_priority(&views, self.priority.take());
        for (id, sub) in &m.consumers {
            let view = sub.ladder_view();
            let cap = match (view.video, view.shown) {
                (true, true) => cap_for(level, self.priority.as_deref() == Some(id.as_str())),
                // Audio stops only at L5 (data only).
                (false, _) if level >= DATA_ONLY => LevelCap::Off,
                _ => LevelCap::Free,
            };
            if let Err(e) = sub.set_level_cap(cap).await {
                tracing::warn!(consumer = %id, error = %e, "applying the ladder failed");
            }
        }
        if level != self.sent_level {
            self.sent_level = level;
            tracing::debug!(connection = self.connection, level, "level");
            let _ = self.outbox.try_send(crate::Outbound::Frame(crate::wire::subscription_level_frame(level)));
            if let Some(m) = self.joined.as_ref() {
                m.room.try_tell(crate::room_actor::RoomCommand::Note { user_id: m.user_id.clone(), kind: "subscription.level", detail: serde_json::json!({ "level": level }) });
            }
        }
    }

    /// `media.set_data_saver`: the best level allowed, at once.
    pub(super) async fn set_data_saver(&mut self, req: allez_protocol::MediaSetDataSaverRequest) -> Result<serde_json::Value, crate::error::EngineError> {
        self.member()?;
        let level = u8::try_from(req.max_level.clamp(0, 5)).unwrap_or(0);
        self.ladder.set_saver(level);
        self.apply_level().await;
        Ok(crate::wire::json(&allez_protocol::Empty {}))
    }
}

/// The priority track: highest priority, then the largest shown tile. The
/// current one stays unless another strictly beats it.
fn pick_priority(views: &[(String, super::layers::LadderView)], current: Option<String>) -> Option<String> {
    let rank = |v: &super::layers::LadderView| (v.priority, v.area);
    let shown = views.iter().filter(|(_, v)| v.video && v.shown);
    let best = shown.clone().max_by_key(|(_, v)| rank(v));
    let kept = current.and_then(|c| shown.clone().find(|(id, _)| *id == c));
    match (kept, best) {
        (Some((kid, k)), Some((_, b))) if rank(b) <= rank(k) => Some(kid.clone()),
        (_, best) => best.map(|(id, _)| id.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Duration = Duration::from_secs(1);

    /// The least video needs 100 k; audio alone 40 k.
    const VIDEO: u64 = 100_000;
    const AUDIO: u64 = 40_000;

    fn ladder() -> (LevelControl, Instant) {
        let mut c = LevelControl::new(LadderConfig::default());
        c.on_estimate(1_000_000); // the starting value: ignored
        (c, Instant::now())
    }

    fn run(c: &mut LevelControl, from: Instant, secs: u64, estimate: u64) -> Instant {
        let mut t = from;
        for _ in 0..secs {
            c.on_estimate(estimate);
            let _ = c.step(t, VIDEO, AUDIO);
            t += S;
        }
        t
    }

    #[test]
    fn no_downs_before_the_estimate_moves() {
        let (mut c, t) = ladder();
        for i in 0..5 {
            c.on_estimate(1_000_000);
            let _ = c.step(t + S * i, u64::MAX, AUDIO);
        }
        assert_eq!(c.level(), 0);
    }

    #[test]
    fn low_estimates_keep_video_and_a_brief_dip_is_ignored() {
        let (mut c, t) = ladder();
        let t = run(&mut c, t, 10, 150_000);
        assert_eq!(c.level(), 0, "r0 fits: mediasoup picks the layer");
        let t = run(&mut c, t, 2, 50_000);
        run(&mut c, t, 1, 2_000_000);
        assert_eq!(c.level(), 0, "a 2 s dip is within the hold");
        let _ = t;
    }

    #[test]
    fn no_video_then_floored_trials_that_back_off() {
        let (mut c, t) = ladder();
        let t = run(&mut c, t, 3, 90_000);
        assert_eq!(c.level(), 0, "90 k is within 80 % of r0's 100 k: keep video");
        let t = run(&mut c, t, 3, 50_000);
        assert_eq!(c.level(), NO_VIDEO, "even r0 doesn't fit");
        let t = run(&mut c, t, 9, 50_000);
        assert_eq!(c.level(), NO_VIDEO);
        c.on_estimate(50_000);
        assert_eq!(c.step(t, VIDEO, AUDIO), Some(115_000), "a trial with a floor for r0");
        assert_eq!(c.level(), 0);
        let t = t + S;
        let t = run(&mut c, t, 2, 50_000);
        c.on_estimate(50_000);
        assert_eq!(c.step(t, VIDEO, AUDIO), Some(0), "the floor goes after 3 s");
        let t = run(&mut c, t + S, 2, 50_000);
        assert_eq!(c.level(), NO_VIDEO, "judged 2 s later: it didn't hold");
        let t = run(&mut c, t, 19, 50_000);
        assert_eq!(c.level(), NO_VIDEO, "the wait doubled to 20 s");
        let t = run(&mut c, t, 1, 50_000);
        assert_eq!(c.level(), 0, "the next trial");
        // The link is back: the estimate holds after the floor goes.
        run(&mut c, t, 30, 2_000_000);
        assert_eq!(c.level(), 0);
        assert!(!c.in_trial());
    }

    #[test]
    fn data_only_below_audio_and_a_floored_trial_back() {
        let (mut c, t) = ladder();
        let t = run(&mut c, t, 3, 50_000);
        assert_eq!(c.level(), NO_VIDEO);
        let t = run(&mut c, t, 3, 20_000);
        assert_eq!(c.level(), DATA_ONLY, "20 k is under 80 % of audio's 40 k");
        let t = run(&mut c, t, 9, 20_000);
        assert_eq!(c.level(), DATA_ONLY);
        c.on_estimate(20_000);
        assert_eq!(c.step(t, VIDEO, AUDIO), Some(46_000), "a trial for audio (40 k × 1.15)");
        assert_eq!(c.level(), NO_VIDEO);
        run(&mut c, t + S, 5, 20_000);
        assert_eq!(c.level(), DATA_ONLY, "it didn't hold");
        // No audio subscriptions: no reason for L5.
        let (mut quiet, t) = ladder();
        for i in 0..10 {
            quiet.on_estimate(5_000);
            let _ = quiet.step(t + S * i, VIDEO, 0);
        }
        assert_eq!(quiet.level(), NO_VIDEO);
    }

    #[test]
    fn out_of_no_video_after_the_up_hold_with_headroom() {
        let (mut c, t) = ladder();
        let t = run(&mut c, t, 3, 50_000);
        let t = run(&mut c, t, 5, 110_000);
        assert_eq!(c.level(), NO_VIDEO, "110 k fits 100 k, but not within 85 %");
        let t = run(&mut c, t, 10, 300_000);
        assert_eq!(c.level(), NO_VIDEO, "within the up-hold");
        run(&mut c, t, 1, 300_000);
        assert_eq!(c.level(), 0);
    }

    #[test]
    fn data_saver_and_switch_off() {
        let (mut c, t) = ladder();
        c.set_saver(2);
        assert_eq!(c.level(), 2, "at once, no hold");
        c.set_saver(3);
        assert_eq!(c.level(), NO_VIDEO, "L3 acts as L4 for now");
        c.set_saver(5);
        assert_eq!(c.level(), DATA_ONLY);
        c.set_saver(0);
        let mut off = LevelControl::new(LadderConfig { enabled: false, ..LadderConfig::default() });
        off.on_estimate(1_000_000);
        run(&mut off, t, 10, 50_000);
        assert_eq!(off.level(), 0, "a switched-off ladder never moves");
    }

    #[test]
    fn caps_per_level() {
        assert_eq!((cap_for(0, true), cap_for(0, false)), (LevelCap::Free, LevelCap::Free));
        assert_eq!((cap_for(1, true), cap_for(1, false)), (LevelCap::Cap(1), LevelCap::Cap(0)));
        assert_eq!((cap_for(2, true), cap_for(2, false)), (LevelCap::Cap(0), LevelCap::Off));
        assert_eq!(cap_for(NO_VIDEO, true), LevelCap::Off);
    }
}
