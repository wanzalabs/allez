//! Connections coming and going: admit, disconnect, the resume grace.

use allez_domain as dom;
use allez_media::RoomMedia;

use super::{Admitted, MemberLink, RoomActor, RoomCommand};
use crate::error::EngineError;
use crate::wire as w;

impl<R: RoomMedia> RoomActor<R> {
    pub(super) fn connect(&mut self, request: dom::ConnectRequest, resume_rev: Option<u64>, link: MemberLink) -> Result<Admitted, EngineError> {
        let user_id = request.user_id.clone();
        let connected = self.connect_permitted(request)?;
        // Mute reminders restate state for this connection only: never
        // history, never broadcast (see `after` below).
        let (reminders, events): (Vec<_>, Vec<_>) = connected.events.into_iter().partition(|e| matches!(e, dom::Event::MediaMuted { .. }));
        self.emit(&events);
        self.members.insert(user_id.clone(), link);
        self.hooks.is_back(&user_id, connected.outcome.allows_diff());
        let participant = self.room.participants[&user_id].clone();
        let diff = match resume_rev {
            Some(rev) if connected.outcome.allows_diff() => {
                self.history.since(rev, self.room.rev, &user_id).map(|frames| frames.into_iter().filter_map(|f| serde_json::from_str(f).ok()).collect::<Vec<_>>())
            }
            _ => None,
        };
        let snapshot = if diff.is_some() {
            None
        } else {
            let mut s = w::snapshot(&self.room, &user_id);
            s.data = self.data_snapshot(&user_id);
            Some(s)
        };
        // A diff carries any mute the client missed; a snapshot can't.
        let mut after: Vec<String> = if diff.is_some() { vec![] } else { reminders.iter().filter_map(|e| w::event_frame(e, &self.room)).map(|b| b.frame).collect() };
        // Who is talking is never in the history: always catch up.
        after.extend(self.speakers_now());
        tracing::info!(user = %user_id, outcome = ?connected.outcome, diff = diff.as_ref().map(Vec::len), "connected");
        Ok(Admitted { participant, outcome: connected.outcome, diff, snapshot, after, policy: w::policy(&self.room.policy), started_at: self.started_at })
    }

    pub(super) fn disconnect(&mut self, user_id: dom::UserId, connection: u64) {
        if !self.owns(&user_id, connection) {
            return; // A stale connection; its replacement keeps the participant.
        }
        self.members.remove(&user_id);
        if self.apply(dom::Command::Disconnect { user_id: user_id.clone(), connection }).is_ok_and(|n| n > 0) {
            tracing::info!(user = %user_id, connection, "reconnecting; grace started");
            self.hooks.went_away(user_id.clone());
            self.start_grace(user_id, connection);
        }
    }

    pub(super) fn start_grace(&self, user_id: dom::UserId, connection: u64) {
        let Some(tx) = self.self_tx.upgrade() else {
            return;
        };
        let grace = self.timing.resume_grace;
        tokio::spawn(async move {
            tokio::time::sleep(grace).await;
            let _ = tx.send(RoomCommand::GraceExpired { user_id, connection }).await;
        });
    }
}
