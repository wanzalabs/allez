//! The protocol boundary: frames, and domain <-> wire conversions.
//! Nothing outside this module builds protocol types by hand.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use allez_domain as dom;
use allez_protocol as wire;
use serde_json::{Map, Value};

use crate::error::EngineError;

pub mod data;
mod layers;
pub use layers::*;

/// Server time in Unix milliseconds.
pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

pub(crate) fn ms(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

/// Serialise any payload to JSON.
pub fn json<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

/// Build one envelope frame.
pub fn frame(t: &str, id: Option<&str>, re: Option<&str>, d: Value) -> String {
    let mut env = Map::new();
    env.insert("v".into(), 0.into());
    env.insert("t".into(), t.into());
    if let Some(id) = id {
        env.insert("id".into(), id.into());
    }
    if let Some(re) = re {
        env.insert("re".into(), re.into());
    }
    env.insert("ts".into(), ms(now_ms()).into());
    env.insert("d".into(), d);
    Value::Object(env).to_string()
}

/// Error reply frame.
pub fn error_frame(re: Option<&str>, err: &EngineError) -> String {
    let retry_after_ms = match err {
        EngineError::RateLimited { retry_after_ms } => Some(i64::try_from(*retry_after_ms).unwrap_or(i64::MAX)),
        _ => None,
    };
    let payload = wire::ErrorPayload { code: err.code(), message: err.to_string(), retry_after_ms, reason: err.reason().map(str::to_owned) };
    frame("error", None, re, json(&payload))
}

/// Domain role -> wire role.
pub fn role(r: dom::Role) -> wire::Role {
    match r {
        dom::Role::Host => wire::Role::Host,
        dom::Role::Cohost => wire::Role::Cohost,
        dom::Role::Audience => wire::Role::Audience,
        dom::Role::Hidden => wire::Role::Hidden,
    }
}

/// Domain capabilities -> wire strings.
pub fn caps(c: &dom::Capabilities) -> wire::Capabilities {
    c.iter().map(ToString::to_string).collect()
}

/// Domain participant -> wire participant (media flags derived from live tracks).
pub fn participant(p: &dom::Participant, room: &dom::Room) -> wire::Participant {
    wire::Participant {
        user_id: p.user_id.to_string(),
        idx: i64::from(p.idx),
        name: p.name.clone(),
        role: role(p.role),
        meta: p.meta.as_deref().map(meta),
        media: wire::MediaFlags { cam: p.publishes(room, dom::MediaKind::Video), mic: p.publishes(room, dom::MediaKind::Audio), screen: None },
        tracks: p.tracks.iter().map(ToString::to_string).collect(),
        joined_at: ms(p.joined_at_ms),
        reconnecting: p.reconnecting.then_some(true),
    }
}

/// Stored metadata text -> a JSON object (it always is one).
fn meta(text: &str) -> wire::Meta {
    serde_json::from_str(text).unwrap_or_default()
}

/// Domain track -> wire track.
pub fn track(t: &dom::Track) -> wire::Track {
    wire::Track {
        track_id: t.id.to_string(),
        owner: t.owner.to_string(),
        kind: match t.kind {
            dom::MediaKind::Audio => wire::TrackKind::Audio,
            dom::MediaKind::Video => wire::TrackKind::Video,
        },
        source: source_name(t.source).into(),
        layers: (!t.layers.is_empty()).then(|| t.layers.iter().filter_map(layer).collect()),
        paused: t.paused,
        orientation: t.orientation.map(wire_orientation),
        topic_id: None,
    }
}

pub(crate) fn source_name(s: dom::TrackSource) -> &'static str {
    match s {
        dom::TrackSource::Camera => "camera",
        dom::TrackSource::Microphone => "microphone",
        dom::TrackSource::Screen => "screen",
        dom::TrackSource::Custom => "custom",
    }
}

/// Wire produce source -> domain source.
pub fn produce_source(s: wire::MediaProduceRequestSource) -> dom::TrackSource {
    match s {
        wire::MediaProduceRequestSource::Camera => dom::TrackSource::Camera,
        wire::MediaProduceRequestSource::Microphone => dom::TrackSource::Microphone,
        wire::MediaProduceRequestSource::Screen => dom::TrackSource::Screen,
        wire::MediaProduceRequestSource::Custom => dom::TrackSource::Custom,
    }
}

/// Wire orientation -> domain orientation.
fn wire_orientation(o: dom::Orientation) -> wire::Orientation {
    match o {
        dom::Orientation::Portrait => wire::Orientation::Portrait,
        dom::Orientation::Landscape => wire::Orientation::Landscape,
    }
}

pub fn orientation(o: wire::Orientation) -> dom::Orientation {
    match o {
        wire::Orientation::Portrait => dom::Orientation::Portrait,
        wire::Orientation::Landscape => dom::Orientation::Landscape,
    }
}

