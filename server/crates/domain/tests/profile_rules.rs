//! Changing your own name and metadata (`self:update`), and what a rejoin's
//! token does to them.

mod common;

use common::{request, who};
use allez_domain::*;

fn guest(connection: u64, name: &str, meta: Option<&str>, caps: &[Capability]) -> ConnectRequest {
    let mut req = request("ann", Role::Audience, "d", connection, None);
    req.name = name.into();
    req.meta = meta.map(Into::into);
    req.caps = Capabilities::granted(Role::Audience, Some(caps));
    req.token_caps = Some(caps.to_vec());
    req
}

fn room() -> Room {
    let mut room = Room::new("r".into(), Policy::default());
    room.connect(guest(1, "Guest", None, &[Capability::SelfUpdate])).unwrap();
    room
}

fn update(room: &mut Room, connection: u64, name: Option<&str>, meta: Option<&str>) -> Result<Vec<Event>, DomainError> {
    room.handle(Command::UpdateSelf { user_id: "ann".into(), connection, name: name.map(Into::into), meta: meta.map(Into::into) })
}

/// The one update among `events`, as (name, meta).
fn updated(events: &[Event]) -> Option<(Option<&str>, Option<&str>)> {
    events.iter().find_map(|e| match e {
        Event::ParticipantUpdated { name, meta, .. } => Some((name.as_deref(), meta.as_deref())),
        _ => None,
    })
}

#[test]
fn no_role_may_unless_the_token_says_so() {
    for role in [Role::Host, Role::Cohost, Role::Audience, Role::Hidden] {
        assert!(!Capabilities::for_role(role).has(&Capability::SelfUpdate), "{role:?}");
    }
    let mut room = Room::new("r".into(), Policy::default());
    room.connect(guest(1, "Guest", None, &[Capability::Subscribe])).unwrap();
    assert_eq!(update(&mut room, 1, Some("The host"), None), Err(DomainError::Forbidden(Capability::SelfUpdate)));
    assert_eq!(who(&room, "ann").name, "Guest");
}

#[test]
fn only_what_changed_is_news() {
    let mut room = room();
    assert_eq!(updated(&update(&mut room, 1, Some("  Sara "), Some("{}")).unwrap()), Some((Some("Sara"), Some("{}"))));
    assert_eq!(updated(&update(&mut room, 1, Some("Sara"), Some(r#"{"a":1}"#)).unwrap()), Some((None, Some(r#"{"a":1}"#))));
    let rev = room.rev;
    assert_eq!(update(&mut room, 1, Some("Sara"), None), Ok(vec![]));
    assert_eq!(room.rev, rev);
}

#[test]
fn limits() {
    let mut room = room();
    for name in ["", "  ", &"é".repeat(101)] {
        assert_eq!(update(&mut room, 1, Some(name), None), Err(DomainError::InvalidName));
    }
    assert_eq!(update(&mut room, 1, Some("Sara"), Some(&"x".repeat(MAX_META_BYTES + 1))), Err(DomainError::MetaTooLarge));
    assert_eq!(who(&room, "ann").name, "Guest", "refused as a whole");
    assert!(update(&mut room, 1, Some(&"é".repeat(100)), None).is_ok());
    assert_eq!(update(&mut room, 9, Some("Sara"), None), Err(DomainError::StaleConnection));
}

#[test]
fn a_reconnect_keeps_the_new_name_until_the_token_has_another() {
    let mut room = room();
    let caps = [Capability::SelfUpdate];
    update(&mut room, 1, Some("Sara"), Some(r#"{"a":1}"#)).unwrap();

    let same = room.connect(guest(2, "Guest", None, &caps)).unwrap();
    assert_eq!(updated(&same.events), None);
    assert_eq!((who(&room, "ann").name.as_str(), who(&room, "ann").meta.as_deref()), ("Sara", Some(r#"{"a":1}"#)));

    let renamed = room.connect(guest(3, "Sara K.", None, &caps)).unwrap();
    assert_eq!(updated(&renamed.events), Some((Some("Sara K."), None)), "the others hear of it");

    room.connect(guest(4, "Sara K.", Some(r#"{"b":2}"#), &caps)).unwrap();
    let cleared = room.connect(guest(5, "Sara K.", None, &caps)).unwrap();
    assert_eq!(updated(&cleared.events), Some((None, Some("{}"))));
}
