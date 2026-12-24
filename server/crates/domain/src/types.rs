//! Value types of the room model.

use crate::access::{Capabilities, Capability, Role};
use crate::ids::{TrackId, UserId};

/// Kind of media a track carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MediaKind {
    /// Audio.
    Audio,
    /// Video.
    Video,
}

/// Where a track comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrackSource {
    /// Device camera.
    Camera,
    /// Device microphone.
    Microphone,
    /// Screen share.
    Screen,
    /// App-provided media.
    Custom,
}

/// Orientation of a video track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Orientation {
    /// Taller than wide.
    Portrait,
    /// Wider than tall.
    Landscape,
}

/// A published track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    /// Server-assigned id.
    pub id: TrackId,
    /// Publishing participant.
    pub owner: UserId,
    /// Audio or video.
    pub kind: MediaKind,
    /// Camera, microphone, …
    pub source: TrackSource,
    /// Paused by its publisher.
    pub paused: bool,
    /// Video orientation, when known.
    pub orientation: Option<Orientation>,
    /// Simulcast layers the publisher offered (empty = one stream).
    pub layers: Vec<Layer>,
}

/// Most simulcast layers a track may offer (`r0`..`r2`).
pub const MAX_LAYERS: usize = 3;

/// One simulcast layer a publisher offers. Offered, not guaranteed: an
/// encoder may drop a layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layer {
    /// Index: 0 = lowest (`r0`).
    pub index: u8,
    /// The publisher's bitrate cap for it, if given.
    pub max_bitrate_bps: Option<u64>,
    /// Encoded width, as the publisher states it.
    pub width: Option<u32>,
    /// Encoded height, as the publisher states it.
    pub height: Option<u32>,
}

impl Track {
    /// Simulcast is for camera video only, with at most [`MAX_LAYERS`]
    /// layers indexed `0..n` in order.
    pub fn check_layers(kind: MediaKind, source: TrackSource, layers: &[Layer]) -> Result<(), &'static str> {
        if layers.is_empty() {
            return Ok(());
        }
        if kind != MediaKind::Video || source != TrackSource::Camera {
            return Err("simulcast is only for camera video");
        }
        if layers.len() > MAX_LAYERS {
            return Err("at most 3 simulcast layers");
        }
        if layers.iter().enumerate().any(|(i, l)| usize::from(l.index) != i) {
            return Err("simulcast layers must be r0, r1, r2 in order");
        }
        Ok(())
    }
}

/// Someone in the room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Participant {
    /// Identity from the token.
    pub user_id: UserId,
    /// Small per-room index for compact data frames.
    pub idx: u16,
    /// Display name.
    pub name: String,
    /// App metadata: a JSON object, as text.
    pub meta: Option<String>,
    /// The name and metadata of the latest token (see `token_role`).
    pub token_profile: crate::Profile,
    /// Current role (the token's, unless the room changed it since).
    pub role: Role,
    /// The role the latest token granted. A reconnect applies the new token's
    /// role only when it differs from this, so a role the room set survives
    /// a fresh token that still carries the old one.
    pub token_role: Role,
    /// What they may do now.
    pub caps: Capabilities,
    /// The token's own capability list, if it narrowed the role's defaults.
    /// Kept so a role change recomputes caps without widening them.
    pub token_caps: Option<Vec<Capability>>,
    /// Join time (server ms).
    pub joined_at_ms: u64,
    /// Their published tracks.
    pub tracks: Vec<TrackId>,
    /// Client-chosen stable device id.
    pub device_id: String,
    /// Server-chosen secret session id; kept across resumes.
    pub session_id: String,
    /// The connection that currently owns this participant.
    pub connection: u64,
    /// Lost their connection; inside the grace period.
    pub reconnecting: bool,
}

/// A moderator's mute of one kind of media.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mute {
    /// The moderator.
    pub by: UserId,
    /// Whether the owner may resume by themselves.
    pub allow_unmute: bool,
}

/// Why a track went away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnpublishReason {
    /// The owner unpublished it.
    Unpublished,
    /// The owner left the room.
    Left,
    /// The owner was demoted to audience.
    Demoted,
    /// The owner's connection (and its transports) went away.
    TransportClosed,
}

/// Why someone left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaveReason {
    /// They left.
    Leave,
    /// Connection lost and not resumed in time, or token expired.
    Timeout,
    /// Removed by a moderator.
    Kicked,
    /// Same user connected again elsewhere.
    Replaced,
}

/// Room limits (subset of the room policy).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    /// Max participants, all roles.
    pub max_participants: usize,
    /// Max participants publishing camera/mic (host + co-hosts).
    pub max_publishers: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self { max_participants: 300, max_publishers: 13 }
    }
}
