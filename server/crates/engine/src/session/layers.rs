//! Simulcast and visibility on the viewer side of a session: per subscription, the forwarded layer follows the app's cap
//! and the tile's size; hidden tiles get no video; each subscription tells
//! the room which layer it wants, so publishers send only those.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use allez_auth::TokenVerifier;
use allez_domain as dom;
use allez_media::{Consumer, Kind, MediaEngine};
use allez_protocol as wire;
use serde_json::Value;
use tokio::sync::{mpsc, watch};

use super::ladder::LevelCap;
use super::Session;
use crate::error::EngineError;
use crate::wire as w;
use crate::Outbound;

type Result<T> = std::result::Result<T, EngineError>;

/// At most one `subscription.layer` per consumer per this long.
const DEBOUNCE: Duration = Duration::from_millis(500);

/// Layer sizes assumed when the publisher stated none: top 1280×720, each
/// lower layer half the size of the next.
const FALLBACK_TOP: u32 = 1280;

/// Consumer priorities (mediasoup: higher gets bandwidth first).
const PRIORITY_LOW: u8 = 1;
const PRIORITY_NORMAL: u8 = 2;
const PRIORITY_HIGH: u8 = 3;

/// Tells the room which layer a subscription wants (`None`: nothing).
pub(crate) type WantReporter = Box<dyn Fn(Option<u8>) + Send + Sync>;

/// Told each `subscription.layer` sent, with its reason (the inspector's
/// timeline).
pub(crate) type LayerNote = Box<dyn Fn(Option<u8>, wire::SubscriptionLayerEventReason) + Send + Sync>;

/// What the viewer asked for, shared with the layer-event task.
#[derive(Debug, Clone, Copy)]
struct View {
    /// The app's cap (`set_preference.max_layer`).
    cap: Option<u8>,
    /// The tile's size in physical pixels, if reported.
    size: Option<(u32, u32)>,
    visible: bool,
    /// The client called `media.consumer_resume`.
    resumed: bool,
    /// Whether the consumer is currently forwarding.
    forwarding: bool,
    /// What the bandwidth ladder allows.
    level: LevelCap,
    /// `set_preference.priority` (mediasoup priority: 1 low .. 3 high).
    priority: u8,
    /// The layer mediasoup forwards now.
    current: Option<u8>,
    /// A trial-up's cap: one layer above `current`, briefly.
    trial: Option<u8>,
}

/// Layer math for one simulcast track.
#[derive(Debug, Clone)]
struct Ladder {
    /// Longer side of each layer, lowest first.
    sides: Vec<u32>,
}

impl Ladder {
    fn new(layers: &[dom::Layer]) -> Self {
        let n = layers.len();
        let sides = layers
            .iter()
            .enumerate()
            .map(|(i, l)| match (l.width, l.height) {
                (Some(w), Some(h)) => w.max(h),
                _ => FALLBACK_TOP >> (n - 1 - i).min(31),
            })
            .collect();
        Self { sides }
    }

    fn top(&self) -> u8 {
        u8::try_from(self.sides.len().saturating_sub(1)).unwrap_or(u8::MAX)
    }

    /// The lowest layer whose longer side covers ¾ of the tile's longer
    /// side (a little upscaling is fine); the top layer if none does.
    fn for_size(&self, (w, h): (u32, u32)) -> u8 {
        let need = w.max(h).saturating_mul(3) / 4;
        self.sides.iter().position(|&side| side >= need).map_or(self.top(), |i| u8::try_from(i).unwrap_or(u8::MAX))
    }

    fn size_cap(&self, view: &View) -> u8 {
        view.size.map_or(self.top(), |s| self.for_size(s))
    }

    /// The layer the viewer itself allows: the lower of the app's cap and
    /// the size's.
    fn own_cap(&self, view: &View) -> u8 {
        view.cap.unwrap_or(u8::MAX).min(self.size_cap(view)).min(self.top())
    }

    /// The layer the viewer may have: its own cap, and the ladder's.
    fn allowed(&self, view: &View) -> u8 {
        let level = match view.level {
            LevelCap::Cap(c) => c,
            LevelCap::Free | LevelCap::Off => u8::MAX,
        };
        self.own_cap(view).min(level)
    }

    /// The layer to forward: what is allowed, and a trial's cap.
    fn effective(&self, view: &View) -> u8 {
        self.allowed(view).min(view.trial.unwrap_or(u8::MAX))
    }

    /// Why the viewer gets `layer` (derived from state).
    fn reason(&self, layer: Option<u8>, view: &View) -> wire::SubscriptionLayerEventReason {
        use wire::SubscriptionLayerEventReason as R;
        let (top, size, cap) = (self.top(), self.size_cap(view), view.cap.unwrap_or(u8::MAX));
        match layer {
            None if !view.visible => R::Visibility,
            None if view.level == LevelCap::Off => R::Bandwidth,
            None => R::Publisher,
            Some(l) if size < top && size < cap && l == size => R::Visibility,
            Some(l) if cap < top && l == cap => R::Preference,
            Some(_) => R::Bandwidth,
        }
    }
}

