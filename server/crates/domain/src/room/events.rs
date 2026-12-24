//! Commands, events and rule violations of the room aggregate.

use super::chat::ChatMessage;
use super::invites::{Invite, InviteStatus};
use crate::access::{Capabilities, Capability, Role};
use crate::ids::{TrackId, UserId};
use crate::types::{LeaveReason, MediaKind, Orientation, Participant, Track, UnpublishReason};

/// Something a caller asks the room to do.
#[derive(Debug, Clone)]
pub enum Command {
    /// The connection `connection` of `user_id` dropped; start the grace period.
    Disconnect {
        /// Whose connection.
        user_id: UserId,
        /// Which connection (stale connections are ignored).
        connection: u64,
    },
    /// The grace period that `Disconnect` started has ended.
    GraceExpired {
        /// Whose grace period.
        user_id: UserId,
        /// The connection that dropped.
        connection: u64,
    },
    /// Remove a participant and everything they published.
    Leave {
        /// Who leaves.
        user_id: UserId,
        /// Why.
        reason: LeaveReason,
        /// The connection asking; `None` for server-side removals. A
        /// connection that no longer owns the participant is ignored.
        connection: Option<u64>,
    },
    /// Record a track the media layer has already accepted (see [`Room::authorize_publish`]).
    Publish {
        /// The accepted track.
        track: Track,
        /// The publishing connection.
        connection: u64,
    },
    /// Remove a track.
    Unpublish {
        /// Requesting participant (must own the track).
        user_id: UserId,
        /// Their connection.
        connection: u64,
        /// Track to remove.
        track_id: TrackId,
    },
    /// Create or update a shared state key (compare-and-set).
    SetState {
        /// Writer.
        user_id: UserId,
        /// Writer's connection.
        connection: u64,
        /// Key.
        key: String,
        /// Raw JSON text (validated by the caller).
        value: String,
        /// Expected current revision; `None`/0 to create.
        if_rev: Option<u64>,
    },
    /// Delete a shared state key.
    DeleteState {
        /// Writer.
        user_id: UserId,
        /// Writer's connection.
        connection: u64,
        /// Key.
        key: String,
        /// Expected current revision, if checked.
        if_rev: Option<u64>,
    },
    /// The customer's server writes state (Server API): no role rules, the
    /// limits still apply, all or nothing.
    ServerPatchState {
        /// Keys to create or replace, with raw JSON text (validated by the caller).
        set: Vec<(String, String)>,
        /// Keys to delete (missing ones are ignored).
        delete: Vec<String>,
    },
    /// Delete one chat message (moderators).
    DeleteChat {
        /// Moderator.
        user_id: UserId,
        /// Moderator's connection.
        connection: u64,
        /// Message.
        message_id: String,
    },
    /// Delete all chat (moderators).
    ClearChat {
        /// Moderator.
        user_id: UserId,
        /// Moderator's connection.
        connection: u64,
    },
    /// Accept or refuse an invitation.
    RespondInvite {
        /// Who answers.
        user_id: UserId,
        /// Their connection.
        connection: u64,
        /// Which invitation.
        invite_id: String,
        /// Accept (true) or refuse.
        accept: bool,
    },
    /// Withdraw an invitation (its sender).
    CancelInvite {
        /// The sender.
        user_id: UserId,
        /// Their connection.
        connection: u64,
        /// Which invitation.
        invite_id: String,
    },
    /// An invitation's time ran out (server timer).
    ExpireInvite {
        /// Which invitation.
        invite_id: String,
    },
    /// Remove someone (moderators), optionally banning them.
    Kick {
        /// The moderator.
        user_id: UserId,
        /// Their connection.
        connection: u64,
        /// Who is removed.
        target: UserId,
        /// Shown to the target.
        reason: Option<String>,
        /// Ban length; `None`/0 = may rejoin immediately.
        ban_ms: Option<u64>,
        /// Server time (ms).
        now_ms: u64,
    },
    /// Mute one participant's audio or video (moderators). A repeat with
    /// `allow_unmute: true` lifts the hold.
    Mute {
        /// The moderator.
        user_id: UserId,
        /// Their connection.
        connection: u64,
        /// Who.
        target: UserId,
        /// Audio, or video (camera + screen).
        kind: MediaKind,
        /// May the target resume by themselves.
        allow_unmute: bool,
    },
    /// Mute everyone with one of `roles` (except the moderator).
    MuteAll {
        /// The moderator.
        user_id: UserId,
        /// Their connection.
        connection: u64,
        /// Audio or video.
        kind: MediaKind,
        /// Which roles.
        roles: Vec<Role>,
        /// May targets resume by themselves.
        allow_unmute: bool,
    },
    /// Ask someone, or everyone who has it off, to turn their audio or
    /// video on (moderators). Lifts a hold.
    AskUnmute {
        /// The moderator.
        user_id: UserId,
        /// Their connection.
        connection: u64,
        /// Who; `None` = everyone who may send it, but the hosts.
        target: Option<UserId>,
        /// Audio or video.
        kind: MediaKind,
    },
    /// Pause one of your own tracks.
    PauseTrack {
        /// Owner.
        user_id: UserId,
        /// Their connection.
        connection: u64,
        /// Track.
        track_id: TrackId,
    },
    /// Say one of your own video tracks is now portrait or landscape (the
    /// device rotated, or the host switched in Studio).
    SetTrackOrientation {
        /// Owner.
        user_id: UserId,
        /// Their connection.
        connection: u64,
        /// Track.
        track_id: TrackId,
        /// The new orientation.
        orientation: Orientation,
    },
    /// Resume one of your own tracks (refused while muted without allow).
    ResumeTrack {
        /// Owner.
        user_id: UserId,
        /// Their connection.
        connection: u64,
        /// Track.
        track_id: TrackId,
    },
    /// Change your own name or metadata (needs `self:update`).
    UpdateSelf {
        /// Who.
        user_id: UserId,
        /// Their connection.
        connection: u64,
        /// The new name.
        name: Option<String>,
        /// The new metadata, replacing all of it: a JSON object, as text.
        meta: Option<String>,
    },
    /// End the room for everyone.
    EndRoom {
        /// Who ends it (needs `room:end`).
        user_id: UserId,
        /// Their connection.
        connection: u64,
    },
    /// The customer's server ends the room (Server API).
    ServerEndRoom,
    /// The customer's server removes someone (Server API): anyone, the
    /// host included, optionally banning them.
    ServerKick {
        /// Who is removed.
        target: UserId,
        /// Shown to the target.
        reason: Option<String>,
        /// Ban length; `None`/0 = may rejoin immediately.
        ban_ms: Option<u64>,
        /// Server time (ms).
        now_ms: u64,
    },
    /// Change someone's role (moderators): co-host <-> audience.
    SetRole {
        /// The moderator.
        user_id: UserId,
        /// Their connection.
        connection: u64,
        /// Whose role.
        target: UserId,
        /// New role.
        role: Role,
    },
}

