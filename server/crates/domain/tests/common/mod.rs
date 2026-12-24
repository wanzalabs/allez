//! Shared helpers for domain tests.
#![allow(dead_code)]

use allez_domain::*;

pub fn request(user: &str, role: Role, device: &str, connection: u64, resume: Option<&str>) -> ConnectRequest {
    ConnectRequest {
        user_id: user.into(),
        name: user.to_owned(),
        meta: None,
        role,
        caps: Capabilities::for_role(role),
        token_caps: None,
        device_id: device.to_owned(),
        new_session_id: format!("ses-{user}-{connection}"),
        resume_session_id: resume.map(str::to_owned),
        connection,
        now_ms: 1,
    }
}

/// Join a new participant on connection `connection`, device `d-<user>`.
pub fn join(room: &mut Room, user: &str, role: Role, connection: u64) -> Connected {
    room.connect(request(user, role, &format!("d-{user}"), connection, None)).unwrap()
}

pub fn camera(owner: &str, id: &str) -> Track {
    Track { id: id.into(), owner: owner.into(), kind: MediaKind::Video, source: TrackSource::Camera, paused: false, orientation: Some(Orientation::Portrait), layers: vec![] }
}

pub fn publish(room: &mut Room, owner: &str, id: &str, connection: u64) -> Result<Vec<Event>, DomainError> {
    room.handle(Command::Publish { track: camera(owner, id), connection })
}

pub fn who<'a>(room: &'a Room, user: &str) -> &'a Participant {
    &room.participants[&UserId::from(user)]
}
