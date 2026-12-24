//! What people show of themselves: name and app metadata. Both come from
//! the token; someone whose token grants `self:update` may change them.

use super::{DomainError, Event, Room};
use crate::access::Capability;
use crate::ids::UserId;

/// The longest display name someone may give themself (characters).
pub const MAX_NAME_CHARS: usize = 100;
/// The most metadata, as JSON text (bytes).
pub const MAX_META_BYTES: usize = 2048;

/// A name and metadata, as a token gives them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    /// Display name.
    pub name: String,
    /// A JSON object, as text.
    pub meta: Option<String>,
}

impl Room {
    /// Change your own name, metadata (replaced as a whole) or both.
    pub(super) fn update_self(&mut self, user_id: &UserId, connection: u64, name: Option<String>, meta: Option<String>) -> Result<Vec<Event>, DomainError> {
        self.check_live(user_id, connection)?;
        if !self.participants[user_id].caps.has(&Capability::SelfUpdate) {
            return Err(DomainError::Forbidden(Capability::SelfUpdate));
        }
        let name = name.map(|n| n.trim().to_owned());
        if name.as_ref().is_some_and(|n| n.is_empty() || n.chars().count() > MAX_NAME_CHARS) {
            return Err(DomainError::InvalidName);
        }
        if meta.as_ref().is_some_and(|m| m.len() > MAX_META_BYTES) {
            return Err(DomainError::MetaTooLarge);
        }
        Ok(self.show_as(user_id, name, meta))
    }

    /// A rejoin's token. Like the role, what it says counts only
    /// where it differs from the last one: a name someone gave themself
    /// outlives a fresh token that still carries the old one.
    pub(super) fn reprofile(&mut self, user_id: &UserId, token: Profile) -> Vec<Event> {
        let who = self.participants.get_mut(user_id).expect("caller checked");
        let last = std::mem::replace(&mut who.token_profile, token.clone());
        let name = (last.name != token.name).then_some(token.name);
        let meta = (last.meta != token.meta).then(|| token.meta.unwrap_or_else(|| "{}".into()));
        self.show_as(user_id, name, meta)
    }

    fn show_as(&mut self, user_id: &UserId, name: Option<String>, meta: Option<String>) -> Vec<Event> {
        let who = self.participants.get_mut(user_id).expect("caller checked");
        let name = name.filter(|n| *n != who.name);
        let meta = meta.filter(|m| who.meta.as_ref() != Some(m));
        if name.is_none() && meta.is_none() {
            return vec![];
        }
        if let Some(name) = &name {
            who.name.clone_from(name);
        }
        if meta.is_some() {
            who.meta.clone_from(&meta);
        }
        vec![Event::ParticipantUpdated { user_id: user_id.clone(), name, meta, rev: self.next_rev() }]
    }
}
