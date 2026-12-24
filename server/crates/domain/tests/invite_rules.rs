//! Co-host invitations and role changes.

mod common;

use common::{join, publish, who};
use allez_domain::*;

fn room() -> Room {
    let mut room = Room::new("r".into(), Policy::default());
    join(&mut room, "host", Role::Host, 1);
    join(&mut room, "viewer", Role::Audience, 2);
    join(&mut room, "bystander", Role::Audience, 3);
    room
}

fn request(room: &mut Room, user: &str, connection: u64) -> Result<(Invite, Vec<Event>), DomainError> {
    room.create_invite(InviteCreate { user_id: user.into(), connection, kind: InviteKind::CohostRequest, to: None, message: None, new_id: format!("inv-{user}"), now_ms: 1 })
}

fn respond(room: &mut Room, user: &str, connection: u64, id: &str, accept: bool) -> Result<Vec<Event>, DomainError> {
    room.handle(Command::RespondInvite { user_id: user.into(), connection, invite_id: id.into(), accept })
}

fn status_of(events: &[Event]) -> Option<InviteStatus> {
    events.iter().find_map(|e| match e {
        Event::InviteUpdated { status, .. } => Some(*status),
        _ => None,
    })
}

#[test]
fn request_is_seen_by_answerers_not_bystanders_and_accept_promotes() {
    let mut room = room();
    let (invite, events) = request(&mut room, "viewer", 2).unwrap();
    let Event::InviteCreated { audience, .. } = &events[0] else { panic!() };
    assert!(audience.contains(&"host".into()) && audience.contains(&"viewer".into()));
    assert!(!audience.contains(&"bystander".into()), "targeted delivery");
    assert!(!room.can_see_invite(&"bystander".into(), &invite));

    let (again, none) = request(&mut room, "viewer", 2).unwrap();
    assert_eq!((again.id.as_str(), none.len()), ("inv-viewer", 0), "a repeat returns the pending one");

    assert!(respond(&mut room, "bystander", 3, &invite.id, true).is_err(), "bystanders can't answer");
    let events = respond(&mut room, "host", 1, &invite.id, true).unwrap();
    assert_eq!(status_of(&events), Some(InviteStatus::Accepted));
    assert!(events.iter().any(|e| matches!(e, Event::RoleChanged { role: Role::Cohost, .. })));
    assert_eq!(who(&room, "viewer").role, Role::Cohost);
    assert!(who(&room, "viewer").caps.has(&Capability::PublishVideo));
    assert_eq!(respond(&mut room, "host", 1, &invite.id, true).unwrap_err(), DomainError::UnknownInvite(invite.id), "first answer wins");
}

#[test]
fn invite_target_answers_refuse_cancel_and_timeout() {
    let mut room = room();
    let create = |room: &mut Room, id: &str| {
        room.create_invite(InviteCreate { user_id: "host".into(), connection: 1, kind: InviteKind::CohostInvite, to: Some("viewer".into()), message: None, new_id: id.into(), now_ms: 1 })
    };
    let (a, _) = create(&mut room, "a").unwrap();
    assert!(respond(&mut room, "host", 1, &a.id, true).is_err(), "only the target answers an invite");
    assert_eq!(status_of(&respond(&mut room, "viewer", 2, &a.id, false).unwrap()), Some(InviteStatus::Refused));
    assert_eq!(who(&room, "viewer").role, Role::Audience);

    let (b, _) = create(&mut room, "b").unwrap();
    let cancelled = room.handle(Command::CancelInvite { user_id: "host".into(), connection: 1, invite_id: b.id.clone() }).unwrap();
    assert_eq!(status_of(&cancelled), Some(InviteStatus::Cancelled));

    let (c, _) = create(&mut room, "c").unwrap();
    assert_eq!(status_of(&room.handle(Command::ExpireInvite { invite_id: c.id.clone() }).unwrap()), Some(InviteStatus::Timeout));
    assert!(room.handle(Command::ExpireInvite { invite_id: c.id }).unwrap().is_empty(), "already closed");
}

#[test]
fn cohost_limit_fails_the_accept() {
    let mut policy = Policy::default();
    policy.cohost.max_cohosts = 0;
    let mut room = Room::new("r".into(), policy);
    join(&mut room, "host", Role::Host, 1);
    join(&mut room, "viewer", Role::Audience, 2);
    let (invite, _) = request(&mut room, "viewer", 2).unwrap();
    let events = respond(&mut room, "host", 1, &invite.id, true).unwrap();
    assert_eq!(status_of(&events), Some(InviteStatus::Failed));
    assert!(events.iter().any(|e| matches!(e, Event::InviteUpdated { reason: Some("cohost_limit"), .. })));
    assert_eq!(who(&room, "viewer").role, Role::Audience);
}

#[test]
fn open_mode_auto_accepts_and_closed_mode_refuses() {
    let mut policy = Policy::default();
    policy.cohost.mode = CohostMode::Open;
    let mut room = Room::new("r".into(), policy.clone());
    join(&mut room, "viewer", Role::Audience, 2);
    let (_, events) = request(&mut room, "viewer", 2).unwrap();
    assert_eq!(status_of(&events), Some(InviteStatus::Accepted));
    assert!(matches!(events.iter().find(|e| matches!(e, Event::InviteUpdated { .. })), Some(Event::InviteUpdated { by: None, .. })), "accepted by the server");

    policy.cohost.mode = CohostMode::Closed;
    let mut closed = Room::new("r".into(), policy);
    join(&mut closed, "viewer", Role::Audience, 2);
    assert_eq!(request(&mut closed, "viewer", 2).unwrap_err(), DomainError::CohostModeForbids);
}

