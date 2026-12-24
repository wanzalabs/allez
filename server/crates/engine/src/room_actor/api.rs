//! The Server API's view of a room.

use allez_domain as dom;
use allez_media::RoomMedia;
use allez_protocol as wire;

use super::RoomActor;
use crate::wire as w;

impl<R: RoomMedia> RoomActor<R> {
    /// `GET /v0/rooms/{room}`: the room, who is in it, its tracks and
    /// egress outputs.
    pub(super) fn info(&self) -> wire::RoomResponse {
        let count = |role| self.room.participants.values().filter(|p| p.role == role).count();
        let n = |c: usize| i64::try_from(c).unwrap_or(i64::MAX);
        let mut tracks: Vec<&dom::Track> = self.room.tracks.values().collect();
        tracks.sort_by(|a, b| a.id.as_str().cmp(b.id.as_str()));
        wire::RoomResponse {
            room: wire::RoomInfo { id: self.room.id.to_string(), status: wire::RoomStatus::Live, policy: w::policy(&self.room.policy), started_at: Some(w::ms(self.started_at)) },
            counts: wire::RoomCounts { viewers: n(count(dom::Role::Audience)), cohosts: n(count(dom::Role::Cohost)) },
            tracks: tracks.into_iter().map(w::track).collect(),
            egress: Some(self.egress_list()),
        }
    }
}
