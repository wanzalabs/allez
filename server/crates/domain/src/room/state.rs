//! Shared room state: typed keys with per-key revisions and compare-and-set.
//! Values are raw JSON text; the engine checks they are valid JSON.

use super::{DomainError, Event, Room};
use crate::access::Capability;
use crate::ids::UserId;

/// One stored value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateEntry {
    /// Raw JSON text.
    pub value: String,
    /// Room revision of the last write (only increases).
    pub rev: u64,
    /// Who wrote it; `None`: the server (Server API).
    pub by: Option<UserId>,
}

impl Room {
    fn may_write(&self, user_id: &UserId, key: &str) -> Result<(), DomainError> {
        let who = self.participants.get(user_id).ok_or_else(|| DomainError::NotInRoom(user_id.clone()))?;
        if self.policy.state.writers.contains(&who.role) || who.caps.has(&Capability::StateWrite(key.to_owned())) {
            Ok(())
        } else {
            Err(DomainError::Forbidden(Capability::StateWrite(key.to_owned())))
        }
    }

    /// Compare-and-set check: creating needs no rev (or 0); updating needs the current rev.
    fn check_rev(&self, key: &str, if_rev: Option<u64>) -> Result<(), DomainError> {
        let current = self.state.get(key).map(|e| e.rev);
        match (current, if_rev) {
            (None, None | Some(0)) => Ok(()),
            (Some(cur), Some(rev)) if cur == rev => Ok(()),
            _ => Err(DomainError::StateConflict { current }),
        }
    }

    fn total_state_bytes(&self) -> usize {
        self.state.values().map(|e| e.value.len()).sum()
    }

    pub(super) fn set_state(&mut self, user_id: &UserId, connection: u64, key: String, value: String, if_rev: Option<u64>) -> Result<Vec<Event>, DomainError> {
        self.check_live(user_id, connection)?;
        self.may_write(user_id, &key)?;
        self.check_rev(&key, if_rev)?;
        let limits = &self.policy.state;
        if value.len() > limits.max_value_bytes {
            return Err(DomainError::StateTooLarge);
        }
        let replaced = self.state.get(&key).map_or(0, |e| e.value.len());
        if !self.state.contains_key(&key) && self.state.len() >= limits.max_keys {
            return Err(DomainError::StateTooLarge);
        }
        if self.total_state_bytes() - replaced + value.len() > limits.max_total_bytes {
            return Err(DomainError::StateTooLarge);
        }
        let rev = self.next_rev();
        self.state.insert(key.clone(), StateEntry { value: value.clone(), rev, by: Some(user_id.clone()) });
        Ok(vec![Event::StateChanged { key, value: Some(value), by: Some(user_id.clone()), rev }])
    }

    pub(super) fn delete_state(&mut self, user_id: &UserId, connection: u64, key: &str, if_rev: Option<u64>) -> Result<Vec<Event>, DomainError> {
        self.check_live(user_id, connection)?;
        self.may_write(user_id, key)?;
        let Some(entry) = self.state.get(key) else {
            return Err(DomainError::UnknownStateKey(key.to_owned()));
        };
        if if_rev.is_some_and(|rev| rev != entry.rev) {
            return Err(DomainError::StateConflict { current: Some(entry.rev) });
        }
        self.state.remove(key);
        let rev = self.next_rev();
        Ok(vec![Event::StateChanged { key: key.to_owned(), value: None, by: Some(user_id.clone()), rev }])
    }

    /// The server's patch: checked against the limits as a whole, then
    /// applied key by key (a revision each), or not at all.
    pub(super) fn server_patch_state(&mut self, set: Vec<(String, String)>, delete: &[String]) -> Result<Vec<Event>, DomainError> {
        let limits = &self.policy.state;
        let mut after: std::collections::HashMap<&str, usize> = self.state.iter().map(|(k, e)| (k.as_str(), e.value.len())).collect();
        for key in delete {
            after.remove(key.as_str());
        }
        for (key, value) in &set {
            if value.len() > limits.max_value_bytes {
                return Err(DomainError::StateTooLarge);
            }
            after.insert(key.as_str(), value.len());
        }
        if after.len() > limits.max_keys || after.values().sum::<usize>() > limits.max_total_bytes {
            return Err(DomainError::StateTooLarge);
        }
        let mut events = Vec::new();
        for key in delete {
            if self.state.remove(key).is_some() {
                events.push(Event::StateChanged { key: key.clone(), value: None, by: None, rev: self.next_rev() });
            }
        }
        for (key, value) in set {
            let rev = self.next_rev();
            self.state.insert(key.clone(), StateEntry { value: value.clone(), rev, by: None });
            events.push(Event::StateChanged { key, value: Some(value), by: None, rev });
        }
        Ok(events)
    }
}