#[test]
fn leaving_cancels_pending_invites_but_a_disconnect_does_not() {
    let mut room = room();
    request(&mut room, "viewer", 2).unwrap();
    let dropped = room.handle(Command::Disconnect { user_id: "viewer".into(), connection: 2 }).unwrap();
    assert_eq!(status_of(&dropped), None, "a disconnect keeps the request");
    let left = room.handle(Command::GraceExpired { user_id: "viewer".into(), connection: 2 }).unwrap();
    assert_eq!(status_of(&left), Some(InviteStatus::Cancelled));
    assert!(room.invites.is_empty());
}

#[test]
fn demotion_drops_media_with_reason_and_keeps_token_caps() {
    let mut room = Room::new("r".into(), Policy::default());
    join(&mut room, "host", Role::Host, 1);
    let mut req = common::request("co", Role::Cohost, "d-co", 2, None);
    let token_caps = vec![Capability::Subscribe, Capability::PublishVideo, Capability::PublishData("hr".into())];
    req.caps = Capabilities::granted(Role::Cohost, Some(&token_caps));
    req.token_caps = Some(token_caps);
    room.connect(req).unwrap();
    publish(&mut room, "co", "t1", 2).unwrap();

    let events = room.handle(Command::SetRole { user_id: "host".into(), connection: 1, target: "co".into(), role: Role::Audience }).unwrap();
    assert!(events.iter().any(|e| matches!(e, Event::TrackUnpublished { reason: UnpublishReason::Demoted, .. })));
    assert!(room.tracks.is_empty());
    let caps = &who(&room, "co").caps;
    assert!(!caps.has(&Capability::PublishVideo), "demoted");
    assert!(caps.has(&Capability::PublishData("hr".into())), "token's data cap survives");
    assert!(!caps.has(&Capability::ChatSend), "token narrowing is kept on re-grant");

    let promoted = room.handle(Command::SetRole { user_id: "host".into(), connection: 1, target: "co".into(), role: Role::Cohost }).unwrap();
    assert!(promoted.iter().any(|e| matches!(e, Event::RoleChanged { role: Role::Cohost, .. })));
}

#[test]
fn a_cohost_goes_back_to_watching_alone_and_may_return_in_an_open_room() {
    let mut policy = Policy::default();
    policy.cohost.mode = CohostMode::Open;
    let mut room = Room::new("r".into(), policy);
    join(&mut room, "host", Role::Host, 1);
    join(&mut room, "co", Role::Cohost, 2);
    join(&mut room, "other", Role::Cohost, 3);
    publish(&mut room, "co", "t1", 2).unwrap();
    let set = |room: &mut Room, target: &str, role: Role| room.handle(Command::SetRole { user_id: "co".into(), connection: 2, target: target.into(), role });

    assert_eq!(set(&mut room, "other", Role::Audience).unwrap_err(), DomainError::Forbidden(Capability::Moderate), "only yourself");
    let events = set(&mut room, "co", Role::Audience).unwrap();
    assert!(events.iter().any(|e| matches!(e, Event::TrackUnpublished { reason: UnpublishReason::Demoted, .. })));
    assert!(events.iter().any(|e| matches!(e, Event::RoleChanged { role: Role::Audience, by: Some(by), .. } if by == &"co".into())));
    assert!(!who(&room, "co").caps.has(&Capability::PublishVideo));
    assert!(set(&mut room, "co", Role::Audience).unwrap().is_empty(), "already watching");
    assert_eq!(set(&mut room, "co", Role::Cohost).unwrap_err(), DomainError::Forbidden(Capability::Moderate), "going up is a request");

    // A reconnect with the same co-host token doesn't put them back on camera.
    room.handle(Command::Disconnect { user_id: "co".into(), connection: 2 }).unwrap();
    room.connect(common::request("co", Role::Cohost, "d-co", 4, None)).unwrap();
    assert_eq!(who(&room, "co").role, Role::Audience);

    let (_, events) = request(&mut room, "co", 4).unwrap();
    assert_eq!(status_of(&events), Some(InviteStatus::Accepted));
    assert_eq!(who(&room, "co").role, Role::Cohost);
}

#[test]
fn role_change_guards() {
    let mut room = room();
    let set = |room: &mut Room, actor: &str, c: u64, target: &str, role: Role| room.handle(Command::SetRole { user_id: actor.into(), connection: c, target: target.into(), role });
    assert_eq!(set(&mut room, "viewer", 2, "bystander", Role::Cohost).unwrap_err(), DomainError::Forbidden(Capability::Moderate));
    assert_eq!(set(&mut room, "host", 1, "host", Role::Audience).unwrap_err(), DomainError::InvalidRoleChange, "host is fixed");
    assert_eq!(set(&mut room, "host", 1, "viewer", Role::Host).unwrap_err(), DomainError::InvalidRoleChange);
    assert_eq!(set(&mut room, "host", 99, "viewer", Role::Cohost).unwrap_err(), DomainError::StaleConnection);
}
