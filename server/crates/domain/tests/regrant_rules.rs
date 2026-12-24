//! A rejoin takes the new token's name, role and capabilities,
//! except a role the room set, which outlives a token that still carries
//! the old role.

mod common;

use common::{join, request, who};
use allez_domain::*;

fn data(labels: &[&str]) -> Vec<Capability> {
    let mut caps = vec![Capability::Subscribe];
    caps.extend(labels.iter().map(|l| Capability::PublishData((*l).into())));
    caps
}

/// A connect request for `user` whose token lists exactly `caps`.
fn with_caps(user: &str, role: Role, device: &str, connection: u64, resume: Option<&str>, caps: &[Capability]) -> ConnectRequest {
    let mut req = request(user, role, device, connection, resume);
    req.caps = Capabilities::granted(role, Some(caps));
    req.token_caps = Some(caps.to_vec());
    req
}

fn disconnect(room: &mut Room, user: &str, connection: u64) {
    room.handle(Command::Disconnect { user_id: user.into(), connection }).unwrap();
}

/// The role changes in `events`, as (role, may publish data `label`, by).
fn role_changes(events: &[Event], label: &str) -> Vec<(Role, bool, Option<UserId>)> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::RoleChanged { role, caps, by, .. } => Some((*role, caps.has(&Capability::PublishData(label.into())), by.clone())),
            _ => None,
        })
        .collect()
}

fn changes_role(events: &[Event]) -> bool {
    events.iter().any(|e| matches!(e, Event::RoleChanged { .. }))
}

fn room() -> Room {
    let mut room = Room::new("r".into(), Policy::default());
    join(&mut room, "host", Role::Host, 1);
    room
}

#[test]
fn takeover_takes_the_new_tokens_caps() {
    // The allez-databot case: a second run, same user, other data labels.
    let mut room = room();
    room.connect(with_caps("bot", Role::Audience, "d-bot", 2, None, &data(&["score"]))).unwrap();
    disconnect(&mut room, "bot", 2);
    let c = room.connect(with_caps("bot", Role::Audience, "d-bot-2", 3, None, &data(&["hr"]))).unwrap();
    assert_eq!(c.outcome, ConnectOutcome::TookOver);
    assert_eq!(role_changes(&c.events, "hr"), [(Role::Audience, true, None)]);
    let bot = who(&room, "bot");
    assert!(bot.caps.has(&Capability::PublishData("hr".into())));
    assert!(!bot.caps.has(&Capability::PublishData("score".into())));
    assert_eq!(bot.token_caps.as_deref(), Some(&data(&["hr"])[..]));
}

#[test]
fn replace_takes_the_new_tokens_caps() {
    let mut room = room();
    room.connect(with_caps("bot", Role::Audience, "d-bot", 2, None, &data(&["score"]))).unwrap();
    let c = room.connect(with_caps("bot", Role::Audience, "d-bot", 3, None, &data(&["hr"]))).unwrap();
    assert_eq!(c.outcome, ConnectOutcome::Replaced { session_matched: false });
    assert_eq!(role_changes(&c.events, "hr"), [(Role::Audience, true, None)]);
    assert!(!who(&room, "bot").caps.has(&Capability::PublishData("score".into())));
}

#[test]
fn resume_takes_the_new_tokens_caps_and_name() {
    let mut room = room();
    let session = room.connect(with_caps("bot", Role::Audience, "d-bot", 2, None, &data(&["score"]))).unwrap().session_id;
    disconnect(&mut room, "bot", 2);
    let mut req = with_caps("bot", Role::Audience, "d-bot", 3, Some(&session), &data(&["hr"]));
    req.name = "Bot v2".into();
    let c = room.connect(req).unwrap();
    assert_eq!(c.outcome, ConnectOutcome::Resumed);
    assert_eq!(c.session_id, session);
    assert_eq!(role_changes(&c.events, "hr"), [(Role::Audience, true, None)]);
    assert_eq!(who(&room, "bot").name, "Bot v2");
}

#[test]
fn an_unchanged_token_changes_nothing() {
    let mut room = room();
    let session = join(&mut room, "v", Role::Audience, 2).session_id;
    disconnect(&mut room, "v", 2);
    let before = who(&room, "v").caps.clone();
    let c = room.connect(request("v", Role::Audience, "d-v", 3, Some(&session))).unwrap();
    assert!(!changes_role(&c.events));
    assert_eq!(who(&room, "v").caps, before);
}

#[test]
fn a_new_token_role_is_applied() {
    let mut room = room();
    join(&mut room, "v", Role::Audience, 2);
    let c = room.connect(request("v", Role::Cohost, "d-v", 3, None)).unwrap();
    assert_eq!(role_changes(&c.events, "x"), [(Role::Cohost, false, None)]);
    let v = who(&room, "v");
    assert_eq!((v.role, v.token_role), (Role::Cohost, Role::Cohost));
    assert!(v.caps.has(&Capability::PublishVideo));
}

#[test]
fn a_promotion_outlives_a_token_that_still_says_audience() {
    let mut room = room();
    let session = join(&mut room, "v", Role::Audience, 2).session_id;
    room.handle(Command::SetRole { user_id: "host".into(), connection: 1, target: "v".into(), role: Role::Cohost }).unwrap();
    disconnect(&mut room, "v", 2);
    let c = room.connect(request("v", Role::Audience, "d-v", 3, Some(&session))).unwrap();
    assert!(!changes_role(&c.events));
    assert_eq!(who(&room, "v").role, Role::Cohost);
    assert!(who(&room, "v").caps.has(&Capability::PublishVideo));
}

#[test]
fn a_demotion_outlives_a_token_that_still_says_cohost() {
    let mut room = room();
    join(&mut room, "c", Role::Cohost, 2);
    room.handle(Command::SetRole { user_id: "host".into(), connection: 1, target: "c".into(), role: Role::Audience }).unwrap();
    disconnect(&mut room, "c", 2);
    let c = room.connect(request("c", Role::Cohost, "other", 3, None)).unwrap();
    assert_eq!(c.outcome, ConnectOutcome::TookOver);
    assert!(!changes_role(&c.events));
    assert_eq!(who(&room, "c").role, Role::Audience);
    assert!(!who(&room, "c").caps.has(&Capability::PublishVideo));
}

#[test]
fn a_conflicting_join_changes_nothing() {
    let mut room = room();
    room.connect(with_caps("bot", Role::Audience, "d-bot", 2, None, &data(&["score"]))).unwrap();
    let err = room.connect(with_caps("bot", Role::Audience, "other", 3, None, &data(&["hr"]))).unwrap_err();
    assert!(matches!(err, DomainError::AlreadyJoined(_)));
    assert!(who(&room, "bot").caps.has(&Capability::PublishData("score".into())));
}
