//! Moderation rules.

mod common;

use common::{join, publish, request, who};
use allez_domain::*;

fn room() -> Room {
    let mut room = Room::new("r".into(), Policy::default());
    join(&mut room, "host", Role::Host, 1);
    join(&mut room, "co", Role::Cohost, 2);
    join(&mut room, "viewer", Role::Audience, 3);
    room
}

fn cmd(room: &mut Room, c: Command) -> Result<Vec<Event>, DomainError> {
    room.handle(c)
}

fn mute(room: &mut Room, target: &str, allow: bool) -> Result<Vec<Event>, DomainError> {
    cmd(room, Command::Mute { user_id: "host".into(), connection: 1, target: target.into(), kind: MediaKind::Video, allow_unmute: allow })
}

fn resume(room: &mut Room, track: &str) -> Result<Vec<Event>, DomainError> {
    cmd(room, Command::ResumeTrack { user_id: "co".into(), connection: 2, track_id: track.into() })
}

#[test]
fn kick_removes_bans_and_ban_expires() {
    let mut room = room();
    let events = cmd(&mut room, Command::Kick { user_id: "host".into(), connection: 1, target: "viewer".into(), reason: Some("spam".into()), ban_ms: Some(10_000), now_ms: 1_000 }).unwrap();
    assert!(matches!(&events[0], Event::Kicked { ban_until: Some(11_000), .. }), "kicked first, then removal");
    assert!(events.iter().any(|e| matches!(e, Event::ParticipantLeft { reason: LeaveReason::Kicked, .. })));
    assert!(!room.participants.contains_key(&"viewer".into()));

    let mut again = request("viewer", Role::Audience, "d-viewer", 9, None);
    again.now_ms = 5_000;
    assert_eq!(room.connect(again.clone()).unwrap_err(), DomainError::Banned);
    again.now_ms = 11_000;
    room.connect(again).expect("ban expired");
}

#[test]
fn kick_without_ban_allows_rejoin_and_guards() {
    let mut room = room();
    cmd(&mut room, Command::Kick { user_id: "host".into(), connection: 1, target: "viewer".into(), reason: None, ban_ms: None, now_ms: 1 }).unwrap();
    room.connect(request("viewer", Role::Audience, "d-viewer", 9, None)).expect("no ban");
    let kick = |room: &mut Room, actor: &str, c: u64, target: &str| cmd(room, Command::Kick { user_id: actor.into(), connection: c, target: target.into(), reason: None, ban_ms: None, now_ms: 1 });
    assert_eq!(kick(&mut room, "co", 2, "viewer").unwrap_err(), DomainError::Forbidden(Capability::Moderate));
    assert_eq!(kick(&mut room, "host", 1, "host").unwrap_err(), DomainError::InvalidTarget);
}

#[test]
fn kicking_a_reconnecting_participant_works() {
    let mut room = room();
    cmd(&mut room, Command::Disconnect { user_id: "viewer".into(), connection: 3 }).unwrap();
    let events = cmd(&mut room, Command::Kick { user_id: "host".into(), connection: 1, target: "viewer".into(), reason: None, ban_ms: None, now_ms: 1 }).unwrap();
    assert!(events.iter().any(|e| matches!(e, Event::ParticipantLeft { .. })));
}

#[test]
fn mute_pauses_tracks_and_blocks_resume_until_allowed() {
    let mut room = room();
    publish(&mut room, "co", "cam", 2).unwrap();
    let events = mute(&mut room, "co", false).unwrap();
    assert!(events.iter().any(|e| matches!(e, Event::TrackUpdated { paused: true, .. })));
    assert!(events.iter().any(|e| matches!(e, Event::MediaMuted { allow_unmute: false, .. })));
    assert!(room.tracks[&TrackId::from("cam")].paused);
    assert_eq!(resume(&mut room, "cam").unwrap_err(), DomainError::MutedByModerator);

    // Lifting the hold: a repeat with allow_unmute.
    let lifted = mute(&mut room, "co", true).unwrap();
    assert!(matches!(lifted.as_slice(), [Event::UnmuteAllowed { .. }]));
    assert!(room.tracks[&TrackId::from("cam")].paused, "moderators can't switch cameras on");
    let resumed = resume(&mut room, "cam").unwrap();
    assert!(matches!(resumed.as_slice(), [Event::TrackUpdated { paused: false, .. }]));
    assert!(!room.mutes.contains_key(&("co".into(), MediaKind::Video)), "resuming clears the mute");
}

