//! Allez domain: the rules of a room, with no I/O.
//!
//! Callers (the engine) admit connections with [`Room::connect`], translate
//! protocol messages into [`Command`]s, apply them with [`Room::handle`], and
//! translate the resulting [`Event`]s back.
#![deny(missing_docs)]

mod access;
mod data;
mod ids;
mod policy;
mod room;
mod types;

pub use access::{Capabilities, Capability, Role, UnknownCapability};
pub use ids::{ProjectId, RoomId, TrackId, UserId};
pub use data::{Aggregate, DataPolicy, DataTopic, Delivery, Fanout, FieldRule, FieldType, PayloadSchema};
pub use policy::{ChatPolicy, CohostMode, CohostPolicy, Policy, Recorded, RecordingPolicy, StatePolicy};
pub use room::{ChatMessage, ChatPost, Command, ConnectOutcome, ConnectRequest, Connected, DomainError, Event, Invite, InviteCreate, InviteKind, InviteStatus, Posted, Profile, Room, StateEntry, MAX_META_BYTES};
pub use types::{Layer, LeaveReason, Limits, MediaKind, Mute, Orientation, Participant, Track, TrackSource, UnpublishReason, MAX_LAYERS};

/// The participant index of the server itself: data samples published over
/// the Server API carry it as their owner. No participant is given it.
pub const SERVER_IDX: u16 = u16::MAX;
