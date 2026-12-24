//! Applying domain commands and their side effects: producers, closes,
//! timers, history and fan-out.

use std::collections::HashMap;
use std::time::Duration;

use allez_domain as dom;
use allez_media::RoomMedia;
use allez_protocol as wire;
use tokio::sync::{mpsc, oneshot};

use super::{RoomActor, RoomCommand};
use crate::error::EngineError;
use crate::wire as w;

impl<R: RoomMedia> RoomActor<R> {
    /// Apply a domain command and emit its events; returns how many events.
    pub(super) fn apply(&mut self, command: dom::Command) -> Result<usize, EngineError> {
        let events = self.room.handle(command)?;
        self.emit(&events);
        Ok(events.len())
    }

    /// Side effects of events: drop producers, close replaced connections,
    /// record history, broadcast.
    pub(super) fn emit(&mut self, events: &[dom::Event]) {
        let mut demoted: HashMap<dom::UserId, Vec<String>> = HashMap::new();
        let mut ended = false;
        for event in events {
            self.layers_on_event(event);
            self.hook_event(event);
            self.data_on_event(event);
            self.speakers_on_event(event);
            self.inspect_event(event);
            match event {
                dom::Event::TrackUpdated { track_id, paused, .. } => self.media_ops.push((track_id.clone(), *paused)),
                dom::Event::Kicked { user_id, reason, ban_until } => self.kick_member(user_id, reason.as_deref(), *ban_until),
                dom::Event::RoomEnded { .. } => ended = true,
                dom::Event::TrackUnpublished { track_id, owner, reason, .. } => {
                    self.producers.remove(track_id);
                    if *reason == dom::UnpublishReason::Demoted {
                        demoted.entry(owner.clone()).or_default().push(track_id.to_string());
                    }
                }
                dom::Event::InviteCreated { invite, .. } => self.start_invite_timer(invite),
                dom::Event::ConnectionReplaced { user_id, old_connection } => {
                    if let Some(old) = self.members.remove(user_id) {
                        tracing::info!(user = %user_id, old_connection, "connection replaced");
                        let _ = old.close.try_send((4009, "replaced by a newer connection"));
                    }
                }
                _ => {}
            }
            if let Some(b) = w::event_frame(event, &self.room) {
                self.broadcast(&b.frame, b.audience.as_deref());
                self.history.push(b.rev, b.frame, b.audience);
            }
        }
        for (user_id, track_ids) in demoted {
            self.command_media_stop(&user_id, track_ids);
        }
        if ended {
            self.close_all();
        }
    }

    /// Tell a demoted member to stop the capture behind tracks the server
    /// already closed. Fire and forget: the reply is not awaited.
    pub(super) fn command_media_stop(&mut self, user_id: &dom::UserId, track_ids: Vec<String>) {
        let Some(link) = self.members.get(user_id) else {
            return;
        };
        self.commands += 1;
        let id = format!("s-{}", self.commands);
        let payload = wire::MediaStopCommand { track_ids, reason: wire::MediaStopCommandReason::Demoted };
        let _ = link.outbox.try_send(crate::Outbound::Frame(w::frame("media.stop", Some(&id), None, w::json(&payload))));
    }

    pub(super) fn start_invite_timer(&self, invite: &dom::Invite) {
        let Some(tx) = self.self_tx.upgrade() else {
            return;
        };
        let wait = Duration::from_millis(invite.expires_ms.saturating_sub(invite.created_ms));
        let invite_id = invite.id.clone();
        tokio::spawn(async move {
            tokio::time::sleep(wait).await;
            let (reply, _) = oneshot::channel();
            let _ = tx.send(RoomCommand::Apply { command: dom::Command::ExpireInvite { invite_id }, reply }).await;
        });
    }

    /// Fan out to everyone, or to `audience` only. A member whose outbox is
    /// full is closed (slow consumer) and gets the grace period to come back.
    pub(super) fn broadcast(&mut self, frame: &str, audience: Option<&[dom::UserId]>) {
        let mut slow = vec![];
        for (user_id, link) in &self.members {
            if audience.is_some_and(|a| !a.contains(user_id)) {
                continue;
            }
            if let Err(mpsc::error::TrySendError::Full(_)) = link.outbox.try_send(crate::Outbound::Frame(frame.to_owned())) {
                let _ = link.close.try_send((4500, "too slow"));
                slow.push(user_id.clone());
            }
        }
        for user_id in slow {
            tracing::warn!(user = %user_id, "disconnecting slow consumer");
            if let Some(connection) = self.room.participants.get(&user_id).map(|p| p.connection) {
                self.disconnect(user_id, connection);
            }
        }
    }
}