#[test]
fn asking_to_unmute_reaches_those_who_may_and_are_off() {
    let ask = |room: &mut Room, actor: &str, c: u64, target: Option<&str>| cmd(room, Command::AskUnmute { user_id: actor.into(), connection: c, target: target.map(Into::into), kind: MediaKind::Video });
    let asked = |events: &[Event]| events.iter().map(|e| if let Event::UnmuteAsked { user_id, .. } = e { user_id.to_string() } else { panic!("{e:?}") }).collect::<Vec<_>>();
    let mut room = room();
    publish(&mut room, "co", "cam", 2).unwrap();
    assert!(ask(&mut room, "host", 1, None).unwrap().is_empty(), "it's on");

    // Asking lifts the hold, but nothing starts by itself.
    mute(&mut room, "co", false).unwrap();
    assert_eq!(asked(&ask(&mut room, "host", 1, Some("co")).unwrap()), ["co"]);
    assert!(room.tracks[&TrackId::from("cam")].paused);
    resume(&mut room, "cam").unwrap();

    // Everyone: not the audience, who may not send, nor the hosts.
    mute(&mut room, "co", true).unwrap();
    assert_eq!(asked(&ask(&mut room, "host", 1, None).unwrap()), ["co"]);
    assert_eq!(ask(&mut room, "host", 1, Some("viewer")).unwrap_err(), DomainError::InvalidTarget);
    assert_eq!(ask(&mut room, "co", 2, None).unwrap_err(), DomainError::Forbidden(Capability::Moderate));
}

#[test]
fn muting_twice_tells_once() {
    let mut room = room();
    publish(&mut room, "co", "cam", 2).unwrap();
    assert!(!mute(&mut room, "co", true).unwrap().is_empty());
    assert!(mute(&mut room, "co", true).unwrap().is_empty());
}

#[test]
fn mute_survives_reconnect_and_reproduce() {
    let mut room = room();
    publish(&mut room, "co", "cam", 2).unwrap();
    mute(&mut room, "co", false).unwrap();

    // Reconnect: the track dies with the connection, the mute does not.
    cmd(&mut room, Command::Disconnect { user_id: "co".into(), connection: 2 }).unwrap();
    let session = who(&room, "co").session_id.clone();
    let back = room.connect(request("co", Role::Cohost, "d-co", 7, Some(&session))).unwrap();
    assert!(back.events.iter().any(|e| matches!(e, Event::MediaMuted { .. })), "reminder after rejoin");

    publish(&mut room, "co", "cam2", 7).unwrap();
    assert!(room.tracks[&TrackId::from("cam2")].paused, "re-produced track starts paused");
}

#[test]
fn mute_all_and_owner_pause() {
    let mut room = room();
    publish(&mut room, "co", "cam", 2).unwrap();
    let events = cmd(&mut room, Command::MuteAll { user_id: "host".into(), connection: 1, kind: MediaKind::Video, roles: vec![Role::Cohost, Role::Audience], allow_unmute: true }).unwrap();
    let muted: Vec<_> = events.iter().filter_map(|e| if let Event::MediaMuted { user_id, .. } = e { Some(user_id.as_str()) } else { None }).collect();
    assert_eq!(muted, ["co", "viewer"], "everyone but the host");

    let mut room = self::room();
    publish(&mut room, "co", "cam", 2).unwrap();
    let paused = cmd(&mut room, Command::PauseTrack { user_id: "co".into(), connection: 2, track_id: "cam".into() }).unwrap();
    assert!(matches!(paused.as_slice(), [Event::TrackUpdated { paused: true, .. }]));
    assert!(!who(&room, "co").publishes(&room, MediaKind::Video));
    assert_eq!(cmd(&mut room, Command::PauseTrack { user_id: "host".into(), connection: 1, track_id: "cam".into() }).unwrap_err(), DomainError::NotOwner("cam".into()));
    resume(&mut room, "cam").unwrap();
}

#[test]
fn end_room_needs_the_cap_and_closes_admission() {
    let mut room = room();
    assert_eq!(cmd(&mut room, Command::EndRoom { user_id: "co".into(), connection: 2 }).unwrap_err(), DomainError::Forbidden(Capability::RoomEnd));
    let events = cmd(&mut room, Command::EndRoom { user_id: "host".into(), connection: 1 }).unwrap();
    assert!(matches!(events.as_slice(), [Event::RoomEnded { .. }]));
    assert_eq!(room.connect(request("late", Role::Audience, "d-late", 9, None)).unwrap_err(), DomainError::RoomEnded);
}

#[test]
fn mute_survives_leaving_and_grace_expiry() {
    for leave in [true, false] {
        let mut room = room();
        mute(&mut room, "co", false).unwrap();
        if leave {
            cmd(&mut room, Command::Leave { user_id: "co".into(), reason: LeaveReason::Leave, connection: Some(2) }).unwrap();
        } else {
            cmd(&mut room, Command::Disconnect { user_id: "co".into(), connection: 2 }).unwrap();
            cmd(&mut room, Command::GraceExpired { user_id: "co".into(), connection: 2 }).unwrap();
        }
        assert!(!room.participants.contains_key(&"co".into()));

        let back = room.connect(request("co", Role::Cohost, "d-co", 7, None)).unwrap();
        assert!(back.events.iter().any(|e| matches!(e, Event::MediaMuted { .. })), "reminder after a fresh join");
        publish(&mut room, "co", "cam", 7).unwrap();
        assert!(room.tracks[&TrackId::from("cam")].paused, "starts paused (leave={leave})");
        let refused = cmd(&mut room, Command::ResumeTrack { user_id: "co".into(), connection: 7, track_id: "cam".into() });
        assert_eq!(refused.unwrap_err(), DomainError::MutedByModerator);
    }
}
