//! Invitation replies of the room actor.

use allez_domain as dom;
use allez_media::RoomMedia;

use super::RoomActor;
use crate::error::EngineError;

impl<R: RoomMedia> RoomActor<R> {
    /// Apply an answer/cancel and return the invitation with its final
    /// status (the protocol replies with `InviteResult`).
    pub(super) fn close_invite(&mut self, invite_id: &str, command: dom::Command) -> Result<(dom::Invite, dom::InviteStatus), EngineError> {
        let invite = self.room.invites.get(invite_id).cloned();
        let events = self.room.handle(command)?;
        self.emit(&events);
        let status = events.iter().find_map(|e| match e {
            dom::Event::InviteUpdated { invite_id: id, status, .. } if id == invite_id => Some(*status),
            _ => None,
        });
        match (invite, status) {
            (Some(invite), Some(status)) => Ok((invite, status)),
            _ => Err(EngineError::Domain(dom::DomainError::InviteClosed)),
        }
    }
}
