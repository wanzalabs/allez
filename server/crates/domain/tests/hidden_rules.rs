//! A hidden person is invisible to the others: they can't be
//! named, counted or guessed from a refusal.

mod common;

use common::{join, publish, request, who};
use allez_domain::*;

fn room(max_participants: usize) -> Room {
    let mut room = Room::new("r".into(), Policy { limits: Limits { max_participants, max_publishers: 5 }, ..Policy::default() });
    join(&mut room, "host", Role::Host, 1);
    room
}

fn joins(events: &[Event]) -> usize {
    events.iter().filter(|e| matches!(e, Event::ParticipantJoined { .. })).count()
}

#[test]
fn they_take_no_seat() {
    let mut room = room(2);
    join(&mut room, "watcher", Role::Hidden, 2);
    join(&mut room, "ann", Role::Audience, 3);
    assert_eq!(room.connect(request("ben", Role::Audience, "d", 4, None)).unwrap_err(), DomainError::RoomFull);
    join(&mut room, "second-watcher", Role::Hidden, 5);
    assert_eq!(room.participants.len(), 4);
}

#[test]
fn naming_them_is_like_naming_nobody() {
    let mut room = room(10);
    join(&mut room, "watcher", Role::Hidden, 2);
    for target in ["watcher", "nobody"] {
        let target = UserId::from(target);
        let gone = Err(DomainError::NotInRoom(target.clone()));
        let actor = || UserId::from("host");
        assert_eq!(room.handle(Command::Kick { user_id: actor(), connection: 1, target: target.clone(), reason: None, ban_ms: None, now_ms: 1 }), gone);
        assert_eq!(room.handle(Command::Mute { user_id: actor(), connection: 1, target: target.clone(), kind: MediaKind::Audio, allow_unmute: false }), gone);
        assert_eq!(room.handle(Command::SetRole { user_id: actor(), connection: 1, target: target.clone(), role: Role::Cohost }), gone);
        let invite = InviteCreate { user_id: actor(), connection: 1, kind: InviteKind::CohostInvite, to: Some(target.clone()), message: None, new_id: "i".into(), now_ms: 1 };
        assert_eq!(room.create_invite(invite).map(|_| ()), Err(DomainError::NotInRoom(target)));
    }
    let post = ChatPost { user_id: "host".into(), connection: 1, client_msg_id: "c".into(), new_message_id: "m".into(), text: "hi".into(), reply_to: None, mentions: vec!["watcher".into(), "host".into()], now_ms: 1 };
    assert_eq!(room.post_chat(post).unwrap().message.mentions, ["host".into()]);

    // Your backend knows them, and can remove them.
    let events = room.handle(Command::ServerKick { target: "watcher".into(), reason: None, ban_ms: None, now_ms: 1 }).unwrap();
    assert!(events.iter().any(|e| matches!(e, Event::ParticipantLeft { hidden: true, .. })));
}

#[test]
fn coming_back_hidden_is_leaving_and_the_other_way_is_joining() {
    let mut room = room(2);
    let session = join(&mut room, "ann", Role::Cohost, 2).session_id;
    publish(&mut room, "ann", "t1", 2).unwrap();

    let hidden = room.connect(request("ann", Role::Hidden, "d-ann", 3, Some(&session))).unwrap();
    assert_eq!(hidden.outcome, ConnectOutcome::Joined);
    assert!(matches!(hidden.events[0], Event::ConnectionReplaced { old_connection: 2, .. }));
    assert!(matches!(hidden.events[1], Event::TrackUnpublished { .. }));
    assert!(matches!(hidden.events[2], Event::ParticipantLeft { hidden: false, reason: LeaveReason::Replaced, .. }));
    assert_eq!((joins(&hidden.events), hidden.events.len()), (1, 4));
    assert!(room.tracks.is_empty());

    // Showing up again needs a seat, and being refused one changes nothing.
    join(&mut room, "ben", Role::Audience, 4);
    let refused = room.connect(request("ann", Role::Audience, "d-ann", 5, None));
    assert_eq!(refused.unwrap_err(), DomainError::RoomFull);
    assert_eq!((who(&room, "ann").role, who(&room, "ann").connection), (Role::Hidden, 3));

    room.handle(Command::Leave { user_id: "ben".into(), reason: LeaveReason::Leave, connection: None }).unwrap();
    let back = room.connect(request("ann", Role::Audience, "d-ann", 6, None)).unwrap();
    assert!(back.events.iter().any(|e| matches!(e, Event::ParticipantLeft { hidden: true, .. })));
    assert_eq!((joins(&back.events), who(&room, "ann").role), (1, Role::Audience));
}