/// Something that happened. Each visible event carries the room revision after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A participant joined.
    ParticipantJoined {
        /// The new participant.
        participant: Participant,
        /// Room revision after the change.
        rev: u64,
    },
    /// A participant's connection dropped; they may come back.
    ParticipantReconnecting {
        /// Who.
        user_id: UserId,
        /// Room revision after the change.
        rev: u64,
    },
    /// A participant is back.
    ParticipantReconnected {
        /// Who.
        user_id: UserId,
        /// Room revision after the change.
        rev: u64,
    },
    /// A participant's name or metadata changed.
    ParticipantUpdated {
        /// Who.
        user_id: UserId,
        /// The new name, if it changed.
        name: Option<String>,
        /// The new metadata, if it changed.
        meta: Option<String>,
        /// Room revision after the change.
        rev: u64,
    },
    /// A participant left.
    ParticipantLeft {
        /// Who left.
        user_id: UserId,
        /// Why.
        reason: LeaveReason,
        /// Whether they were hidden: the others never knew.
        hidden: bool,
        /// Room revision after the change.
        rev: u64,
    },
    /// A track was published.
    TrackPublished {
        /// The track.
        track: Track,
        /// Room revision after the change.
        rev: u64,
    },
    /// A track went away.
    TrackUnpublished {
        /// The track.
        track_id: TrackId,
        /// Its former owner.
        owner: UserId,
        /// Why.
        reason: UnpublishReason,
        /// Room revision after the change.
        rev: u64,
    },
    /// A shared state key changed (`value: None` = deleted).
    StateChanged {
        /// Key.
        key: String,
        /// New raw JSON value, or `None` when deleted.
        value: Option<String>,
        /// Writer; `None`: the server (Server API).
        by: Option<UserId>,
        /// Room revision after the change (also the key's revision).
        rev: u64,
    },
    /// A chat message was posted.
    ChatPosted {
        /// The message.
        message: ChatMessage,
        /// Room revision after the change.
        rev: u64,
    },
    /// A chat message was deleted.
    ChatDeleted {
        /// Message.
        message_id: String,
        /// Moderator.
        by: UserId,
        /// Room revision after the change.
        rev: u64,
    },
    /// All chat was cleared.
    ChatCleared {
        /// Moderator.
        by: UserId,
        /// Room revision after the change.
        rev: u64,
    },
    /// An invitation was created. Delivered only to `audience`.
    InviteCreated {
        /// The invitation.
        invite: Invite,
        /// Who may see it.
        audience: Vec<UserId>,
        /// Room revision after the change.
        rev: u64,
    },
    /// An invitation was answered, cancelled, expired or failed. Delivered
    /// only to `audience`.
    InviteUpdated {
        /// Which invitation.
        invite_id: String,
        /// Its final status.
        status: InviteStatus,
        /// Who caused it (`None` = the server).
        by: Option<UserId>,
        /// Machine-readable reason (e.g. `cohost_limit`).
        reason: Option<&'static str>,
        /// Who may see it.
        audience: Vec<UserId>,
        /// Room revision after the change.
        rev: u64,
    },
    /// Someone's role (and so their capabilities) changed.
    RoleChanged {
        /// Whose.
        user_id: UserId,
        /// The role before (the same when only the caps changed).
        from: Role,
        /// New role.
        role: Role,
        /// New capabilities.
        caps: Capabilities,
        /// Who changed it (`None` = the server, e.g. an accepted request).
        by: Option<UserId>,
        /// Room revision after the change.
        rev: u64,
    },
    /// A track was paused or resumed (everyone).
    TrackUpdated {
        /// Track.
        track_id: TrackId,
        /// New paused state.
        paused: bool,
        /// Room revision after the change.
        rev: u64,
    },
    /// A video track's orientation changed (everyone).
    TrackOrientation {
        /// Track.
        track_id: TrackId,
        /// New orientation.
        orientation: Orientation,
        /// Room revision after the change.
        rev: u64,
    },
    /// The target's media of `kind` was muted by a moderator (target only).
    MediaMuted {
        /// Target.
        user_id: UserId,
        /// Audio or video.
        kind: MediaKind,
        /// Moderator.
        by: UserId,
        /// May the target resume.
        allow_unmute: bool,
        /// Room revision after the change.
        rev: u64,
    },
    /// The target may resume media of `kind` again (target only).
    UnmuteAllowed {
        /// Target.
        user_id: UserId,
        /// Audio or video.
        kind: MediaKind,
        /// Room revision after the change.
        rev: u64,
    },
    /// A moderator asks the target to turn media of `kind` on (target only).
    UnmuteAsked {
        /// Target.
        user_id: UserId,
        /// Audio or video.
        kind: MediaKind,
        /// Moderator.
        by: UserId,
        /// Room revision after the change.
        rev: u64,
    },
    /// Internal: tell `user_id` they were kicked (then close 4003). Comes
    /// before the removal events.
    Kicked {
        /// Who.
        user_id: UserId,
        /// Shown to them.
        reason: Option<String>,
        /// Ban end (server ms), if banned.
        ban_until: Option<u64>,
    },
    /// The room was ended (everyone; then close 4010).
    RoomEnded {
        /// Room revision after the change.
        rev: u64,
        /// Ended over the Server API (else by a participant).
        by_api: bool,
    },
    /// Internal (not broadcast): a newer connection took over; the old one
    /// must be closed.
    ConnectionReplaced {
        /// Whose connection.
        user_id: UserId,
        /// The connection to close.
        old_connection: u64,
    },
}

