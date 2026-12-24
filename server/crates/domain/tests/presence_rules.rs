//! Connect / disconnect / grace / leave decision table.

mod common;

use common::{join, publish, request, who};
use allez_domain::*;

const NONE: [&str; 0] = [];

fn kinds(events: &[Event]) -> Vec<&'static str> {
    events
        .iter()
        .map(|e| match e {
            Event::ParticipantJoined { .. } => "joined",
            Event::ParticipantReconnecting { .. } => "reconnecting",
            Event::ParticipantReconnected { .. } => "reconnected",
            Event::ParticipantLeft { .. } => "left",
            Event::TrackPublished { .. } => "published",
            Event::TrackUnpublished { .. } => "unpublished",
            Event::ConnectionReplaced { .. } => "replaced",
            Event::StateChanged { .. } => "state",
            Event::InviteCreated { .. } | Event::InviteUpdated { .. } => "invite",
            Event::RoleChanged { .. } => "role",
            Event::ParticipantUpdated { .. } => "updated",
            Event::TrackUpdated { .. } | Event::TrackOrientation { .. } | Event::MediaMuted { .. } | Event::UnmuteAllowed { .. } | Event::UnmuteAsked { .. } => "media",
            Event::Kicked { .. } | Event::RoomEnded { .. } => "moderation",
            Event::ChatPosted { .. } | Event::ChatDeleted { .. } | Event::ChatCleared { .. } => "chat",
        })
        .collect()
}

fn room_with_host() -> (Room, String) {
    let mut room = Room::new("r".into(), Policy::default());
    let session = join(&mut room, "host", Role::Host, 1).session_id;
    publish(&mut room, "host", "t1", 1).unwrap();
    (room, session)
}

#[test]
fn disconnect_keeps_participant_and_drops_tracks() {
    let (mut room, _) = room_with_host();
    let events = room.handle(Command::Disconnect { user_id: "host".into(), connection: 1 }).unwrap();
    assert_eq!(kinds(&events), ["unpublished", "reconnecting"]);
    assert!(who(&room, "host").reconnecting);
    assert!(room.tracks.is_empty());
    // A second disconnect for the same connection changes nothing.
    assert_eq!(kinds(&room.handle(Command::Disconnect { user_id: "host".into(), connection: 1 }).unwrap()), NONE);
}

#[test]
fn resume_with_session_allows_diff_and_keeps_session() {
    let (mut room, session) = room_with_host();
    room.handle(Command::Disconnect { user_id: "host".into(), connection: 1 }).unwrap();
    let c = room.connect(request("host", Role::Host, "d-host", 2, Some(&session))).unwrap();
    assert_eq!(c.outcome, ConnectOutcome::Resumed);
    assert!(c.outcome.allows_diff());
    assert_eq!(c.session_id, session);
    assert_eq!(kinds(&c.events), ["reconnected"]);
    assert_eq!(who(&room, "host").connection, 2);
    assert!(!who(&room, "host").reconnecting);
}

#[test]
fn takeover_without_session_gets_snapshot() {
    let (mut room, _) = room_with_host();
    room.handle(Command::Disconnect { user_id: "host".into(), connection: 1 }).unwrap();
    let c = room.connect(request("host", Role::Host, "other-device", 2, None)).unwrap();
    assert_eq!(c.outcome, ConnectOutcome::TookOver);
    assert!(!c.outcome.allows_diff());
}

#[test]
fn live_connection_is_replaced_by_same_device() {
    let (mut room, _) = room_with_host();
    let c = room.connect(request("host", Role::Host, "d-host", 2, None)).unwrap();
    assert_eq!(c.outcome, ConnectOutcome::Replaced { session_matched: false });
    assert_eq!(kinds(&c.events), ["unpublished", "replaced"]);
    assert!(matches!(c.events.last(), Some(Event::ConnectionReplaced { old_connection: 1, .. })));
}

#[test]
fn live_connection_from_other_device_conflicts() {
    let (mut room, _) = room_with_host();
    let err = room.connect(request("host", Role::Host, "other-device", 2, None)).unwrap_err();
    assert_eq!(err, DomainError::AlreadyJoined("host".into()));
    assert_eq!(who(&room, "host").connection, 1, "unchanged");
}

#[test]
fn stale_connection_cannot_evict_its_replacement() {
    let (mut room, session) = room_with_host();
    // New connection replaces the still-open old one (wifi -> cellular).
    room.connect(request("host", Role::Host, "d-host", 2, Some(&session))).unwrap();
    // The old socket finally closes; its disconnect and leave are ignored.
    assert_eq!(kinds(&room.handle(Command::Disconnect { user_id: "host".into(), connection: 1 }).unwrap()), NONE);
    assert_eq!(kinds(&room.handle(Command::Leave { user_id: "host".into(), reason: LeaveReason::Leave, connection: Some(1) }).unwrap()), NONE);
    assert!(!who(&room, "host").reconnecting);
    // Nor can it publish.
    assert_eq!(publish(&mut room, "host", "t9", 1).unwrap_err(), DomainError::StaleConnection);
    publish(&mut room, "host", "t9", 2).unwrap();
}

#[test]
fn grace_expiry_removes_only_if_still_gone() {
    let (mut room, session) = room_with_host();
    room.handle(Command::Disconnect { user_id: "host".into(), connection: 1 }).unwrap();
    room.connect(request("host", Role::Host, "d-host", 2, Some(&session))).unwrap();
    assert_eq!(kinds(&room.handle(Command::GraceExpired { user_id: "host".into(), connection: 1 }).unwrap()), NONE, "came back in time");

    room.handle(Command::Disconnect { user_id: "host".into(), connection: 2 }).unwrap();
    let events = room.handle(Command::GraceExpired { user_id: "host".into(), connection: 2 }).unwrap();
    assert_eq!(kinds(&events), ["left"]);
    assert!(matches!(events[0], Event::ParticipantLeft { reason: LeaveReason::Timeout, .. }));
    assert!(room.is_empty());
}

#[test]
fn server_side_leave_ignores_connection() {
    let (mut room, _) = room_with_host();
    let events = room.handle(Command::Leave { user_id: "host".into(), reason: LeaveReason::Kicked, connection: None }).unwrap();
    assert_eq!(kinds(&events), ["unpublished", "left"]);
}
