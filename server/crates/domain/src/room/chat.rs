//! Chat: posting (idempotent per `client_msg_id`), moderation, history.

use std::collections::{HashMap, HashSet, VecDeque};

use super::{DomainError, Event, Room};
use crate::access::Capability;
use crate::ids::UserId;

/// One chat message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessage {
    /// Server-assigned id.
    pub id: String,
    /// Sender.
    pub from: UserId,
    /// Text (length is checked by the protocol schema).
    pub text: String,
    /// Message being replied to (only kept if it is still in history).
    pub reply_to: Option<String>,
    /// Mentioned participants (only people others can see in the room are kept).
    pub mentions: Vec<UserId>,
    /// Server time (ms).
    pub ts_ms: u64,
    /// Room revision when posted.
    pub rev: u64,
}

/// A chat post request.
#[derive(Debug, Clone)]
pub struct ChatPost {
    /// Sender.
    pub user_id: UserId,
    /// Sender's connection.
    pub connection: u64,
    /// Client idempotency key.
    pub client_msg_id: String,
    /// Id to use if this is a new message.
    pub new_message_id: String,
    /// Text.
    pub text: String,
    /// Reply target.
    pub reply_to: Option<String>,
    /// Mentions.
    pub mentions: Vec<UserId>,
    /// Server time (ms).
    pub now_ms: u64,
}

/// Result of a post: the stored message (original one for a repeat), and
/// events (none for a repeat).
#[derive(Debug, Clone)]
pub struct Posted {
    /// The message.
    pub message: ChatMessage,
    /// Events to broadcast.
    pub events: Vec<Event>,
}

/// In-memory chat log of a room.
#[derive(Debug, Clone, Default)]
pub(crate) struct ChatLog {
    messages: VecDeque<ChatMessage>,
    recent: HashMap<UserId, VecDeque<(String, String)>>,
}

impl ChatLog {
    fn find(&self, id: &str) -> Option<&ChatMessage> {
        self.messages.iter().find(|m| m.id == id)
    }

    fn repeat(&self, user: &UserId, client_msg_id: &str) -> Option<&ChatMessage> {
        let (_, id) = self.recent.get(user)?.iter().find(|(c, _)| c == client_msg_id)?;
        self.find(id)
    }
}

impl Room {
    /// Post a chat message.
    pub fn post_chat(&mut self, post: ChatPost) -> Result<Posted, DomainError> {
        self.check_live(&post.user_id, post.connection)?;
        let who = &self.participants[&post.user_id];
        if !who.caps.has(&Capability::ChatSend) {
            return Err(DomainError::Forbidden(Capability::ChatSend));
        }
        if let Some(original) = self.chat.repeat(&post.user_id, &post.client_msg_id) {
            return Ok(Posted { message: original.clone(), events: vec![] });
        }
        let reply_to = post.reply_to.filter(|id| self.chat.find(id).is_some());
        let mut seen = HashSet::new();
        let mut mentions = post.mentions;
        mentions.retain(|u| self.visible(u).is_ok() && seen.insert(u.clone()));
        let rev = self.next_rev();
        let message = ChatMessage { id: post.new_message_id, from: post.user_id.clone(), text: post.text, reply_to, mentions, ts_ms: post.now_ms, rev };

        let policy = &self.policy.chat;
        if self.chat.messages.len() == policy.keep {
            self.chat.messages.pop_front();
        }
        self.chat.messages.push_back(message.clone());
        let recent = self.chat.recent.entry(post.user_id).or_default();
        if recent.len() == policy.dedupe_per_user {
            recent.pop_front();
        }
        recent.push_back((post.client_msg_id, message.id.clone()));
        Ok(Posted { message: message.clone(), events: vec![Event::ChatPosted { message, rev }] })
    }

    pub(super) fn delete_chat(&mut self, user_id: &UserId, connection: u64, message_id: &str) -> Result<Vec<Event>, DomainError> {
        self.check_moderator(user_id, connection)?;
        let before = self.chat.messages.len();
        self.chat.messages.retain(|m| m.id != message_id);
        if self.chat.messages.len() == before {
            return Err(DomainError::UnknownMessage(message_id.to_owned()));
        }
        let rev = self.next_rev();
        Ok(vec![Event::ChatDeleted { message_id: message_id.to_owned(), by: user_id.clone(), rev }])
    }

    pub(super) fn clear_chat(&mut self, user_id: &UserId, connection: u64) -> Result<Vec<Event>, DomainError> {
        self.check_moderator(user_id, connection)?;
        self.chat.messages.clear();
        let rev = self.next_rev();
        Ok(vec![Event::ChatCleared { by: user_id.clone(), rev }])
    }

    fn check_moderator(&self, user_id: &UserId, connection: u64) -> Result<(), DomainError> {
        self.check_live(user_id, connection)?;
        if self.participants[user_id].caps.has(&Capability::ChatModerate) {
            Ok(())
        } else {
            Err(DomainError::Forbidden(Capability::ChatModerate))
        }
    }

    /// The newest `policy.chat.tail` messages, oldest first (join snapshot).
    pub fn chat_tail(&self) -> Vec<&ChatMessage> {
        let skip = self.chat.messages.len().saturating_sub(self.policy.chat.tail);
        self.chat.messages.iter().skip(skip).collect()
    }

    /// Up to `limit` messages older than `before` (or the newest), oldest
    /// first, and whether older ones exist.
    pub fn chat_history(&self, before: Option<&str>, limit: usize) -> (Vec<&ChatMessage>, bool) {
        let end = match before {
            None => self.chat.messages.len(),
            Some(id) => match self.chat.messages.iter().position(|m| m.id == id) {
                Some(pos) => pos,
                None => return (vec![], false),
            },
        };
        let start = end.saturating_sub(limit);
        (self.chat.messages.range(start..end).collect(), start > 0)
    }
}