/// One consumer of this connection, with what the viewer asked for.
pub(crate) struct Subscription<C> {
    pub consumer: C,
    track_id: dom::TrackId,
    video: bool,
    /// For simulcast tracks only.
    ladder: Option<Ladder>,
    view: Arc<Mutex<View>>,
    report: WantReporter,
}

impl<C> std::fmt::Debug for Subscription<C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Subscription").field("video", &self.video).field("ladder", &self.ladder).finish_non_exhaustive()
    }
}

impl<C> Drop for Subscription<C> {
    fn drop(&mut self) {
        (self.report)(None);
    }
}

impl<C: Consumer> Subscription<C> {
    /// Wrap a new (paused) consumer of a track with `layers`. For a
    /// simulcast track, report the forwarded layer to the client (through
    /// `outbox`) whenever it changes.
    pub async fn new(consumer: C, track_id: dom::TrackId, layers: &[dom::Layer], outbox: mpsc::Sender<Outbound>, report: WantReporter, note: LayerNote) -> Result<Self> {
        let video = consumer.info().kind == Kind::Video;
        let ladder = (layers.len() > 1).then(|| Ladder::new(layers));
        let view = Arc::new(Mutex::new(View { cap: None, size: None, visible: true, resumed: false, forwarding: false, level: LevelCap::Free, priority: PRIORITY_NORMAL, current: None, trial: None }));
        if video {
            consumer.set_priority(PRIORITY_NORMAL).await?;
        }
        if let Some(ladder) = &ladder {
            let (tx, rx) = watch::channel(None);
            let seen = view.clone();
            consumer.watch_layers(Box::new(move |layer| {
                seen.lock().unwrap_or_else(PoisonError::into_inner).current = layer;
                tx.send_replace(layer);
            }));
            tokio::spawn(report_layers(consumer.info().id, rx, view.clone(), ladder.clone(), outbox, note));
        }
        Ok(Self { consumer, track_id, video, ladder, view, report })
    }

    fn view(&self) -> std::sync::MutexGuard<'_, View> {
        self.view.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Bring the consumer in line with the view: forwarded layer, paused
    /// or not, and the layer reported to the room.
    async fn sync(&self) -> Result<()> {
        let view = *self.view();
        if let Some(ladder) = &self.ladder {
            self.consumer.set_max_layer(ladder.effective(&view)).await?;
        }
        // `level` Off: no video (L2 non-priority, L4), or no audio either (L5).
        let forward = view.resumed && (view.visible || !self.video) && view.level != LevelCap::Off;
        if forward != view.forwarding {
            if forward {
                self.consumer.resume().await?;
            } else {
                self.consumer.pause().await?;
            }
            self.view().forwarding = forward;
        }
        if let Some(ladder) = &self.ladder {
            (self.report)(forward.then(|| ladder.effective(&view)));
        }
        Ok(())
    }

    /// `media.consumer_resume`: the client is ready to render.
    /// The client is ready: mark it, so the ladder can cap it before any
    /// video flows ([`Self::start`] then forwards).
    pub fn mark_resumed(&self) {
        self.view().resumed = true;
    }

    /// Bring the consumer in line after [`Self::mark_resumed`].
    pub async fn start(&self) -> Result<()> {
        self.sync().await
    }
}

/// What the ladder needs to know about one subscription.
#[derive(Debug, Clone)]
pub(crate) struct LadderView {
    pub track_id: dom::TrackId,
    pub video: bool,
    /// Simulcast layer count (0 or 1: a single stream).
    pub layers: u8,
    /// Visible and resumed: it would receive video.
    pub shown: bool,
    pub priority: u8,
    pub area: u64,
    /// The layer mediasoup forwards now.
    pub current: Option<u8>,
    /// The highest layer allowed (without a trial's cap).
    pub allowed: u8,
}

impl<C: Consumer> Subscription<C> {
    pub(crate) fn ladder_view(&self) -> LadderView {
        let view = *self.view();
        let layers = self.ladder.as_ref().map_or(0, |l| l.top() + 1);
        let allowed = self.ladder.as_ref().map_or(0, |l| l.allowed(&view));
        let area = view.size.map_or(u64::MAX, |(w, h)| u64::from(w) * u64::from(h));
        LadderView { track_id: self.track_id.clone(), video: self.video, layers, shown: view.visible && view.resumed, priority: view.priority, area, current: view.current, allowed }
    }

    /// Set or clear a trial-up's cap (simulcast only).
    pub(crate) async fn set_trial_cap(&self, cap: Option<u8>) -> Result<()> {
        if self.ladder.is_none() || self.view().trial == cap {
            return Ok(());
        }
        self.view().trial = cap;
        self.sync().await
    }

