//! Strongly typed identifiers.

use std::fmt;

macro_rules! string_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(String);

        impl $name {
            /// Wrap an existing identifier.
            pub fn new(value: impl Into<String>) -> Self {
                Self(value.into())
            }

            /// The identifier as a string slice.
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl From<&str> for $name {
            fn from(value: &str) -> Self {
                Self(value.to_owned())
            }
        }

        impl From<String> for $name {
            fn from(value: String) -> Self {
                Self(value)
            }
        }
    };
}

string_id!(
    /// A project: what keys, rooms, webhooks and usage belong to.
    ProjectId
);

impl ProjectId {
    /// The project of a single-secret server (and of tokens without `kid`).
    pub const DEFAULT: &'static str = "default";

    /// The default project.
    #[must_use]
    pub fn default_project() -> Self {
        Self::new(Self::DEFAULT)
    }
}

string_id!(
    /// A room, as named by the customer (unique within its project).
    RoomId
);
string_id!(
    /// A user, as named by the customer's token (`sub`).
    UserId
);
string_id!(
    /// A published media track (the SFU's producer id).
    TrackId
);
