//! Publisher-side simulcast: which layers anyone wants, and
//! `media.send_layers` to the publisher so it stops sending the rest.
//!
//! Wants are per-connection subscription state, so they live only here:
//! no revision, no history. They are cleared whenever the connection that
//! made them can no longer hold a consumer.

use std::collections::HashMap;

use allez_domain as dom;
use allez_media::RoomMedia;

use super::{RoomActor, RoomCommand};
use crate::wire as w;
use crate::Outbound;

/// One viewer's wanted layer for one track.
#[derive(Debug, Clone)]
struct Want {
    user: dom::UserId,
    connection: u64,
    layer: u8,
}

/// Wanted layers per track, and what each publisher was last told.
#[derive(Debug, Default)]
pub(super) struct Wants {
    /// track → consumer id → want.
    by_track: HashMap<dom::TrackId, HashMap<String, Want>>,
    /// track → max layer last sent to its publisher.
    sent: HashMap<dom::TrackId, u8>,
    /// track → generation of the running lowering hold. A hold only acts if
    /// it is still the current one: going back up cancels it, so a dip, a
    /// rise and a new dip don't lower early on the first dip's timer.
    holds: HashMap<dom::TrackId, u64>,
    next_hold: u64,
    /// track → (max layer before the last change, when it changed).
    changed: HashMap<dom::TrackId, (u8, std::time::Instant)>,
    /// Layers egress taps hold tracks at, one entry per hold
    /// (`u8::MAX`: the top); an HLS output and a recording may share one.
    pinned: HashMap<dom::TrackId, Vec<u8>>,
}

/// How long a newly raised layer ramps up before its rate means anything.
const RAMP: std::time::Duration = std::time::Duration::from_secs(4);

impl<R: RoomMedia> RoomActor<R> {
    /// A viewer's consumer now wants `layer` of `track_id` (`None`: nothing,
    /// e.g. hidden or gone). Ignored from a stale connection.
    pub(super) fn set_want(&mut self, user: dom::UserId, connection: u64, track_id: &dom::TrackId, consumer_id: String, layer: Option<u8>) {
        let current = self.room.participants.get(&user).is_some_and(|p| p.connection == connection);
        match layer {
            Some(layer) if current => {
                self.wants.by_track.entry(track_id.clone()).or_default().insert(consumer_id, Want { user, connection, layer });
            }
            _ => {
                if let Some(entries) = self.wants.by_track.get_mut(track_id) {
                    entries.remove(&consumer_id);
                }
            }
        }
        self.update_layers(track_id);
    }

    /// Each viewer's wanted layer of `track_id` (inspector).
    pub(super) fn wants_of(&self, track_id: &dom::TrackId) -> serde_json::Value {
        let wants = self.wants.by_track.get(track_id).map(|by| by.values().map(|w| serde_json::json!({ "user": w.user.to_string(), "layer": w.layer })).collect::<Vec<_>>()).unwrap_or_default();
        serde_json::Value::Array(wants)
    }

    /// Keep wants in step with the room: drop those whose connection or
    /// track is gone, and tell a new simulcast publisher what to send.
    pub(super) fn layers_on_event(&mut self, event: &dom::Event) {
        match event {
            dom::Event::TrackPublished { track, .. } if track.layers.len() > 1 => self.update_layers(&track.id),
            dom::Event::TrackUnpublished { track_id, .. } => {
                self.wants.by_track.remove(track_id);
                self.wants.sent.remove(track_id);
                self.wants.holds.remove(track_id);
                self.wants.changed.remove(track_id);
            }
            dom::Event::ParticipantLeft { user_id, .. } | dom::Event::ParticipantReconnecting { user_id, .. } => self.clear_wants(user_id, None),
            dom::Event::ConnectionReplaced { user_id, old_connection } => self.clear_wants(user_id, Some(*old_connection)),
            _ => {}
        }
    }

    /// A lowering hold expired: lower if it is still the current hold.
    pub(super) fn layers_check(&mut self, track_id: &dom::TrackId, hold: u64) {
        if self.wants.holds.get(track_id) != Some(&hold) {
            return; // cancelled by a rise, or superseded
        }
        self.wants.holds.remove(track_id);
        let (Some(wanted), Some(&sent)) = (self.wanted_layer(track_id), self.wants.sent.get(track_id)) else { return };
        if wanted < sent {
            self.send_layers(track_id, wanted);
        }
    }

