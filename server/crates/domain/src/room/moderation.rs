//! Moderation: kick + ban, mute / mute-all, owner pause /
//! resume, end room. Mutes live on the participant (per kind), so
//! reconnecting or producing again can't bypass them.

use super::{DomainError, Event, Room};
use crate::access::{Capability, Role};
use crate::ids::{TrackId, UserId};
use crate::types::{LeaveReason, MediaKind, Mute, Orientation, TrackSource};

fn kind_of(source: TrackSource, kind: MediaKind) -> MediaKind {
    if source == TrackSource::Screen {
        MediaKind::Video
    } else {
        kind
    }
}

impl Room {
    fn require(&self, user: &UserId, connection: u64, cap: Capability) -> Result<(), DomainError> {
        self.check_live(user, connection)?;
        if self.participants[user].caps.has(&cap) {
            Ok(())
        } else {
            Err(DomainError::Forbidden(cap))
        }
    }

    /// Moderation targets must exist and be neither the host nor the actor.
    fn check_target(&self, actor: &UserId, target: &UserId) -> Result<(), DomainError> {
        if actor == target || self.visible(target)?.role == Role::Host {
            return Err(DomainError::InvalidTarget);
        }
        Ok(())
    }

    /// Admission check for joins: not ended, not banned.
    pub(super) fn check_admission(&self, user: &UserId, now_ms: u64) -> Result<(), DomainError> {
        if self.ended {
            return Err(DomainError::RoomEnded);
        }
        if self.bans.get(user).is_some_and(|until| now_ms < *until) {
            return Err(DomainError::Banned);
        }
        Ok(())
    }

    pub(super) fn kick(&mut self, actor: &UserId, connection: u64, target: &UserId, reason: Option<String>, ban_ms: Option<u64>, now_ms: u64) -> Result<Vec<Event>, DomainError> {
        self.require(actor, connection, Capability::Moderate)?;
        self.check_target(actor, target)?;
        Ok(self.remove_kicked(target, reason, ban_ms, now_ms))
    }

    /// Kick `target` (checked by the caller), banning them for `ban_ms`.
    pub(super) fn remove_kicked(&mut self, target: &UserId, reason: Option<String>, ban_ms: Option<u64>, now_ms: u64) -> Vec<Event> {
        let ban_until = ban_ms.filter(|ms| *ms > 0).map(|ms| now_ms + ms);
        if let Some(until) = ban_until {
            self.bans.insert(target.clone(), until);
        }
        let mut events = vec![Event::Kicked { user_id: target.clone(), reason, ban_until }];
        events.extend(self.remove(target, LeaveReason::Kicked));
        events
    }

    pub(super) fn mute(&mut self, actor: &UserId, connection: u64, target: &UserId, kind: MediaKind, allow_unmute: bool) -> Result<Vec<Event>, DomainError> {
        self.require(actor, connection, Capability::Moderate)?;
        self.check_target(actor, target)?;
        Ok(self.apply_mute(actor, target, kind, allow_unmute))
    }

    pub(super) fn mute_all(&mut self, actor: &UserId, connection: u64, kind: MediaKind, roles: &[Role], allow_unmute: bool) -> Result<Vec<Event>, DomainError> {
        self.require(actor, connection, Capability::Moderate)?;
        let targets: Vec<UserId> = self.participants.values().filter(|p| &p.user_id != actor && p.role != Role::Host && roles.contains(&p.role)).map(|p| p.user_id.clone()).collect();
        Ok(targets.iter().flat_map(|t| self.apply_mute(actor, t, kind, allow_unmute)).collect())
    }

    /// Mute (or, with `allow_unmute` on an existing mute, lift the hold).
    fn apply_mute(&mut self, actor: &UserId, target: &UserId, kind: MediaKind, allow_unmute: bool) -> Vec<Event> {
        if let Some(existing) = self.mutes.get_mut(&(target.clone(), kind)) {
            if allow_unmute && !existing.allow_unmute {
                existing.allow_unmute = true;
                return vec![Event::UnmuteAllowed { user_id: target.clone(), kind, rev: self.next_rev() }];
            }
            if existing.allow_unmute == allow_unmute {
                return vec![]; // muted like this already: nothing to tell again
            }
            existing.allow_unmute = false;
        } else {
            self.mutes.insert((target.clone(), kind), Mute { by: actor.clone(), allow_unmute });
        }
        let mut events = self.pause_tracks_of(target, kind);
        events.push(Event::MediaMuted { user_id: target.clone(), kind, by: actor.clone(), allow_unmute, rev: self.next_rev() });
        events
    }

    /// Nobody can switch on someone else's microphone or camera, only ask.
    /// Whoever has it on already isn't asked.
    pub(super) fn ask_unmute(&mut self, actor: &UserId, connection: u64, target: Option<UserId>, kind: MediaKind) -> Result<Vec<Event>, DomainError> {
        self.require(actor, connection, Capability::Moderate)?;
        let targets = match target {
            Some(target) => {
                self.check_target(actor, &target)?;
                if !self.may_send(&target, kind) {
                    return Err(DomainError::InvalidTarget);
                }
                vec![target]
            }
            None => self.participants.values().filter(|p| &p.user_id != actor && p.role != Role::Host && self.may_send(&p.user_id, kind)).map(|p| p.user_id.clone()).collect(),
        };
        let mut events = vec![];
        for user_id in targets.into_iter().filter(|t| !self.sends(t, kind)).collect::<Vec<_>>() {
            if let Some(mute) = self.mutes.get_mut(&(user_id.clone(), kind)) {
                mute.allow_unmute = true;
            }
            events.push(Event::UnmuteAsked { user_id, kind, by: actor.clone(), rev: self.next_rev() });
        }
        Ok(events)
    }