    /// Apply the ladder's cap (audio: only `Off` at L5); only touches the
    /// consumer when it changes.
    pub(crate) async fn set_level_cap(&self, cap: LevelCap) -> Result<()> {
        if self.view().level == cap {
            return Ok(());
        }
        self.view().level = cap;
        self.sync().await
    }
}

/// Send `subscription.layer` on changes, at most once per [`DEBOUNCE`],
/// carrying the latest layer. Ends with the consumer (its watcher, and so
/// the sender, is dropped with it).
async fn report_layers(consumer_id: String, mut rx: watch::Receiver<Option<u8>>, view: Arc<Mutex<View>>, ladder: Ladder, outbox: mpsc::Sender<Outbound>, note: LayerNote) {
    let mut sent: Option<Option<u8>> = None;
    while rx.changed().await.is_ok() {
        tokio::time::sleep(DEBOUNCE).await;
        let layer = *rx.borrow_and_update();
        if sent == Some(layer) {
            continue;
        }
        sent = Some(layer);
        let reason = ladder.reason(layer, &view.lock().unwrap_or_else(PoisonError::into_inner));
        // A full outbox means a slow client, which the room closes anyway.
        note(layer, reason);
        let _ = outbox.try_send(Outbound::Frame(w::subscription_layer_frame(&consumer_id, layer, reason)));
    }
}

impl<E: MediaEngine, V: TokenVerifier> Session<E, V> {
    /// `media.set_preference`: cap and priority. Each call replaces the
    /// whole preference (no `max_layer`: no cap; no `priority`: normal).
    pub(super) async fn set_preference(&self, req: wire::MediaSetPreferenceRequest) -> Result<Value> {
        let sub = self.member()?.subscription(&req.consumer_id)?;
        if sub.video {
            let priority = match req.priority {
                Some(wire::MediaSetPreferenceRequestPriority::Low) => PRIORITY_LOW,
                Some(wire::MediaSetPreferenceRequestPriority::High) => PRIORITY_HIGH,
                _ => PRIORITY_NORMAL,
            };
            sub.consumer.set_priority(priority).await?;
            sub.view().priority = priority;
        }
        if sub.ladder.is_some() {
            sub.view().cap = req.max_layer.map(w::layer_index);
            sub.sync().await?;
        }
        Ok(w::json(&wire::Empty {}))
    }

    /// `media.set_visibility`: hidden tiles get no video; the size picks
    /// the layer. A no-op on audio.
    pub(super) async fn set_visibility(&self, req: wire::MediaSetVisibilityRequest) -> Result<Value> {
        let sub = self.member()?.subscription(&req.consumer_id)?;
        if sub.video {
            let positive = |v: i64| u32::try_from(v).ok().filter(|v| *v > 0);
            let size = match req.size.map(|s| (positive(s.w), positive(s.h))) {
                Some((Some(w), Some(h))) => Some((w, h)),
                Some(_) => return Err(EngineError::BadRequest("size must be positive".into())),
                None => None,
            };
            {
                let mut view = sub.view();
                view.visible = req.visible;
                if size.is_some() {
                    view.size = size;
                }
            }
            sub.sync().await?;
        }
        Ok(w::json(&wire::Empty {}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> View {
        View { cap: None, size: None, visible: true, resumed: true, forwarding: true, level: LevelCap::Free, priority: PRIORITY_NORMAL, current: None, trial: None }
    }

    fn ladder() -> Ladder {
        let l = |index, w, h| dom::Layer { index, max_bitrate_bps: None, width: Some(w), height: Some(h) };
        Ladder::new(&[l(0, 320, 180), l(1, 640, 360), l(2, 1280, 720)])
    }

    #[test]
    fn size_picks_the_lowest_layer_that_covers_the_tile() {
        let l = ladder();
        assert_eq!(l.for_size((160, 90)), 0);
        assert_eq!(l.for_size((400, 225)), 0, "320 covers ¾ of 400");
        assert_eq!(l.for_size((640, 360)), 1);
        assert_eq!(l.for_size((1080, 2000)), 2, "longer side; capped at the top");
        let fallback = Ladder::new(&[dom::Layer { index: 0, max_bitrate_bps: None, width: None, height: None }; 3]);
        assert_eq!(fallback.sides, [320, 640, 1280]);
    }

    #[test]
    fn effective_layer_and_reasons() {
        use wire::SubscriptionLayerEventReason as R;
        let l = ladder();
        let small = View { size: Some((160, 90)), ..view() };
        assert_eq!(l.effective(&small), 0);
        assert_eq!(l.reason(Some(0), &small), R::Visibility);
        let capped = View { cap: Some(0), size: Some((160, 90)), ..view() };
        assert_eq!(l.reason(Some(0), &capped), R::Preference, "a tie is the app's cap");
        assert_eq!(l.reason(None, &View { visible: false, ..view() }), R::Visibility);
        assert_eq!(l.reason(None, &view()), R::Publisher);
        assert_eq!(l.reason(Some(1), &view()), R::Bandwidth);
    }
}
