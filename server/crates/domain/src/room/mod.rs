//! The room aggregate: a pure state machine. Commands go in, events (or a
//! rule violation) come out. No I/O, no clocks, no async.
//!
//! Presence (connect / disconnect / grace / leave) lives in [`presence`];
//! publishing in [`media`].

mod chat;
mod events;
mod invites;
mod media;
mod moderation;
mod presence;
mod profile;
mod state;

use std::collections::{BTreeMap, HashMap};

use crate::ids::{RoomId, TrackId, UserId};
use crate::policy::Policy;
use crate::types::{MediaKind, Mute, Participant, Track, UnpublishReason};

pub(crate) use chat::ChatLog;
pub use chat::{ChatMessage, ChatPost, Posted};
pub use events::{Command, DomainError, Event};
pub use invites::{Invite, InviteCreate, InviteKind, InviteStatus};
pub use presence::{ConnectOutcome, ConnectRequest, Connected};
pub use profile::{Profile, MAX_META_BYTES};
pub use state::StateEntry;

/// The room aggregate.
#[derive(Debug, Clone)]
pub struct Room {
    /// Room id.
    pub id: RoomId,
    /// Revision; increases on every visible change.
    pub rev: u64,
    /// Participants by user id.
    pub participants: BTreeMap<UserId, Participant>,
    /// Published tracks by id.
    pub tracks: BTreeMap<TrackId, Track>,
    /// Shared state by key.
    pub state: BTreeMap<String, StateEntry>,
    /// Pending invitations by id.
    pub invites: BTreeMap<String, Invite>,
    /// Banned users and when their ban ends (server ms).
    pub bans: BTreeMap<UserId, u64>,
    /// Moderator mutes by user and kind. Kept on the room, not the
    /// participant, so leaving and rejoining can't shed them.
    pub mutes: HashMap<(UserId, MediaKind), Mute>,
    /// The room was ended; it admits nobody.
    pub ended: bool,
    /// Rules.
    pub policy: Policy,
    pub(crate) chat: ChatLog,
    next_idx: u16,
}

impl Room {
    /// An empty room.
    pub fn new(id: RoomId, policy: Policy) -> Self {
        Self {
            id,
            rev: 0,
            participants: BTreeMap::new(),
            tracks: BTreeMap::new(),
            state: BTreeMap::new(),
            invites: BTreeMap::new(),
            bans: BTreeMap::new(),
            mutes: HashMap::new(),
            ended: false,
            policy,
            chat: ChatLog::default(),
            next_idx: 0,
        }
    }

    /// The participant exists, is owned by `connection`, and is not reconnecting.
    pub(crate) fn check_live(&self, user_id: &UserId, connection: u64) -> Result<(), DomainError> {
        let who = self.participants.get(user_id).ok_or_else(|| DomainError::NotInRoom(user_id.clone()))?;
        if who.connection != connection || who.reconnecting {
            return Err(DomainError::StaleConnection);
        }
        Ok(())
    }

    /// Whether nobody is in the room.
    pub fn is_empty(&self) -> bool {
        self.participants.is_empty()
    }

    /// Apply a command. On error the room is unchanged.
    pub fn handle(&mut self, command: Command) -> Result<Vec<Event>, DomainError> {
        match command {
            Command::Disconnect { user_id, connection } => Ok(self.disconnect(&user_id, connection)),
            Command::GraceExpired { user_id, connection } => Ok(self.grace_expired(&user_id, connection)),
            Command::Leave { user_id, reason, connection } => self.leave(&user_id, reason, connection),
            Command::Publish { track, connection } => self.publish(track, connection),
            Command::Unpublish { user_id, connection, track_id } => self.unpublish(&user_id, connection, &track_id),
            Command::SetState { user_id, connection, key, value, if_rev } => self.set_state(&user_id, connection, key, value, if_rev),
            Command::DeleteState { user_id, connection, key, if_rev } => self.delete_state(&user_id, connection, &key, if_rev),
            Command::DeleteChat { user_id, connection, message_id } => self.delete_chat(&user_id, connection, &message_id),
            Command::ClearChat { user_id, connection } => self.clear_chat(&user_id, connection),
            Command::RespondInvite { user_id, connection, invite_id, accept } => self.respond_invite(&user_id, connection, &invite_id, accept),
            Command::CancelInvite { user_id, connection, invite_id } => self.cancel_invite(&user_id, connection, &invite_id),
            Command::ExpireInvite { invite_id } => Ok(self.expire_invite(&invite_id)),
            Command::SetRole { user_id, connection, target, role } => self.set_role(&user_id, connection, &target, role),
            Command::Kick { user_id, connection, target, reason, ban_ms, now_ms } => self.kick(&user_id, connection, &target, reason, ban_ms, now_ms),
            Command::Mute { user_id, connection, target, kind, allow_unmute } => self.mute(&user_id, connection, &target, kind, allow_unmute),
            Command::MuteAll { user_id, connection, kind, roles, allow_unmute } => self.mute_all(&user_id, connection, kind, &roles, allow_unmute),
            Command::AskUnmute { user_id, connection, target, kind } => self.ask_unmute(&user_id, connection, target, kind),
            Command::PauseTrack { user_id, connection, track_id } => self.pause_track(&user_id, connection, &track_id),
            Command::ResumeTrack { user_id, connection, track_id } => self.resume_track(&user_id, connection, &track_id),
            Command::SetTrackOrientation { user_id, connection, track_id, orientation } => self.set_track_orientation(&user_id, connection, &track_id, orientation),
            Command::UpdateSelf { user_id, connection, name, meta } => self.update_self(&user_id, connection, name, meta),
            Command::EndRoom { user_id, connection } => self.end_room(&user_id, connection),
            Command::ServerEndRoom => Ok(self.end_now(true)),
            Command::ServerPatchState { set, delete } => self.server_patch_state(set, &delete),
            Command::ServerKick { target, reason, ban_ms, now_ms } => {
                if !self.participants.contains_key(&target) {
                    return Err(DomainError::NotInRoom(target));
                }
                Ok(self.remove_kicked(&target, reason, ban_ms, now_ms))
            }
        }
    }

    pub(crate) fn next_rev(&mut self) -> u64 {
        self.rev += 1;
        self.rev
    }

    /// Remove every track `user_id` owns; returns the unpublish events.
    pub(crate) fn drop_tracks(&mut self, user_id: &UserId, reason: UnpublishReason) -> Vec<Event> {
        let owned = self.participants.get_mut(user_id).map(|p| std::mem::take(&mut p.tracks)).unwrap_or_default();
        let mut events = Vec::with_capacity(owned.len());
        for track_id in owned {
            if self.tracks.remove(&track_id).is_some() {
                let rev = self.next_rev();
                events.push(Event::TrackUnpublished { track_id, owner: user_id.clone(), reason, rev });
            }
        }
        events
    }
}
