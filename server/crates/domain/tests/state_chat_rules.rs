//! Shared state (CAS, writers, limits) and chat (idempotency, moderation,
//! history) rules.

mod common;

use common::join;
use allez_domain::*;

fn room() -> Room {
    let mut room = Room::new("r".into(), Policy::default());
    join(&mut room, "host", Role::Host, 1);
    join(&mut room, "viewer", Role::Audience, 2);
    room
}

fn set(room: &mut Room, user: &str, connection: u64, key: &str, value: &str, if_rev: Option<u64>) -> Result<Vec<Event>, DomainError> {
    room.handle(Command::SetState { user_id: user.into(), connection, key: key.into(), value: value.into(), if_rev })
}

fn post(room: &mut Room, user: &str, connection: u64, client_id: &str, text: &str) -> Result<Posted, DomainError> {
    room.post_chat(ChatPost {
        user_id: user.into(),
        connection,
        client_msg_id: client_id.into(),
        new_message_id: format!("m-{client_id}"),
        text: text.into(),
        reply_to: None,
        mentions: vec![],
        now_ms: 1,
    })
}

#[test]
fn state_create_update_and_cas_conflicts() {
    let mut room = room();
    let events = set(&mut room, "host", 1, "agenda", r#"{"step":1}"#, None).unwrap();
    let Event::StateChanged { rev, .. } = &events[0] else { panic!() };
    let rev = *rev;
    assert_eq!(room.state["agenda"].rev, rev);

    // Updating without the current rev is a conflict (not a bad request), so clients can retry.
    assert_eq!(set(&mut room, "host", 1, "agenda", "2", None).unwrap_err(), DomainError::StateConflict { current: Some(rev) });
    assert_eq!(set(&mut room, "host", 1, "agenda", "2", Some(rev + 7)).unwrap_err(), DomainError::StateConflict { current: Some(rev) });
    set(&mut room, "host", 1, "agenda", "2", Some(rev)).unwrap();
    assert!(room.state["agenda"].rev > rev, "key revision only goes up");
}

#[test]
fn state_writers_and_capabilities() {
    let mut room = room();
    assert_eq!(set(&mut room, "viewer", 2, "agenda", "1", None).unwrap_err(), DomainError::Forbidden(Capability::StateWrite("agenda".into())));
    let caps = Capabilities::granted(Role::Audience, Some(&[Capability::Subscribe, Capability::StateWrite("poll".into())]));
    let mut req = common::request("voter", Role::Audience, "d-voter", 3, None);
    req.caps = caps;
    room.connect(req).unwrap();
    set(&mut room, "voter", 3, "poll", "1", None).expect("granted state:write:poll");
    assert!(set(&mut room, "voter", 3, "agenda", "1", None).is_err(), "only that key");
}

#[test]
fn state_limits_and_delete() {
    let mut room = room();
    let big = "x".repeat(8 * 1024 + 1);
    assert_eq!(set(&mut room, "host", 1, "k", &big, None).unwrap_err(), DomainError::StateTooLarge);
    for i in 0..32 {
        set(&mut room, "host", 1, &format!("k{i}"), "1", None).unwrap();
    }
    assert_eq!(set(&mut room, "host", 1, "one_more", "1", None).unwrap_err(), DomainError::StateTooLarge, "key count");

    let rev = room.state["k0"].rev;
    assert_eq!(room.handle(Command::DeleteState { user_id: "host".into(), connection: 1, key: "k0".into(), if_rev: Some(rev + 1) }).unwrap_err(), DomainError::StateConflict { current: Some(rev) });
    let events = room.handle(Command::DeleteState { user_id: "host".into(), connection: 1, key: "k0".into(), if_rev: None }).unwrap();
    assert!(matches!(&events[0], Event::StateChanged { value: None, .. }));
    assert_eq!(room.handle(Command::DeleteState { user_id: "host".into(), connection: 1, key: "k0".into(), if_rev: None }).unwrap_err(), DomainError::UnknownStateKey("k0".into()));
}

#[test]
fn state_from_stale_or_reconnecting_connection_is_refused() {
    let mut room = room();
    assert_eq!(set(&mut room, "host", 99, "agenda", "1", None).unwrap_err(), DomainError::StaleConnection);
    room.handle(Command::Disconnect { user_id: "host".into(), connection: 1 }).unwrap();
    assert_eq!(set(&mut room, "host", 1, "agenda", "1", None).unwrap_err(), DomainError::StaleConnection);
}

#[test]
fn chat_is_idempotent_per_client_id() {
    let mut room = room();
    let first = post(&mut room, "viewer", 2, "c1", "hello").unwrap();
    assert_eq!(first.events.len(), 1);
    let again = post(&mut room, "viewer", 2, "c1", "hello").unwrap();
    assert_eq!(again.message.id, first.message.id, "repeat returns the original");
    assert_eq!(again.events, vec![], "and broadcasts nothing");
    assert_eq!(room.chat_tail().len(), 1);
}

#[test]
fn chat_filters_reply_and_mentions_and_needs_live_connection() {
    let mut room = room();
    let original = post(&mut room, "host", 1, "a", "first").unwrap().message;
    let reply = room
        .post_chat(ChatPost {
            user_id: "viewer".into(),
            connection: 2,
            client_msg_id: "b".into(),
            new_message_id: "m-b".into(),
            text: "re".into(),
            reply_to: Some(original.id.clone()),
            mentions: vec!["host".into(), "ghost".into(), "host".into()],
            now_ms: 2,
        })
        .unwrap()
        .message;
    assert_eq!(reply.reply_to.as_deref(), Some(original.id.as_str()));
    assert_eq!(reply.mentions, vec![UserId::from("host")], "unknown and duplicate mentions dropped");
    assert_eq!(post(&mut room, "viewer", 99, "c", "x").unwrap_err(), DomainError::StaleConnection);
}

#[test]
fn chat_moderation_and_history() {
    let mut room = room();
    for i in 0..5 {
        post(&mut room, "viewer", 2, &format!("c{i}"), &format!("msg {i}")).unwrap();
    }
    let forbidden = room.handle(Command::DeleteChat { user_id: "viewer".into(), connection: 2, message_id: "m-c0".into() });
    assert_eq!(forbidden.unwrap_err(), DomainError::Forbidden(Capability::ChatModerate));
    room.handle(Command::DeleteChat { user_id: "host".into(), connection: 1, message_id: "m-c0".into() }).unwrap();

    let (page, more) = room.chat_history(None, 2);
    assert_eq!(page.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["m-c3", "m-c4"]);
    assert!(more);
    let (older, more) = room.chat_history(Some("m-c3"), 10);
    assert_eq!(older.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["m-c1", "m-c2"]);
    assert!(!more);

    let events = room.handle(Command::ClearChat { user_id: "host".into(), connection: 1 }).unwrap();
    assert!(matches!(events[0], Event::ChatCleared { .. }));
    assert_eq!(room.chat_tail().len(), 0);
}