    fn clear_wants(&mut self, user: &dom::UserId, connection: Option<u64>) {
        let mut touched = vec![];
        for (track_id, entries) in &mut self.wants.by_track {
            let before = entries.len();
            entries.retain(|_, w| &w.user != user || connection.is_some_and(|c| w.connection != c));
            if entries.len() != before {
                touched.push(track_id.clone());
            }
        }
        for track_id in touched {
            self.update_layers(&track_id);
        }
    }

    /// The highest layer anyone wants of a simulcast track (`r0` if none);
    /// `None` if the track is gone or not simulcast.
    fn wanted_layer(&self, track_id: &dom::TrackId) -> Option<u8> {
        let track = self.room.tracks.get(track_id).filter(|t| t.layers.len() > 1)?;
        let top = u8::try_from(track.layers.len() - 1).unwrap_or(u8::MAX);
        let pinned = self.wants.pinned.get(track_id).and_then(|p| p.iter().copied().max()).unwrap_or(0);
        let max = self.wants.by_track.get(track_id).and_then(|e| e.values().map(|w| w.layer).max()).unwrap_or(0);
        Some(max.max(pinned).min(top))
    }

    /// An egress tap holds `track_id` at its top layer (or lets go).
    pub(super) fn pin_layer(&mut self, track_id: &dom::TrackId, on: bool) {
        self.pin_at(track_id, u8::MAX, on);
    }

    /// An egress tap holds `track_id` at `layer` at least (or lets go).
    pub(super) fn pin_at(&mut self, track_id: &dom::TrackId, layer: u8, on: bool) {
        let holds = self.wants.pinned.entry(track_id.clone()).or_default();
        if on {
            holds.push(layer);
        } else if let Some(i) = holds.iter().position(|&l| l == layer) {
            holds.swap_remove(i);
        }
        if holds.is_empty() {
            self.wants.pinned.remove(track_id);
        }
        self.update_layers(track_id);
    }

    /// Raise at once; lower only after the hold (so scrolling doesn't flap
    /// the publisher's encoder).
    fn update_layers(&mut self, track_id: &dom::TrackId) {
        let Some(wanted) = self.wanted_layer(track_id) else { return };
        match self.wants.sent.get(track_id) {
            // Lower: start a hold unless one is already running.
            Some(&sent) if wanted < sent => {
                if !self.wants.holds.contains_key(track_id) {
                    self.start_layers_hold(track_id.clone());
                }
            }
            // Back up to what was sent: cancel any hold.
            Some(&sent) if wanted == sent => {
                self.wants.holds.remove(track_id);
            }
            _ => {
                self.wants.holds.remove(track_id);
                self.send_layers(track_id, wanted);
            }
        }
    }

    fn start_layers_hold(&mut self, track_id: dom::TrackId) {
        let Some(tx) = self.self_tx.upgrade() else { return };
        self.wants.next_hold += 1;
        let hold = self.wants.next_hold;
        self.wants.holds.insert(track_id.clone(), hold);
        let wait = self.timing.layer_hold;
        tokio::spawn(async move {
            tokio::time::sleep(wait).await;
            let _ = tx.send(RoomCommand::LayersCheck { track_id, hold }).await;
        });
    }

    /// The highest layer of `track_id` whose measured rate is real: the
    /// publisher was told to send it, and not just now (a layer switched off
    /// measures a decaying tail; one switched on measures its ramp).
    pub(super) fn measurable_layer(&self, track_id: &dom::TrackId) -> u8 {
        let Some(&sent) = self.wants.sent.get(track_id) else { return u8::MAX };
        match self.wants.changed.get(track_id) {
            Some(&(before, at)) if at.elapsed() < RAMP => sent.min(before),
            _ => sent,
        }
    }

    fn send_layers(&mut self, track_id: &dom::TrackId, layer: u8) {
        if let Some(before) = self.wants.sent.insert(track_id.clone(), layer) {
            self.wants.changed.insert(track_id.clone(), (before, std::time::Instant::now()));
        }
        let Some(owner) = self.room.tracks.get(track_id).map(|t| t.owner.clone()) else { return };
        let (Some(link), Some(frame)) = (self.members.get(&owner), w::send_layers_frame(track_id.as_str(), layer)) else { return };
        tracing::debug!(track = %track_id, layer, "send layers");
        let _ = link.outbox.try_send(Outbound::Frame(frame));
    }
}
