//! Engine errors and their single mapping to protocol error codes.

use allez_auth::AuthError;
use allez_domain::DomainError;
use allez_media::MediaError;
use allez_protocol::ErrorCode;

use crate::limits::Limit;

/// Anything a request can fail with.
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    /// A room rule was broken.
    #[error(transparent)]
    Domain(#[from] DomainError),
    /// The media layer refused or failed.
    #[error(transparent)]
    Media(#[from] MediaError),
    /// The token was rejected.
    #[error(transparent)]
    Auth(#[from] AuthError),
    /// Malformed or out-of-order request.
    #[error("{0}")]
    BadRequest(String),
    /// Request needs a joined session.
    #[error("join a room first")]
    NotJoined,
    /// The message type exists in the protocol but this server does not implement it yet.
    #[error("{0} is not implemented yet")]
    NotImplemented(String),
    /// A frame of another protocol version.
    #[error("only protocol v0 is supported")]
    UnsupportedVersion,
    /// Not allowed (token for another user/room, …).
    #[error("{0}")]
    Forbidden(String),
    /// Over the per-type rate limit.
    #[error("rate limited; retry in {retry_after_ms} ms")]
    RateLimited {
        /// When to retry.
        retry_after_ms: u64,
    },
    /// The room actor is gone (room closed).
    #[error("room closed")]
    RoomClosed,
    /// No such consumer, transport, … on this connection.
    #[error("{0}")]
    NotFound(String),
    /// It already exists (a room created twice).
    #[error("{0}")]
    Conflict(String),
    /// The project's quota is used up.
    #[error("{}", quota_message(*.limit, *.most))]
    QuotaExceeded {
        /// Which limit.
        limit: Limit,
        /// How many it allows.
        most: usize,
    },
    /// The project has nowhere to keep a recording.
    #[error("{0}")]
    NoStorage(String),
}

fn quota_message(limit: Limit, most: usize) -> String {
    let what = match limit {
        Limit::Participants => "people connected at once",
        Limit::Rooms => "live rooms at once",
        Limit::Egress => "recordings and streams at once",
    };
    format!("this account's limit is reached ({what}: {most})")
}

impl EngineError {
    /// Machine-readable reason for some errors (sent as `error.reason`).
    pub fn reason(&self) -> Option<&'static str> {
        match self {
            Self::Domain(DomainError::Banned) => Some("banned"),
            Self::Domain(DomainError::MutedByModerator) => Some("muted_by_moderator"),
            Self::Domain(DomainError::CohostLimit) => Some("cohost_limit"),
            Self::NoStorage(_) => Some("no_storage"),
            Self::QuotaExceeded { limit, .. } => Some(limit.name()),
            _ => None,
        }
    }

    /// The protocol error code for this error.
    pub fn code(&self) -> ErrorCode {
        match self {
            Self::Domain(e) => match e {
                DomainError::AlreadyJoined(_)
                | DomainError::PublisherLimit
                | DomainError::StaleConnection
                | DomainError::StateConflict { .. }
                | DomainError::InviteClosed
                | DomainError::CohostLimit => ErrorCode::Conflict,
                DomainError::StateTooLarge | DomainError::MetaTooLarge => ErrorCode::TooLarge,
                DomainError::NotInRoom(_) => ErrorCode::Unauthorized,
                DomainError::RoomEnded => ErrorCode::RoomClosed,
                DomainError::RoomFull => ErrorCode::RoomFull,
                DomainError::InvalidLayers(_) | DomainError::InvalidName => ErrorCode::BadRequest,
                DomainError::Forbidden(_)
                | DomainError::NotOwner(_)
                | DomainError::CohostModeForbids
                | DomainError::InvalidRoleChange
                | DomainError::InvalidTarget
                | DomainError::Banned
                | DomainError::MutedByModerator => ErrorCode::Forbidden,
                DomainError::UnknownTrack(_) | DomainError::UnknownStateKey(_) | DomainError::UnknownMessage(_) | DomainError::UnknownInvite(_) => ErrorCode::NotFound,
            },
            Self::Media(e) => match e {
                MediaError::Invalid { .. } | MediaError::CannotConsume => ErrorCode::BadRequest,
                MediaError::NotFound(_) => ErrorCode::NotFound,
                MediaError::Engine(_) => ErrorCode::Internal,
            },
            Self::Auth(_) | Self::NotJoined => ErrorCode::Unauthorized,
            Self::BadRequest(_) | Self::NotImplemented(_) => ErrorCode::BadRequest,
            Self::UnsupportedVersion => ErrorCode::UnsupportedVersion,
            Self::Forbidden(_) => ErrorCode::Forbidden,
            Self::RateLimited { .. } => ErrorCode::RateLimited,
            Self::RoomClosed => ErrorCode::RoomClosed,
            Self::NotFound(_) => ErrorCode::NotFound,
            Self::Conflict(_) | Self::NoStorage(_) => ErrorCode::Conflict,
            Self::QuotaExceeded { .. } => ErrorCode::QuotaExceeded,
        }
    }
}
