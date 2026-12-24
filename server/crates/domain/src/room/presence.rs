//! Presence: connect (join / resume / takeover / replace), disconnect,
//! grace expiry, leave.
//!
//! Every participant is owned by exactly one connection number. Requests
//! from any other connection are ignored, so a stale socket that closes late
//! can never evict the connection that replaced it.

use super::{DomainError, Event, Profile, Room};
use crate::access::{Capabilities, Role};
use crate::ids::UserId;
use crate::types::{LeaveReason, Participant, UnpublishReason};

/// A connection asking to be in the room.
#[derive(Debug, Clone)]
pub struct ConnectRequest {
    /// Who.
    pub user_id: UserId,
    /// Display name.
    pub name: String,
    /// App metadata from the token: a JSON object, as text.
    pub meta: Option<String>,
    /// Role from the token.
    pub role: Role,
    /// Granted capabilities.
    pub caps: Capabilities,
    /// The token's own capability list (see [`Participant::token_caps`]).
    pub token_caps: Option<Vec<crate::access::Capability>>,
    /// Client's stable device id.
    pub device_id: String,
    /// Session id to use if this is a brand-new participant.
    pub new_session_id: String,
    /// Session id the client wants to resume, if any.
    pub resume_session_id: Option<String>,
    /// This connection's number.
    pub connection: u64,
    /// Server time (ms).
    pub now_ms: u64,
}

/// How the connection was admitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectOutcome {
    /// New participant.
    Joined,
    /// Came back within the grace period with the right session id: the
    /// client may receive a diff instead of a snapshot.
    Resumed,
    /// Came back within the grace period without the session id.
    TookOver,
    /// A live connection was replaced by this one (same device or session).
    Replaced {
        /// Whether the session id matched (diff allowed).
        session_matched: bool,
    },
}

impl ConnectOutcome {
    /// Whether the client may be sent a diff instead of a full snapshot.
    pub fn allows_diff(self) -> bool {
        matches!(self, Self::Resumed | Self::Replaced { session_matched: true })
    }
}

/// Result of a successful connect.
#[derive(Debug, Clone)]
pub struct Connected {
    /// How it was admitted.
    pub outcome: ConnectOutcome,
    /// The participant's session id (kept across resumes).
    pub session_id: String,
    /// Events to apply/broadcast (including `ConnectionReplaced`).
    pub events: Vec<Event>,
}

impl Room {
    /// Admit a connection: join, resume, take over or replace.
    pub fn connect(&mut self, req: ConnectRequest) -> Result<Connected, DomainError> {
        self.check_admission(&req.user_id, req.now_ms)?;
        let user_id = req.user_id.clone();
        let mut connected = self.admit(req)?;
        connected.events.extend(self.mute_reminders(&user_id));
        Ok(connected)
    }

    /// Whether someone new could join now: it hasn't ended, they aren't
    /// banned and it isn't full.
    pub fn may_join(&self, user_id: &UserId, role: Role, now_ms: u64) -> Result<(), DomainError> {
        self.check_admission(user_id, now_ms)?;
        self.check_seat(role)
    }

    /// A hidden person needs no seat: "room full" would give them away.
    fn check_seat(&self, role: Role) -> Result<(), DomainError> {
        let taken = self.participants.values().filter(|p| p.role.is_visible()).count();
        if role.is_visible() && taken >= self.policy.limits.max_participants {
            return Err(DomainError::RoomFull);
        }
        Ok(())
    }

    /// Someone in the room, as far as the others in it may know.
    pub(super) fn visible(&self, user_id: &UserId) -> Result<&Participant, DomainError> {
        self.participants.get(user_id).filter(|p| p.role.is_visible()).ok_or_else(|| DomainError::NotInRoom(user_id.clone()))
    }

    fn admit(&mut self, req: ConnectRequest) -> Result<Connected, DomainError> {
        let Some(existing) = self.participants.get(&req.user_id) else {
            return self.join_new(req);
        };
        let session_matched = req.resume_session_id.as_deref() == Some(existing.session_id.as_str());
        let same_device = existing.device_id == req.device_id;
        let was_reconnecting = existing.reconnecting;
        let current_connection = existing.connection;
        let (outcome, old_connection) = if was_reconnecting {
            (if session_matched { ConnectOutcome::Resumed } else { ConnectOutcome::TookOver }, None)
        } else if session_matched || same_device {
            (ConnectOutcome::Replaced { session_matched }, Some(current_connection))
        } else {
            return Err(DomainError::AlreadyJoined(req.user_id));
        };

        let mut events = Vec::new();
        if existing.role.is_visible() != req.role.is_visible() {
            // To the others they leave, or arrive: do just that.
            self.check_seat(req.role)?;
            events.extend(old_connection.map(|old_connection| Event::ConnectionReplaced { user_id: req.user_id.clone(), old_connection }));
            events.extend(self.remove(&req.user_id, LeaveReason::Replaced));
            let mut joined = self.join_new(req)?;
            joined.events.splice(0..0, events);
            return Ok(joined);
        }
        if let Some(old_connection) = old_connection {
            // The old connection's transports are going away with it.
            events.extend(self.drop_tracks(&req.user_id, UnpublishReason::TransportClosed));
            events.push(Event::ConnectionReplaced { user_id: req.user_id.clone(), old_connection });
        }
        let who = self.participants.get_mut(&req.user_id).expect("checked above");
        who.connection = req.connection;
        who.device_id.clone_from(&req.device_id);
        who.reconnecting = false;
        let session_id = who.session_id.clone();
        if was_reconnecting {
            events.push(Event::ParticipantReconnected { user_id: req.user_id.clone(), rev: self.next_rev() });
        }
        events.extend(self.regrant(&req));
        Ok(Connected { outcome, session_id, events })
    }

