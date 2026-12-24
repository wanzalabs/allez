//! Shared state and chat requests of a session.

use allez_auth::TokenVerifier;
use allez_domain as dom;
use allez_media::MediaEngine;
use allez_protocol as wire;
use serde_json::Value;

use super::Session;
use crate::error::EngineError;
use crate::room_actor::RoomCommand;
use crate::wire as w;

type Result<T> = std::result::Result<T, EngineError>;

fn ms(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

fn rev(v: Option<i64>) -> Option<u64> {
    v.and_then(|r| u64::try_from(r).ok())
}

impl<E: MediaEngine, V: TokenVerifier> Session<E, V> {
    pub(super) async fn set_state(&mut self, req: wire::StateSetRequest) -> Result<Value> {
        if req.value.is_null() {
            return Err(EngineError::BadRequest("use state.delete to remove a key".into()));
        }
        let value = serde_json::to_string(&req.value).map_err(|e| EngineError::BadRequest(e.to_string()))?;
        let (user_id, connection) = self.identity()?;
        let command = dom::Command::SetState { user_id, connection, key: req.key, value, if_rev: rev(req.if_rev) };
        let room_rev = self.member()?.room.ask(|reply| RoomCommand::Apply { command, reply }).await?;
        Ok(w::json(&wire::StateWriteResult { rev: ms(room_rev) }))
    }

    pub(super) async fn update_self(&mut self, req: wire::ParticipantUpdateRequest) -> Result<Value> {
        let (user_id, connection) = self.identity()?;
        let meta = req.meta.map(|m| Value::Object(m).to_string());
        let command = dom::Command::UpdateSelf { user_id, connection, name: req.name, meta };
        self.member()?.room.ask(|reply| RoomCommand::Apply { command, reply }).await?;
        Ok(w::json(&wire::Empty {}))
    }

    pub(super) async fn delete_state(&mut self, req: wire::StateDeleteRequest) -> Result<Value> {
        let (user_id, connection) = self.identity()?;
        let command = dom::Command::DeleteState { user_id, connection, key: req.key, if_rev: rev(req.if_rev) };
        let room_rev = self.member()?.room.ask(|reply| RoomCommand::Apply { command, reply }).await?;
        Ok(w::json(&wire::StateWriteResult { rev: ms(room_rev) }))
    }

    pub(super) async fn send_chat(&mut self, req: wire::ChatSendRequest) -> Result<Value> {
        let (user_id, connection) = self.identity()?;
        let post = dom::ChatPost {
            user_id,
            connection,
            client_msg_id: req.client_msg_id,
            new_message_id: uuid::Uuid::new_v4().simple().to_string(),
            text: req.text,
            reply_to: req.reply_to,
            mentions: req.mentions.unwrap_or_default().into_iter().map(dom::UserId::from).collect(),
            now_ms: w::now_ms(),
        };
        let message = self.member()?.room.ask(|reply| RoomCommand::PostChat { post, reply }).await?;
        Ok(w::json(&wire::ChatSendResult { message_id: message.id, ts: ms(message.ts_ms) }))
    }

    pub(super) async fn delete_chat(&mut self, message_id: String) -> Result<Value> {
        let (user_id, connection) = self.identity()?;
        let command = dom::Command::DeleteChat { user_id, connection, message_id };
        self.member()?.room.ask(|reply| RoomCommand::Apply { command, reply }).await?;
        Ok(w::json(&wire::Empty {}))
    }

    pub(super) async fn clear_chat(&mut self) -> Result<Value> {
        let (user_id, connection) = self.identity()?;
        let command = dom::Command::ClearChat { user_id, connection };
        self.member()?.room.ask(|reply| RoomCommand::Apply { command, reply }).await?;
        Ok(w::json(&wire::Empty {}))
    }

    pub(super) async fn chat_history(&mut self, req: wire::ChatHistoryRequest) -> Result<Value> {
        let limit = req.limit.and_then(|l| usize::try_from(l).ok()).unwrap_or(50).min(100);
        let (messages, has_more) = self.member()?.room.ask(|reply| RoomCommand::ChatHistory { before: req.before, limit, reply }).await?;
        Ok(w::json(&wire::ChatHistoryResult { messages, has_more }))
    }

    pub(super) fn identity(&self) -> Result<(dom::UserId, u64)> {
        Ok((self.member()?.user_id.clone(), self.connection))
    }
}