/// A rule the command broke.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DomainError {
    /// The user is already in the room from another device.
    #[error("{0} is already in the room from another device")]
    AlreadyJoined(UserId),
    /// The user is not in the room.
    #[error("{0} is not in the room")]
    NotInRoom(UserId),
    /// Capacity reached.
    #[error("room is full")]
    RoomFull,
    /// Missing a capability.
    #[error("missing capability {0}")]
    Forbidden(Capability),
    /// Too many publishers.
    #[error("publisher limit reached")]
    PublisherLimit,
    /// No such track.
    #[error("unknown track {0}")]
    UnknownTrack(TrackId),
    /// The track belongs to someone else.
    #[error("track {0} belongs to another participant")]
    NotOwner(TrackId),
    /// The request came from a connection that no longer owns the participant.
    #[error("connection was replaced")]
    StaleConnection,
    /// Compare-and-set failed; `current` is the key's revision (`None` if absent).
    #[error("state revision mismatch")]
    StateConflict {
        /// Current revision of the key.
        current: Option<u64>,
    },
    /// A value, the key count, or the total state size is over the limit.
    #[error("state limit exceeded")]
    StateTooLarge,
    /// An empty name, or one that's too long.
    #[error("a name has 1 to {} characters", super::profile::MAX_NAME_CHARS)]
    InvalidName,
    /// Too much metadata.
    #[error("meta is over {} bytes", super::profile::MAX_META_BYTES)]
    MetaTooLarge,
    /// No such state key.
    #[error("unknown state key {0}")]
    UnknownStateKey(String),
    /// No such chat message.
    #[error("unknown message {0}")]
    UnknownMessage(String),
    /// No such pending invitation.
    #[error("unknown invitation {0}")]
    UnknownInvite(String),
    /// The invitation was already answered, cancelled or expired.
    #[error("invitation is no longer pending")]
    InviteClosed,
    /// The co-host limit is reached.
    #[error("co-host limit reached")]
    CohostLimit,
    /// The room's co-host mode does not allow this.
    #[error("not allowed by the room's co-host mode")]
    CohostModeForbids,
    /// Only co-host <-> audience changes are allowed, and never on the host.
    #[error("that role change is not allowed")]
    InvalidRoleChange,
    /// Moderation can't target the host or yourself.
    #[error("that participant can't be moderated")]
    InvalidTarget,
    /// The user is banned from this room for now.
    #[error("banned from this room")]
    Banned,
    /// The track is muted by a moderator and may not be resumed.
    #[error("muted by a moderator")]
    MutedByModerator,
    /// The room was ended.
    #[error("the room has ended")]
    RoomEnded,
    /// Simulcast layers that break the rules (see `Track::check_layers`).
    #[error("{0}")]
    InvalidLayers(&'static str),
}
