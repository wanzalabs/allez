//! Publishing and subscribing rules.

use super::{DomainError, Event, Room};
use crate::access::Capability;
use crate::ids::{TrackId, UserId};
use crate::types::{MediaKind, Participant, Track, TrackSource, UnpublishReason};

impl Participant {
    /// Whether the participant has a live (unpaused) track of `kind`.
    pub fn publishes(&self, room: &Room, kind: MediaKind) -> bool {
        self.tracks.iter().filter_map(|t| room.tracks.get(t)).any(|t| t.kind == kind && !t.paused)
    }
}

impl Room {
    /// Check a publish *before* asking the media layer to accept it.
    pub fn authorize_publish(&self, user_id: &UserId, kind: MediaKind, source: TrackSource) -> Result<(), DomainError> {
        let who = self.participants.get(user_id).ok_or_else(|| DomainError::NotInRoom(user_id.clone()))?;
        let needed = match (kind, source) {
            (_, TrackSource::Screen) => Capability::PublishScreen,
            (MediaKind::Audio, _) => Capability::PublishAudio,
            (MediaKind::Video, _) => Capability::PublishVideo,
        };
        if !who.caps.has(&needed) {
            return Err(DomainError::Forbidden(needed));
        }
        let publishing_now = !who.tracks.is_empty();
        let publishers = self.participants.values().filter(|p| !p.tracks.is_empty()).count();
        if !publishing_now && publishers >= self.policy.limits.max_publishers {
            return Err(DomainError::PublisherLimit);
        }
        Ok(())
    }

    /// Check a subscription.
    pub fn authorize_subscribe(&self, user_id: &UserId, track_id: &TrackId) -> Result<(), DomainError> {
        let who = self.participants.get(user_id).ok_or_else(|| DomainError::NotInRoom(user_id.clone()))?;
        if !who.caps.has(&Capability::Subscribe) {
            return Err(DomainError::Forbidden(Capability::Subscribe));
        }
        if !self.tracks.contains_key(track_id) {
            return Err(DomainError::UnknownTrack(track_id.clone()));
        }
        Ok(())
    }

    pub(super) fn publish(&mut self, mut track: Track, connection: u64) -> Result<Vec<Event>, DomainError> {
        Track::check_layers(track.kind, track.source, &track.layers).map_err(DomainError::InvalidLayers)?;
        // A track produced while its kind is muted starts paused.
        track.paused |= self.starts_muted(&track.owner, track.kind, track.source);
        self.authorize_publish(&track.owner, track.kind, track.source)?;
        self.check_live(&track.owner, connection)?;
        let owner = self.participants.get_mut(&track.owner).ok_or_else(|| DomainError::NotInRoom(track.owner.clone()))?;
        owner.tracks.push(track.id.clone());
        self.tracks.insert(track.id.clone(), track.clone());
        Ok(vec![Event::TrackPublished { track, rev: self.next_rev() }])
    }

    pub(super) fn unpublish(&mut self, user_id: &UserId, connection: u64, track_id: &TrackId) -> Result<Vec<Event>, DomainError> {
        self.check_live(user_id, connection)?;
        let track = self.tracks.get(track_id).ok_or_else(|| DomainError::UnknownTrack(track_id.clone()))?;
        if &track.owner != user_id {
            return Err(DomainError::NotOwner(track_id.clone()));
        }
        self.tracks.remove(track_id);
        if let Some(owner) = self.participants.get_mut(user_id) {
            owner.tracks.retain(|t| t != track_id);
        }
        Ok(vec![Event::TrackUnpublished { track_id: track_id.clone(), owner: user_id.clone(), reason: UnpublishReason::Unpublished, rev: self.next_rev() }])
    }
}
