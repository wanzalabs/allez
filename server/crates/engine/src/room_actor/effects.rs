//! Moderation side effects of the room actor: producer
//! pause/resume, kicking a member, ending the room.

use allez_domain as dom;
use allez_media::{Producer as _, RoomMedia};

use super::RoomActor;
use crate::wire as w;
use crate::Outbound;

impl<R: RoomMedia> RoomActor<R> {
    /// Send `room.kicked`, then close the member's connection with 4003.
    /// A reconnecting member has no link: there is simply nothing to send.
    pub(super) fn kick_member(&mut self, user_id: &dom::UserId, reason: Option<&str>, ban_until: Option<u64>) {
        let Some(link) = self.members.remove(user_id) else {
            return;
        };
        tracing::info!(user = %user_id, banned = ban_until.is_some(), "kicked");
        // Same ordered outbox as the session's own frames, so the event
        // arrives before the close the session sends in response.
        let _ = link.outbox.try_send(Outbound::Frame(w::kicked_frame(reason, ban_until)));
        let _ = link.close.try_send((4003, "kicked"));
    }

    /// Close every member with 4010 (after `room.ended` went out).
    pub(super) fn close_all(&mut self) {
        for (user_id, link) in self.members.drain() {
            tracing::debug!(user = %user_id, "closing: room ended");
            let _ = link.close.try_send((4010, "room ended"));
        }
    }

    /// Apply queued producer pauses/resumes. Called after each command, so
    /// the room state is never left half-applied while media calls run.
    pub(super) async fn flush_media(&mut self) {
        for (track_id, paused) in std::mem::take(&mut self.media_ops) {
            let Some(producer) = self.producers.get(&track_id) else {
                continue;
            };
            let result = if paused { producer.pause().await } else { producer.resume().await };
            if let Err(e) = result {
                tracing::warn!(track = %track_id, paused, error = %e, "producer pause/resume failed");
            }
        }
    }
}
