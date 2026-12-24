//! Co-host invitations and role changes of a session.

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

fn role(r: wire::Role) -> dom::Role {
    match r {
        wire::Role::Host => dom::Role::Host,
        wire::Role::Cohost => dom::Role::Cohost,
        wire::Role::Audience => dom::Role::Audience,
        wire::Role::Hidden => dom::Role::Hidden,
    }
}

impl<E: MediaEngine, V: TokenVerifier> Session<E, V> {
    pub(super) async fn create_invite(&mut self, req: wire::InviteCreateRequest) -> Result<Value> {
        let m = self.member()?;
        let request = dom::InviteCreate {
            user_id: m.user_id.clone(),
            connection: self.connection,
            kind: match req.kind {
                wire::InviteKind::CohostRequest => dom::InviteKind::CohostRequest,
                wire::InviteKind::CohostInvite => dom::InviteKind::CohostInvite,
            },
            to: req.to.map(dom::UserId::from),
            message: req.message,
            new_id: uuid::Uuid::new_v4().simple().to_string(),
            now_ms: w::now_ms(),
        };
        let invite = m.room.ask(|reply| RoomCommand::CreateInvite { request, reply }).await?;
        Ok(w::json(&wire::InviteResult { invite: w::invite(&invite, wire::InviteStatus::Pending) }))
    }

    pub(super) async fn respond_invite(&mut self, req: wire::InviteRespondRequest) -> Result<Value> {
        let command = dom::Command::RespondInvite { user_id: self.member()?.user_id.clone(), connection: self.connection, invite_id: req.invite_id.clone(), accept: req.accept };
        self.close_invite(req.invite_id, command).await
    }

    pub(super) async fn cancel_invite(&mut self, invite_id: String) -> Result<Value> {
        let command = dom::Command::CancelInvite { user_id: self.member()?.user_id.clone(), connection: self.connection, invite_id: invite_id.clone() };
        self.close_invite(invite_id, command).await
    }

    /// Both reply with the invitation and its final status (`InviteResult`).
    async fn close_invite(&self, invite_id: String, command: dom::Command) -> Result<Value> {
        let (invite, status) = self.member()?.room.ask(|reply| RoomCommand::CloseInvite { invite_id, command, reply }).await?;
        Ok(w::json(&wire::InviteResult { invite: w::invite(&invite, w::invite_status(status)) }))
    }

    pub(super) async fn set_role(&mut self, req: wire::RoleSetRequest) -> Result<Value> {
        let m = self.member()?;
        let command = dom::Command::SetRole { user_id: m.user_id.clone(), connection: self.connection, target: req.user_id.into(), role: role(req.role) };
        m.room.ask(|reply| RoomCommand::Apply { command, reply }).await?;
        Ok(w::json(&wire::Empty {}))
    }
}