/// Full room snapshot for a joiner.
pub fn snapshot(room: &dom::Room, viewer: &dom::UserId) -> wire::Snapshot {
    wire::Snapshot {
        rev: ms(room.rev),
        participants: room.participants.values().filter(|p| p.role.is_visible() || p.user_id == *viewer).map(|p| participant(p, room)).collect(),
        partial_presence: None,
        counts: None,
        state: room.state.iter().map(|(k, e)| (k.clone(), wire::StateEntry { value: raw_json(&e.value), rev: ms(e.rev), by: e.by.as_ref().map_or_else(|| "server".to_owned(), ToString::to_string) })).collect::<BTreeMap<_, _>>(),
        tracks: room.tracks.values().map(track).collect(),
        invites: room.invites.values().filter(|i| room.can_see_invite(viewer, i)).map(|i| invite(i, wire::InviteStatus::Pending)).collect(),
        chat_tail: room.chat_tail().into_iter().map(chat_message).collect(),
        data: None,
    }
}

/// A frame to fan out: its revision and who may receive it (`None` = all).
#[derive(Debug)]
pub struct Broadcast {
    /// Room revision.
    pub rev: u64,
    /// Encoded envelope.
    pub frame: String,
    /// Recipients, if targeted.
    pub audience: Option<Vec<dom::UserId>>,
}

/// News about a hidden person is for nobody else.
fn only_themself(event: &dom::Event, room: &dom::Room) -> Option<Vec<dom::UserId>> {
    let (who, hidden) = match event {
        dom::Event::ParticipantJoined { participant: p, .. } => (&p.user_id, !p.role.is_visible()),
        dom::Event::ParticipantLeft { user_id, hidden, .. } => (user_id, *hidden),
        dom::Event::ParticipantReconnecting { user_id, .. }
        | dom::Event::ParticipantReconnected { user_id, .. }
        | dom::Event::ParticipantUpdated { user_id, .. }
        | dom::Event::RoleChanged { user_id, .. } => {
            (user_id, room.participants.get(user_id).is_some_and(|p| !p.role.is_visible()))
        }
        _ => return None,
    };
    hidden.then(|| vec![who.clone()])
}