    /// Every rejoin (resume, takeover, replace) presents a token: take its
    /// capability list, and its name, metadata and role where the token's
    /// changed.
    /// A role the room set (promotion, demotion) outlives a fresh token that
    /// still carries the old role. A role or caps change is broadcast as
    /// `RoleChanged` from the server, a new name as `ParticipantUpdated`.
    fn regrant(&mut self, req: &ConnectRequest) -> Vec<Event> {
        let mut events = self.reprofile(&req.user_id, Profile { name: req.name.clone(), meta: req.meta.clone() });
        let who = self.participants.get_mut(&req.user_id).expect("caller checked");
        who.token_caps.clone_from(&req.token_caps);
        let token_role_changed = who.token_role != req.role;
        who.token_role = req.role;
        if token_role_changed && who.role != req.role {
            events.extend(self.change_role(&req.user_id, req.role, None));
            return events;
        }
        let caps = Capabilities::granted(who.role, who.token_caps.as_deref());
        if caps == who.caps {
            return events;
        }
        who.caps = caps.clone();
        let role = who.role;
        events.push(Event::RoleChanged { user_id: req.user_id.clone(), from: role, role, caps, by: None, rev: self.next_rev() });
        events
    }

    fn join_new(&mut self, req: ConnectRequest) -> Result<Connected, DomainError> {
        self.check_seat(req.role)?;
        let idx = self.next_idx;
        // `SERVER_IDX` is the server's own (data samples from the Server API).
        self.next_idx = match self.next_idx.wrapping_add(1) {
            crate::SERVER_IDX => 0,
            next => next,
        };
        let participant = Participant {
            user_id: req.user_id.clone(),
            idx,
            token_profile: Profile { name: req.name.clone(), meta: req.meta.clone() },
            name: req.name,
            meta: req.meta,
            role: req.role,
            token_role: req.role,
            caps: req.caps,
            token_caps: req.token_caps,
            joined_at_ms: req.now_ms,
            tracks: vec![],
            device_id: req.device_id,
            session_id: req.new_session_id.clone(),
            connection: req.connection,
            reconnecting: false,
        };
        self.participants.insert(req.user_id, participant.clone());
        let events = vec![Event::ParticipantJoined { participant, rev: self.next_rev() }];
        Ok(Connected { outcome: ConnectOutcome::Joined, session_id: req.new_session_id, events })
    }

    fn owns(&self, user_id: &UserId, connection: u64) -> bool {
        self.participants.get(user_id).is_some_and(|p| p.connection == connection)
    }

    pub(super) fn disconnect(&mut self, user_id: &UserId, connection: u64) -> Vec<Event> {
        if !self.owns(user_id, connection) || self.participants[user_id].reconnecting {
            return vec![];
        }
        // Their WebRTC transports died with the connection.
        let mut events = self.drop_tracks(user_id, UnpublishReason::TransportClosed);
        if let Some(who) = self.participants.get_mut(user_id) {
            who.reconnecting = true;
        }
        events.push(Event::ParticipantReconnecting { user_id: user_id.clone(), rev: self.next_rev() });
        events
    }

    pub(super) fn grace_expired(&mut self, user_id: &UserId, connection: u64) -> Vec<Event> {
        let still_gone = self.participants.get(user_id).is_some_and(|p| p.reconnecting && p.connection == connection);
        if !still_gone {
            return vec![];
        }
        self.remove(user_id, LeaveReason::Timeout)
    }

    pub(super) fn leave(&mut self, user_id: &UserId, reason: LeaveReason, connection: Option<u64>) -> Result<Vec<Event>, DomainError> {
        if !self.participants.contains_key(user_id) {
            return Err(DomainError::NotInRoom(user_id.clone()));
        }
        if connection.is_some_and(|c| !self.owns(user_id, c)) {
            return Ok(vec![]);
        }
        Ok(self.remove(user_id, reason))
    }

    /// The single removal path (leave, grace expiry, kick): drops tracks and
    /// cancels the user's pending invitations.
    pub(super) fn remove(&mut self, user_id: &UserId, reason: LeaveReason) -> Vec<Event> {
        let mut events = self.drop_tracks(user_id, UnpublishReason::Left);
        events.extend(self.cancel_invites_of(user_id));
        let hidden = self.participants.remove(user_id).is_some_and(|p| !p.role.is_visible());
        events.push(Event::ParticipantLeft { user_id: user_id.clone(), reason, hidden, rev: self.next_rev() });
        events
    }
}