    fn may_send(&self, user: &UserId, kind: MediaKind) -> bool {
        let cap = if kind == MediaKind::Audio { Capability::PublishAudio } else { Capability::PublishVideo };
        self.participants.get(user).is_some_and(|p| p.caps.has(&cap))
    }

    /// Whether a camera or microphone is on (a shared screen isn't one).
    fn sends(&self, user: &UserId, kind: MediaKind) -> bool {
        self.tracks.values().any(|t| &t.owner == user && t.source != TrackSource::Screen && t.kind == kind && !t.paused)
    }

    fn pause_tracks_of(&mut self, owner: &UserId, kind: MediaKind) -> Vec<Event> {
        let ids: Vec<TrackId> = self.tracks.values().filter(|t| &t.owner == owner && kind_of(t.source, t.kind) == kind && !t.paused).map(|t| t.id.clone()).collect();
        ids.into_iter().map(|id| self.set_paused(&id, true)).collect()
    }

    fn set_paused(&mut self, track_id: &TrackId, paused: bool) -> Event {
        if let Some(t) = self.tracks.get_mut(track_id) {
            t.paused = paused;
        }
        Event::TrackUpdated { track_id: track_id.clone(), paused, rev: self.next_rev() }
    }

    fn own_track(&self, user: &UserId, connection: u64, track_id: &TrackId) -> Result<MediaKind, DomainError> {
        self.check_live(user, connection)?;
        let t = self.tracks.get(track_id).ok_or_else(|| DomainError::UnknownTrack(track_id.clone()))?;
        if &t.owner != user {
            return Err(DomainError::NotOwner(track_id.clone()));
        }
        Ok(kind_of(t.source, t.kind))
    }

    pub(super) fn pause_track(&mut self, user: &UserId, connection: u64, track_id: &TrackId) -> Result<Vec<Event>, DomainError> {
        self.own_track(user, connection, track_id)?;
        if self.tracks[track_id].paused {
            return Ok(vec![]);
        }
        Ok(vec![self.set_paused(track_id, true)])
    }

    /// The owner says a video track turned portrait or landscape; no event if unchanged (or audio).
    pub(super) fn set_track_orientation(&mut self, user: &UserId, connection: u64, track_id: &TrackId, orientation: Orientation) -> Result<Vec<Event>, DomainError> {
        self.own_track(user, connection, track_id)?;
        let t = self.tracks.get_mut(track_id).ok_or_else(|| DomainError::UnknownTrack(track_id.clone()))?;
        // Audio has no orientation; nothing to tell.
        if t.kind != MediaKind::Video || t.orientation == Some(orientation) {
            return Ok(vec![]);
        }
        t.orientation = Some(orientation);
        Ok(vec![Event::TrackOrientation { track_id: track_id.clone(), orientation, rev: self.next_rev() }])
    }

    pub(super) fn resume_track(&mut self, user: &UserId, connection: u64, track_id: &TrackId) -> Result<Vec<Event>, DomainError> {
        let kind = self.own_track(user, connection, track_id)?;
        let key = (user.clone(), kind);
        if self.mutes.get(&key).is_some_and(|m| !m.allow_unmute) {
            return Err(DomainError::MutedByModerator);
        }
        self.mutes.remove(&key); // resuming clears an allowed mute
        if !self.tracks[track_id].paused {
            return Ok(vec![]);
        }
        Ok(vec![self.set_paused(track_id, false)])
    }

    pub(super) fn end_room(&mut self, user: &UserId, connection: u64) -> Result<Vec<Event>, DomainError> {
        self.require(user, connection, Capability::RoomEnd)?;
        Ok(self.end_now(false))
    }

    /// End the room (checked by the caller); a second end is a no-op.
    pub(super) fn end_now(&mut self, by_api: bool) -> Vec<Event> {
        if self.ended {
            return vec![];
        }
        self.ended = true;
        vec![Event::RoomEnded { rev: self.next_rev(), by_api }]
    }

    /// Whether a new track of `kind` from `owner` must start paused (muted).
    pub(super) fn starts_muted(&self, owner: &UserId, kind: MediaKind, source: TrackSource) -> bool {
        self.mutes.contains_key(&(owner.clone(), kind_of(source, kind)))
    }

    /// `media.muted` reminders for a (re)connected participant (snapshots
    /// carry no mute state). They restate state rather than change it, so
    /// they don't advance the revision and aren't history.
    pub(super) fn mute_reminders(&self, user: &UserId) -> Vec<Event> {
        [MediaKind::Audio, MediaKind::Video]
            .into_iter()
            .filter_map(|kind| self.mutes.get(&(user.clone(), kind)).map(|m| Event::MediaMuted { user_id: user.clone(), kind, by: m.by.clone(), allow_unmute: m.allow_unmute, rev: self.rev }))
            .collect()
    }
}