/// Domain event -> broadcast; `None` for internal events.
pub fn event_frame(event: &dom::Event, room: &dom::Room) -> Option<Broadcast> {
    let mut audience = only_themself(event, room);
    let (rev, t, d) = match event {
        dom::Event::ParticipantJoined { participant: p, rev } => (*rev, "participant.joined", json(&wire::ParticipantJoinedEvent { participant: participant(p, room), rev: ms(*rev) })),
        dom::Event::ParticipantReconnecting { user_id, rev } => (*rev, "participant.reconnecting", json(&wire::ParticipantRefEvent { user_id: user_id.to_string(), rev: Some(ms(*rev)) })),
        dom::Event::ParticipantReconnected { user_id, rev } => (*rev, "participant.reconnected", json(&wire::ParticipantRefEvent { user_id: user_id.to_string(), rev: Some(ms(*rev)) })),
        dom::Event::ParticipantUpdated { user_id, name, meta: m, rev } => (
            *rev,
            "participant.updated",
            json(&wire::ParticipantUpdatedEvent { user_id: user_id.to_string(), changes: wire::ParticipantChanges { name: name.clone(), meta: m.as_deref().map(meta), media: None }, rev: ms(*rev) }),
        ),
        dom::Event::ParticipantLeft { user_id, reason, rev, .. } => (
            *rev,
            "participant.left",
            json(&wire::ParticipantLeftEvent {
                user_id: user_id.to_string(),
                reason: match reason {
                    dom::LeaveReason::Leave => wire::ParticipantLeftEventReason::Leave,
                    dom::LeaveReason::Timeout => wire::ParticipantLeftEventReason::Timeout,
                    dom::LeaveReason::Kicked => wire::ParticipantLeftEventReason::Kicked,
                    dom::LeaveReason::Replaced => wire::ParticipantLeftEventReason::Replaced,
                },
                rev: ms(*rev),
            }),
        ),
        dom::Event::TrackPublished { track: t, rev } => (*rev, "track.published", json(&wire::TrackPublishedEvent { track: track(t), rev: ms(*rev) })),
        dom::Event::TrackUnpublished { track_id, reason, rev, .. } => (
            *rev,
            "track.unpublished",
            json(&wire::TrackUnpublishedEvent {
                track_id: track_id.to_string(),
                reason: match reason {
                    dom::UnpublishReason::Unpublished => wire::TrackUnpublishedEventReason::Unpublished,
                    dom::UnpublishReason::Left => wire::TrackUnpublishedEventReason::Left,
                    dom::UnpublishReason::Demoted => wire::TrackUnpublishedEventReason::Demoted,
                    dom::UnpublishReason::TransportClosed => wire::TrackUnpublishedEventReason::TransportClosed,
                },
                rev: ms(*rev),
            }),
        ),
        dom::Event::InviteCreated { invite: i, audience: who, rev } => {
            audience = Some(who.clone());
            (*rev, "invite.created", json(&wire::InviteCreatedEvent { invite: invite(i, wire::InviteStatus::Pending), rev: Some(ms(*rev)) }))
        }
        dom::Event::InviteUpdated { invite_id, status, by, reason, audience: who, rev } => {
            audience = Some(who.clone());
            (
                *rev,
                "invite.updated",
                json(&wire::InviteUpdatedEvent {
                    invite_id: invite_id.clone(),
                    status: invite_status(*status),
                    by: by.as_ref().map_or_else(|| "server".to_owned(), ToString::to_string),
                    reason: reason.map(str::to_owned),
                    message: None,
                    rev: Some(ms(*rev)),
                }),
            )
        }
        dom::Event::RoleChanged { user_id, role: r, caps: c, by, rev, .. } => (
            *rev,
            "role.changed",
            json(&wire::RoleChangedEvent { user_id: user_id.to_string(), role: role(*r), caps: caps(c), by: by.as_ref().map_or_else(|| "server".to_owned(), ToString::to_string), rev: ms(*rev) }),
        ),
        dom::Event::StateChanged { key, value, by, rev } => {
            (*rev, "state.changed", json(&wire::StateChangedEvent { key: key.clone(), value: value.as_deref().map_or(Value::Null, raw_json), rev: ms(*rev), room_rev: ms(*rev), by: by.as_ref().map_or_else(|| "server".to_owned(), ToString::to_string) }))
        }
        dom::Event::ChatPosted { message, rev } => (*rev, "chat.message", json(&chat_message(message))),
        dom::Event::ChatDeleted { message_id, by, rev } => (*rev, "chat.deleted", json(&wire::ChatDeletedEvent { message_id: message_id.clone(), by: by.to_string(), rev: Some(ms(*rev)) })),
        dom::Event::ChatCleared { by, rev } => (*rev, "chat.cleared", json(&wire::ChatClearedEvent { by: by.to_string(), rev: Some(ms(*rev)) })),
        dom::Event::TrackUpdated { .. }
        | dom::Event::TrackOrientation { .. }
        | dom::Event::MediaMuted { .. }
        | dom::Event::UnmuteAllowed { .. }
        | dom::Event::UnmuteAsked { .. }
        | dom::Event::RoomEnded { .. }
        | dom::Event::Kicked { .. }
        | dom::Event::ConnectionReplaced { .. } => return moderation_frame(event),
    };
    Some(Broadcast { rev, frame: frame(t, None, None, d), audience })
}

/// Moderation events -> broadcast; `None` for internal ones (`Kicked` is
/// sent by the actor itself, before the close).
fn moderation_frame(event: &dom::Event) -> Option<Broadcast> {
    let mut target = None;
    let (rev, t, d) = match event {
        dom::Event::TrackUpdated { track_id, paused, rev } => {
            (*rev, "track.updated", json(&wire::TrackUpdatedEvent { track_id: track_id.to_string(), paused: Some(*paused), orientation: None, layers: None, rev: ms(*rev) }))
        }
        dom::Event::TrackOrientation { track_id, orientation, rev } => (
            *rev,
            "track.updated",
            json(&wire::TrackUpdatedEvent { track_id: track_id.to_string(), paused: None, orientation: Some(wire_orientation(*orientation)), layers: None, rev: ms(*rev) }),
        ),
        dom::Event::MediaMuted { user_id, kind, by, allow_unmute, rev } => {
            target = Some(vec![user_id.clone()]);
            (*rev, "media.muted", json(&wire::MediaMutedEvent { kind: media_kind(*kind), by: by.to_string(), allow_unmute: *allow_unmute, rev: Some(ms(*rev)) }))
        }
        dom::Event::UnmuteAllowed { user_id, kind, rev } => {
            target = Some(vec![user_id.clone()]);
            (*rev, "media.unmute_allowed", json(&wire::MediaUnmuteAllowedEvent { kind: media_kind(*kind), rev: Some(ms(*rev)) }))
        }
        dom::Event::UnmuteAsked { user_id, kind, by, rev } => {
            target = Some(vec![user_id.clone()]);
            (*rev, "media.unmute_asked", json(&wire::MediaUnmuteAskedEvent { kind: media_kind(*kind), by: by.to_string(), rev: Some(ms(*rev)) }))
        }
        dom::Event::RoomEnded { rev, by_api } => {
            let reason = if *by_api { wire::RoomEndedEventReason::Api } else { wire::RoomEndedEventReason::HostEnded };
            (*rev, "room.ended", json(&wire::RoomEndedEvent { reason }))
        }
        _ => return None,
    };
    Some(Broadcast { rev, frame: frame(t, None, None, d), audience: target })
}

