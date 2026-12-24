//! Publishing, capacity and ownership rules.

mod common;

use common::{camera, join, publish};
use allez_domain::*;

#[test]
fn revisions_strictly_increase() {
    let mut room = Room::new("r".into(), Policy::default());
    join(&mut room, "host", Role::Host, 1);
    join(&mut room, "viewer", Role::Audience, 2);
    publish(&mut room, "host", "t1", 1).unwrap();
    let events = room.handle(Command::Leave { user_id: "host".into(), reason: LeaveReason::Leave, connection: Some(1) }).unwrap();
    let revs: Vec<u64> = events
        .iter()
        .map(|e| match e {
            Event::TrackUnpublished { rev, .. } | Event::ParticipantLeft { rev, .. } => *rev,
            _ => unreachable!(),
        })
        .collect();
    assert_eq!(revs, vec![4, 5]);
    assert_eq!(room.rev, 5);
}

#[test]
fn audience_cannot_publish_video() {
    let mut room = Room::new("r".into(), Policy::default());
    join(&mut room, "viewer", Role::Audience, 1);
    assert_eq!(publish(&mut room, "viewer", "t1", 1).unwrap_err(), DomainError::Forbidden(Capability::PublishVideo));
    assert!(room.tracks.is_empty(), "failed command leaves the room unchanged");
    assert_eq!(room.rev, 1);
}

#[test]
fn only_the_owner_unpublishes() {
    let mut room = Room::new("r".into(), Policy::default());
    join(&mut room, "host", Role::Host, 1);
    join(&mut room, "co", Role::Cohost, 2);
    publish(&mut room, "host", "t1", 1).unwrap();
    let err = room.handle(Command::Unpublish { user_id: "co".into(), connection: 2, track_id: "t1".into() }).unwrap_err();
    assert_eq!(err, DomainError::NotOwner("t1".into()));

    let stale = room.handle(Command::Unpublish { user_id: "host".into(), connection: 9, track_id: "t1".into() });
    assert!(stale.is_err(), "a stale connection can't unpublish");
    let events = room.handle(Command::Unpublish { user_id: "host".into(), connection: 1, track_id: "t1".into() }).unwrap();
    assert!(matches!(events.as_slice(), [Event::TrackUnpublished { reason: UnpublishReason::Unpublished, .. }]));
    assert!(room.tracks.is_empty());
}

#[test]
fn capacity() {
    let mut room = Room::new("r".into(), Policy { limits: Limits { max_participants: 1, max_publishers: 1 }, ..Policy::default() });
    join(&mut room, "a", Role::Audience, 1);
    let full = room.connect(common::request("b", Role::Audience, "d-b", 2, None));
    assert_eq!(full.unwrap_err(), DomainError::RoomFull);
}

#[test]
fn publisher_limit_counts_people_not_tracks() {
    let mut room = Room::new("r".into(), Policy { limits: Limits { max_participants: 10, max_publishers: 1 }, ..Policy::default() });
    join(&mut room, "host", Role::Host, 1);
    join(&mut room, "co", Role::Cohost, 2);
    publish(&mut room, "host", "t1", 1).unwrap();
    let mut mic = camera("host", "t2");
    mic.kind = MediaKind::Audio;
    mic.source = TrackSource::Microphone;
    room.handle(Command::Publish { track: mic, connection: 1 }).expect("same publisher may add a second track");
    assert_eq!(publish(&mut room, "co", "t3", 2).unwrap_err(), DomainError::PublisherLimit);
}

#[test]
fn subscribe_needs_cap_and_existing_track() {
    let mut room = Room::new("r".into(), Policy::default());
    join(&mut room, "host", Role::Host, 1);
    join(&mut room, "viewer", Role::Audience, 2);
    assert_eq!(room.authorize_subscribe(&"viewer".into(), &"nope".into()).unwrap_err(), DomainError::UnknownTrack("nope".into()));
    publish(&mut room, "host", "t1", 1).unwrap();
    room.authorize_subscribe(&"viewer".into(), &"t1".into()).unwrap();
}

#[test]
fn simulcast_layers_are_camera_video_only_and_ordered() {
    let l = |index| Layer { index, max_bitrate_bps: None, width: None, height: None };
    assert!(Track::check_layers(MediaKind::Video, TrackSource::Camera, &[l(0), l(1), l(2)]).is_ok());
    assert!(Track::check_layers(MediaKind::Audio, TrackSource::Microphone, &[]).is_ok(), "one stream is always fine");
    assert!(Track::check_layers(MediaKind::Video, TrackSource::Screen, &[l(0), l(1)]).is_err());
    assert!(Track::check_layers(MediaKind::Audio, TrackSource::Microphone, &[l(0), l(1)]).is_err());
    assert!(Track::check_layers(MediaKind::Video, TrackSource::Camera, &[l(0), l(2)]).is_err(), "gap");
    assert!(Track::check_layers(MediaKind::Video, TrackSource::Camera, &[l(0), l(1), l(2), l(3)]).is_err(), "too many");
}
