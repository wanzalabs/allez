//! Moderation requests of a session: kick, mute, mute-all,
//! owner pause/resume, end room. All rules live in the domain; this maps
//! wire requests to room commands.

use allez_auth::TokenVerifier;
use allez_domain as dom;
use allez_media::MediaEngine;
use allez_protocol as wire;
use serde_json::Value;

use super::Session;
use crate::error::EngineError;
use crate::room_actor::RoomCommand;
use crate::wire as w;

type Result<T> = std::result::Result<T, EngineError>;

fn kind(k: wire::MediaKindAV) -> dom::MediaKind {
    match k {
        wire::MediaKindAV::Audio => dom::MediaKind::Audio,
        wire::MediaKindAV::Video => dom::MediaKind::Video,
    }
}

impl<E: MediaEngine, V: TokenVerifier> Session<E, V> {
    async fn apply(&self, make: impl FnOnce(dom::UserId, u64) -> dom::Command) -> Result<Value> {
        let m = self.member()?;
        let command = make(m.user_id.clone(), self.connection);
        m.room.ask(|reply| RoomCommand::Apply { command, reply }).await?;
        Ok(w::json(&wire::Empty {}))
    }

    pub(super) async fn kick(&self, req: wire::ParticipantKickRequest) -> Result<Value> {
        let ban_ms = req.ban_ms.and_then(|v| u64::try_from(v).ok());
        self.apply(|user_id, connection| dom::Command::Kick { user_id, connection, target: req.user_id.into(), reason: req.reason, ban_ms, now_ms: w::now_ms() }).await
    }

    pub(super) async fn mute(&self, req: wire::MediaMuteRequest) -> Result<Value> {
        let allow_unmute = req.allow_unmute.unwrap_or(false);
        self.apply(|user_id, connection| dom::Command::Mute { user_id, connection, target: req.user_id.into(), kind: kind(req.kind), allow_unmute }).await
    }

    pub(super) async fn mute_all(&self, req: wire::MediaMuteAllRequest) -> Result<Value> {
        let roles = req
            .roles
            .into_iter()
            .map(|r| match r {
                wire::MediaMuteAllRequestRolesItem::Cohost => dom::Role::Cohost,
                wire::MediaMuteAllRequestRolesItem::Audience => dom::Role::Audience,
            })
            .collect();
        let allow_unmute = req.allow_unmute.unwrap_or(false);
        self.apply(|user_id, connection| dom::Command::MuteAll { user_id, connection, kind: kind(req.kind), roles, allow_unmute }).await
    }

    pub(super) async fn ask_unmute(&self, req: wire::MediaAskUnmuteRequest) -> Result<Value> {
        self.apply(|user_id, connection| dom::Command::AskUnmute { user_id, connection, target: req.user_id.map(Into::into), kind: kind(req.kind) }).await
    }

    pub(super) async fn pause_track(&self, track_id: String, pause: bool) -> Result<Value> {
        let track_id = dom::TrackId::new(track_id);
        self.apply(|user_id, connection| if pause { dom::Command::PauseTrack { user_id, connection, track_id } } else { dom::Command::ResumeTrack { user_id, connection, track_id } }).await
    }

    pub(super) async fn set_orientation(&self, track_id: String, orientation: dom::Orientation) -> Result<Value> {
        let track_id = dom::TrackId::new(track_id);
        self.apply(|user_id, connection| dom::Command::SetTrackOrientation { user_id, connection, track_id, orientation }).await
    }

    pub(super) async fn end_room(&self) -> Result<Value> {
        self.apply(|user_id, connection| dom::Command::EndRoom { user_id, connection }).await
    }
}