/// Stored raw JSON text -> JSON value (stored text is always valid JSON).
fn raw_json(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or(Value::Null)
}

/// Domain chat message -> wire chat message.
pub fn chat_message(m: &dom::ChatMessage) -> wire::ChatMessage {
    wire::ChatMessage {
        message_id: m.id.clone(),
        from: m.from.to_string(),
        text: m.text.clone(),
        reply_to: m.reply_to.clone(),
        mentions: (!m.mentions.is_empty()).then(|| m.mentions.iter().map(ToString::to_string).collect()),
        ts: ms(m.ts_ms),
        rev: Some(ms(m.rev)),
    }
}

/// The effective room policy, as sent in the join reply.
pub fn policy(p: &dom::Policy) -> wire::RoomPolicy {
    let n = |v: usize| Some(i64::try_from(v).unwrap_or(i64::MAX));
    wire::RoomPolicy {
        max_participants: n(p.limits.max_participants),
        max_cohosts: n(p.limits.max_publishers.saturating_sub(1)),
        chat_history: n(p.chat.tail),
        chat_store: Some(true),
        single_session: Some(true),
        data_tracks: data::topic_decls(&p.data),
        cohost_mode: Some(match p.cohost.mode {
            dom::CohostMode::Closed => wire::CohostMode::Closed,
            dom::CohostMode::InviteOnly => wire::CohostMode::InviteOnly,
            dom::CohostMode::RequestApprove => wire::CohostMode::RequestApprove,
            dom::CohostMode::Open => wire::CohostMode::Open,
        }),
        invite_timeout_ms: Some(ms(p.cohost.invite_timeout_ms)),
        empty_timeout_ms: p.empty_timeout_ms.map(ms),
        recording: p.recording.as_ref().map(recording_policy),
        ..wire::RoomPolicy::default()
    }
}

/// Clients see that the room records itself, so an app can say so.
fn recording_policy(r: &dom::RecordingPolicy) -> wire::RecordingPolicy {
    wire::RecordingPolicy {
        auto: Some(true),
        who: Some(match r.who {
            dom::Recorded::Everyone => wire::RecordingWho::Everyone,
            dom::Recorded::Hosts => wire::RecordingWho::Hosts,
        }),
        layout: Some(r.layout.clone().unwrap_or_else(|| "scene".into())),
        orientation: r.orientation.map(wire_orientation),
        include_data: Some(r.include_data),
    }
}

pub fn invite_status(s: dom::InviteStatus) -> wire::InviteStatus {
    match s {
        dom::InviteStatus::Pending => wire::InviteStatus::Pending,
        dom::InviteStatus::Accepted => wire::InviteStatus::Accepted,
        dom::InviteStatus::Refused => wire::InviteStatus::Refused,
        dom::InviteStatus::Cancelled => wire::InviteStatus::Cancelled,
        dom::InviteStatus::Timeout => wire::InviteStatus::Timeout,
        dom::InviteStatus::Failed => wire::InviteStatus::Failed,
    }
}

/// Domain invitation -> wire invitation.
pub fn invite(i: &dom::Invite, status: wire::InviteStatus) -> wire::Invite {
    wire::Invite {
        invite_id: i.id.clone(),
        kind: match i.kind {
            dom::InviteKind::CohostRequest => wire::InviteKind::CohostRequest,
            dom::InviteKind::CohostInvite => wire::InviteKind::CohostInvite,
        },
        from: i.from.to_string(),
        to: i.to.as_ref().map(ToString::to_string),
        message: i.message.clone(),
        status,
        created_at: ms(i.created_ms),
        expires_at: ms(i.expires_ms),
    }
}

fn media_kind(k: dom::MediaKind) -> wire::MediaKindAV {
    match k {
        dom::MediaKind::Audio => wire::MediaKindAV::Audio,
        dom::MediaKind::Video => wire::MediaKindAV::Video,
    }
}

/// The `room.speakers` frame.
pub fn speakers_frame(dominant: Option<&dom::UserId>, speaking: &[dom::UserId]) -> String {
    frame("room.speakers", None, None, json(&wire::RoomSpeakersEvent { dominant: dominant.map(ToString::to_string), speaking: speaking.iter().map(ToString::to_string).collect() }))
}

/// The `room.kicked` frame for a kicked participant.
pub fn kicked_frame(reason: Option<&str>, ban_until: Option<u64>) -> String {
    frame("room.kicked", None, None, json(&wire::RoomKickedEvent { reason: reason.map(str::to_owned), ban_until: ban_until.map(ms) }))
}
