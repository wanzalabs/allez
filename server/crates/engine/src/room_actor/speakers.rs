//! Who is talking: the media layer's speaker detection, mapped
//! from audio producers to users and broadcast as `room.speakers` when it
//! changes. Momentary: not in the room's history.

use allez_domain as dom;
use allez_media::{RoomMedia, SpeakerUpdate};

use super::{RoomActor, RoomCommand};
use crate::wire as w;

/// The room's current speakers.
#[derive(Debug, Default)]
pub(super) struct Speakers {
    dominant: Option<dom::UserId>,
    speaking: Vec<dom::UserId>,
    /// Audio producers to add to detection after the current command.
    pending: Vec<String>,
}

impl<R: RoomMedia> RoomActor<R> {
    /// Route the media layer's speaker updates to this actor.
    pub(super) fn watch_speakers(&self) {
        let tx = self.self_tx.clone();
        self.media.watch_speakers(Box::new(move |update| {
            if let Some(tx) = tx.upgrade() {
                // A full queue drops one update; the next one corrects it.
                let _ = tx.try_send(RoomCommand::Speakers(update));
            }
        }));
    }

    fn owner_of(&self, producer_id: &str) -> Option<dom::UserId> {
        self.room
            .tracks
            .get(&dom::TrackId::new(producer_id.to_owned()))
            .map(|t| t.owner.clone())
    }

    pub(super) fn on_speakers(&mut self, update: SpeakerUpdate) {
        let changed = match update {
            SpeakerUpdate::Dominant(producer) => {
                let user = self.owner_of(&producer);
                let changed = user.is_some() && user != self.speakers.dominant;
                if changed {
                    if let Some(u) = &user {
                        self.inspect_dominant(u);
                    }
                    self.speakers.dominant = user;
                }
                changed
            }
            SpeakerUpdate::Speaking(producers) => {
                let mut users: Vec<dom::UserId> =
                    producers.iter().filter_map(|p| self.owner_of(p)).collect();
                users.sort();
                users.dedup();
                let changed = users != self.speakers.speaking;
                self.speakers.speaking = users;
                changed
            }
        };
        if changed {
            self.send_speakers();
        }
    }

    fn send_speakers(&mut self) {
        let frame = w::speakers_frame(self.speakers.dominant.as_ref(), &self.speakers.speaking);
        self.broadcast(&frame, None);
    }

    /// Who is talking now, for the inspector.
    pub(super) fn speakers_json(&self) -> serde_json::Value {
        serde_json::json!({ "dominant": self.speakers.dominant.as_ref().map(ToString::to_string), "speaking": self.speakers.speaking.iter().map(ToString::to_string).collect::<Vec<_>>() })
    }

    /// The current speakers for a joiner, if anyone has spoken.
    pub(super) fn speakers_now(&self) -> Option<String> {
        (self.speakers.dominant.is_some() || !self.speakers.speaking.is_empty())
            .then(|| w::speakers_frame(self.speakers.dominant.as_ref(), &self.speakers.speaking))
    }

    /// Microphones join detection when published; people who leave drop
    /// out of it.
    pub(super) fn speakers_on_event(&mut self, event: &dom::Event) {
        match event {
            dom::Event::TrackPublished { track, .. } if track.kind == dom::MediaKind::Audio => {
                self.speakers.pending.push(track.id.to_string());
            }
            dom::Event::ParticipantLeft { user_id, .. } => {
                self.inspect_left(user_id);
                let was = (self.speakers.dominant.clone(), self.speakers.speaking.len());
                if self.speakers.dominant.as_ref() == Some(user_id) {
                    self.speakers.dominant = None;
                }
                self.speakers.speaking.retain(|u| u != user_id);
                if was != (self.speakers.dominant.clone(), self.speakers.speaking.len()) {
                    self.send_speakers();
                }
            }
            _ => {}
        }
    }

    /// Add newly published microphones to detection (after each command).
    pub(super) async fn flush_speakers(&mut self) {
        for producer in std::mem::take(&mut self.speakers.pending) {
            if let Err(e) = self.media.observe_audio(&producer).await {
                tracing::warn!(producer, error = %e, "speaker detection: cannot observe");
            }
        }
    }
}
