//! Roles and capabilities.

use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

/// A participant's role. Only the server changes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    /// Runs the room: publishes, moderates, invites, ends.
    Host,
    /// Promoted audience member who publishes media.
    Cohost,
    /// Watches; may publish declared data and chat.
    Audience,
    /// Invisible observer (recorders, bots): nobody else in the room can
    /// tell it's there.
    Hidden,
}

impl Role {
    /// Whether others in the room may know about them.
    pub fn is_visible(self) -> bool {
        self != Self::Hidden
    }
}

/// One permission. Parsed from and printed as the wire strings.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Capability {
    /// Receive media and data.
    Subscribe,
    /// Publish camera/custom video.
    PublishVideo,
    /// Publish microphone/custom audio.
    PublishAudio,
    /// Publish a screen share.
    PublishScreen,
    /// Publish samples on a declared data topic.
    PublishData(String),
    /// Send chat messages.
    ChatSend,
    /// Delete/clear chat.
    ChatModerate,
    /// Kick, mute, change roles.
    Moderate,
    /// Answer and send co-host invitations.
    Invite,
    /// Write one room-state key.
    StateWrite(String),
    /// Change your own name and metadata.
    SelfUpdate,
    /// End the room for everyone.
    RoomEnd,
    /// Create rooms (server-to-server tokens).
    RoomCreate,
    /// Start/stop recording and egress.
    RoomRecord,
}

/// Error parsing a capability string.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown capability {0:?}")]
pub struct UnknownCapability(pub String);

impl FromStr for Capability {
    type Err = UnknownCapability;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s {
            "subscribe" => Self::Subscribe,
            "publish:video" => Self::PublishVideo,
            "publish:audio" => Self::PublishAudio,
            "publish:screen" => Self::PublishScreen,
            "chat:send" => Self::ChatSend,
            "chat:moderate" => Self::ChatModerate,
            "moderate" => Self::Moderate,
            "invite" => Self::Invite,
            "self:update" => Self::SelfUpdate,
            "room:end" => Self::RoomEnd,
            "room:create" => Self::RoomCreate,
            "room:record" => Self::RoomRecord,
            other => {
                if let Some(topic) = other.strip_prefix("publish:data:") {
                    Self::PublishData(topic.to_owned())
                } else if let Some(key) = other.strip_prefix("state:write:") {
                    Self::StateWrite(key.to_owned())
                } else {
                    return Err(UnknownCapability(other.to_owned()));
                }
            }
        })
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Subscribe => f.write_str("subscribe"),
            Self::PublishVideo => f.write_str("publish:video"),
            Self::PublishAudio => f.write_str("publish:audio"),
            Self::PublishScreen => f.write_str("publish:screen"),
            Self::PublishData(topic) => write!(f, "publish:data:{topic}"),
            Self::ChatSend => f.write_str("chat:send"),
            Self::ChatModerate => f.write_str("chat:moderate"),
            Self::Moderate => f.write_str("moderate"),
            Self::Invite => f.write_str("invite"),
            Self::StateWrite(key) => write!(f, "state:write:{key}"),
            Self::SelfUpdate => f.write_str("self:update"),
            Self::RoomEnd => f.write_str("room:end"),
            Self::RoomCreate => f.write_str("room:create"),
            Self::RoomRecord => f.write_str("room:record"),
        }
    }
}

/// The set of capabilities a participant holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Capabilities(BTreeSet<Capability>);

impl Capabilities {
    /// What a role may do by default.
    pub fn for_role(role: Role) -> Self {
        use Capability as C;
        let caps: &[C] = match role {
            Role::Host => &[C::Subscribe, C::PublishVideo, C::PublishAudio, C::PublishScreen, C::ChatSend, C::ChatModerate, C::Moderate, C::Invite, C::RoomEnd, C::RoomRecord],
            Role::Cohost => &[C::Subscribe, C::PublishVideo, C::PublishAudio, C::PublishScreen, C::ChatSend],
            Role::Audience => &[C::Subscribe, C::ChatSend],
            Role::Hidden => &[C::Subscribe],
        };
        Self(caps.iter().cloned().collect())
    }

    /// Role defaults, narrowed by the token's `caps` when present (caps
    /// can only narrow, never widen). Data, state and `self:update` caps are
    /// allowed through as declared by the token, except for a hidden person: what they'd
    /// send would give them away.
    pub fn granted(role: Role, token_caps: Option<&[Capability]>) -> Self {
        let defaults = Self::for_role(role);
        let Some(requested) = token_caps else { return defaults };
        Self(
            requested
                .iter()
                .filter(|c| (role.is_visible() && matches!(c, Capability::PublishData(_) | Capability::StateWrite(_) | Capability::SelfUpdate)) || defaults.has(c))
                .cloned()
                .collect(),
        )
    }

    /// Whether the set contains `cap`.
    pub fn has(&self, cap: &Capability) -> bool {
        self.0.contains(cap)
    }

    /// Iterate in a stable order.
    pub fn iter(&self) -> impl Iterator<Item = &Capability> {
        self.0.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capability_strings_round_trip() {
        for s in ["subscribe", "publish:video", "publish:data:hr", "state:write:agenda", "self:update", "room:end"] {
            assert_eq!(s.parse::<Capability>().unwrap().to_string(), s);
        }
        assert!("publish:everything".parse::<Capability>().is_err());
    }

    #[test]
    fn token_caps_only_narrow() {
        let caps = Capabilities::granted(Role::Audience, Some(&[Capability::Subscribe, Capability::PublishVideo, Capability::PublishData("hr".into())]));
        assert!(caps.has(&Capability::Subscribe));
        assert!(!caps.has(&Capability::PublishVideo), "audience cannot widen to video");
        assert!(caps.has(&Capability::PublishData("hr".into())));
        assert!(!caps.has(&Capability::ChatSend), "narrowed away");
    }

    #[test]
    fn a_hidden_person_only_receives() {
        let caps = Capabilities::granted(Role::Hidden, Some(&[Capability::Subscribe, Capability::PublishData("hr".into()), Capability::StateWrite("agenda".into()), Capability::SelfUpdate]));
        assert_eq!(caps.iter().collect::<Vec<_>>(), [&Capability::Subscribe]);
    }
}
