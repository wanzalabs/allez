//! Co-host invitations and role changes.

use super::{DomainError, Event, Room};
use crate::access::{Capabilities, Capability, Role};
use crate::ids::UserId;
use crate::policy::CohostMode;
use crate::types::UnpublishReason;

/// Request (audience asks) or invite (host side asks).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InviteKind {
    /// An audience member asks to co-host.
    CohostRequest,
    /// Someone with `invite` asks an audience member to co-host.
    CohostInvite,
}

/// Where an invitation ended up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InviteStatus {
    /// Waiting for an answer.
    Pending,
    /// Accepted; the requester/target is now a co-host.
    Accepted,
    /// Refused.
    Refused,
    /// Withdrawn by its sender, or a party left.
    Cancelled,
    /// Not answered in time.
    Timeout,
    /// Accepted, but could not be applied (e.g. co-host limit).
    Failed,
}

/// A pending invitation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invite {
    /// Server id.
    pub id: String,
    /// Request or invite.
    pub kind: InviteKind,
    /// Who asked.
    pub from: UserId,
    /// Who is asked (invites only).
    pub to: Option<UserId>,
    /// Optional note.
    pub message: Option<String>,
    /// Created (server ms).
    pub created_ms: u64,
    /// Expires (server ms).
    pub expires_ms: u64,
}

/// A request to create an invitation.
#[derive(Debug, Clone)]
pub struct InviteCreate {
    /// Who asks.
    pub user_id: UserId,
    /// Their connection.
    pub connection: u64,
    /// Request or invite.
    pub kind: InviteKind,
    /// Target (invites).
    pub to: Option<UserId>,
    /// Optional note.
    pub message: Option<String>,
    /// Id to use if new.
    pub new_id: String,
    /// Server time (ms).
    pub now_ms: u64,
}

impl Room {
    fn has_cap(&self, user: &UserId, cap: &Capability) -> bool {
        self.participants.get(user).is_some_and(|p| p.caps.has(cap))
    }

    /// Who may see an invitation: its parties, plus (for requests) everyone
    /// who could answer it.
    fn audience(&self, invite: &Invite) -> Vec<UserId> {
        let mut who: Vec<UserId> = vec![invite.from.clone()];
        who.extend(invite.to.iter().cloned());
        if invite.kind == InviteKind::CohostRequest {
            who.extend(self.participants.values().filter(|p| p.caps.has(&Capability::Invite)).map(|p| p.user_id.clone()));
        }
        who.sort();
        who.dedup();
        who
    }

    /// Whether `user` may see `invite` (snapshots, diffs).
    pub fn can_see_invite(&self, user: &UserId, invite: &Invite) -> bool {
        self.audience(invite).contains(user)
    }

    /// Create a request or an invite. A repeat returns the pending one.
    pub fn create_invite(&mut self, req: InviteCreate) -> Result<(Invite, Vec<Event>), DomainError> {
        self.check_live(&req.user_id, req.connection)?;
        let mode = self.policy.cohost.mode;
        let to = match req.kind {
            InviteKind::CohostRequest => {
                if matches!(mode, CohostMode::Closed | CohostMode::InviteOnly) {
                    return Err(DomainError::CohostModeForbids);
                }
                if self.participants[&req.user_id].role != Role::Audience {
                    return Err(DomainError::InvalidRoleChange);
                }
                None
            }
            InviteKind::CohostInvite => {
                if mode == CohostMode::Closed {
                    return Err(DomainError::CohostModeForbids);
                }
                if !self.has_cap(&req.user_id, &Capability::Invite) {
                    return Err(DomainError::Forbidden(Capability::Invite));
                }
                let target = req.to.clone().ok_or(DomainError::InvalidRoleChange)?;
                let who = self.visible(&target)?;
                if who.role != Role::Audience {
                    return Err(DomainError::InvalidRoleChange);
                }
                Some(target)
            }
        };
        let pending = self.invites.values().find(|i| i.kind == req.kind && i.from == req.user_id && i.to == to);
        if let Some(existing) = pending {
            return Ok((existing.clone(), vec![]));
        }
        let invite = Invite { id: req.new_id, kind: req.kind, from: req.user_id, to, message: req.message, created_ms: req.now_ms, expires_ms: req.now_ms + self.policy.cohost.invite_timeout_ms };
        self.invites.insert(invite.id.clone(), invite.clone());
        let audience = self.audience(&invite);
        let mut events = vec![Event::InviteCreated { invite: invite.clone(), audience, rev: self.next_rev() }];
        if mode == CohostMode::Open && invite.kind == InviteKind::CohostRequest {
            events.extend(self.close_invite(&invite.id, true, None));
        }
        Ok((invite, events))
    }

    pub(super) fn respond_invite(&mut self, user_id: &UserId, connection: u64, invite_id: &str, accept: bool) -> Result<Vec<Event>, DomainError> {
        self.check_live(user_id, connection)?;
        let invite = self.invites.get(invite_id).ok_or_else(|| DomainError::UnknownInvite(invite_id.to_owned()))?;
        let may_answer = match invite.kind {
            InviteKind::CohostRequest => self.has_cap(user_id, &Capability::Invite),
            InviteKind::CohostInvite => invite.to.as_ref() == Some(user_id),
        };
        if !may_answer {
            return Err(DomainError::Forbidden(Capability::Invite));
        }
        Ok(self.close_invite(invite_id, accept, Some(user_id.clone())))
    }

    pub(super) fn cancel_invite(&mut self, user_id: &UserId, connection: u64, invite_id: &str) -> Result<Vec<Event>, DomainError> {
        self.check_live(user_id, connection)?;
        let invite = self.invites.get(invite_id).ok_or(DomainError::InviteClosed)?;
        if &invite.from != user_id {
            return Err(DomainError::Forbidden(Capability::Invite));
        }
        Ok(self.finish(invite_id, InviteStatus::Cancelled, Some(user_id.clone()), None))
    }

    pub(super) fn expire_invite(&mut self, invite_id: &str) -> Vec<Event> {
        if self.invites.contains_key(invite_id) {
            self.finish(invite_id, InviteStatus::Timeout, None, None)
        } else {
            vec![]
        }
    }

    /// Cancel every pending invitation `user` sent or was sent (they left).
    pub(super) fn cancel_invites_of(&mut self, user: &UserId) -> Vec<Event> {
        let ids: Vec<String> = self.invites.values().filter(|i| &i.from == user || i.to.as_ref() == Some(user)).map(|i| i.id.clone()).collect();
        ids.iter().flat_map(|id| self.finish(id, InviteStatus::Cancelled, None, None)).collect()
    }

    /// Accept (promote the requester/target) or refuse.
    fn close_invite(&mut self, invite_id: &str, accept: bool, by: Option<UserId>) -> Vec<Event> {
        if !accept {
            return self.finish(invite_id, InviteStatus::Refused, by, None);
        }
        let invite = &self.invites[invite_id];
        let promoted = match invite.kind {
            InviteKind::CohostRequest => invite.from.clone(),
            InviteKind::CohostInvite => invite.to.clone().expect("invites have a target"),
        };
        if self.cohost_count() >= self.policy.cohost.max_cohosts {
            return self.finish(invite_id, InviteStatus::Failed, by, Some("cohost_limit"));
        }
        let mut events = self.finish(invite_id, InviteStatus::Accepted, by.clone(), None);
        events.extend(self.change_role(&promoted, Role::Cohost, by));
        events
    }

    fn finish(&mut self, invite_id: &str, status: InviteStatus, by: Option<UserId>, reason: Option<&'static str>) -> Vec<Event> {
        let Some(invite) = self.invites.remove(invite_id) else { return vec![] };
        let audience = self.audience(&invite);
        vec![Event::InviteUpdated { invite_id: invite.id, status, by, reason, audience, rev: self.next_rev() }]
    }

    fn cohost_count(&self) -> usize {
        self.participants.values().filter(|p| p.role == Role::Cohost).count()
    }

    /// Change someone's role: needs `moderate`, except that a co-host may
    /// always go back to watching.
    pub(super) fn set_role(&mut self, actor: &UserId, connection: u64, target: &UserId, role: Role) -> Result<Vec<Event>, DomainError> {
        self.check_live(actor, connection)?;
        let steps_down = actor == target && role == Role::Audience && matches!(self.participants[actor].role, Role::Cohost | Role::Audience);
        if !steps_down && !self.has_cap(actor, &Capability::Moderate) {
            return Err(DomainError::Forbidden(Capability::Moderate));
        }
        let current = self.visible(target)?.role;
        if !matches!(role, Role::Cohost | Role::Audience) || !matches!(current, Role::Cohost | Role::Audience) {
            return Err(DomainError::InvalidRoleChange);
        }
        if current == role {
            return Ok(vec![]);
        }
        if role == Role::Cohost && self.cohost_count() >= self.policy.cohost.max_cohosts {
            return Err(DomainError::CohostLimit);
        }
        Ok(self.change_role(target, role, Some(actor.clone())))
    }

    /// Apply a role change: recompute caps from the token, drop media on
    /// demotion, cancel invitations that no longer make sense.
    pub(super) fn change_role(&mut self, user: &UserId, role: Role, by: Option<UserId>) -> Vec<Event> {
        let mut events = vec![];
        if role == Role::Audience {
            events.extend(self.drop_tracks(user, UnpublishReason::Demoted));
        }
        let who = self.participants.get_mut(user).expect("caller checked");
        let from = who.role;
        who.role = role;
        who.caps = Capabilities::granted(role, who.token_caps.as_deref());
        let caps = who.caps.clone();
        if role != Role::Audience {
            // A promoted user's own pending requests are moot.
            let moot: Vec<String> = self.invites.values().filter(|i| &i.from == user || i.to.as_ref() == Some(user)).map(|i| i.id.clone()).collect();
            for id in moot {
                events.extend(self.finish(&id, InviteStatus::Cancelled, None, None));
            }
        }
        events.push(Event::RoleChanged { user_id: user.clone(), from, role, caps, by, rev: self.next_rev() });
        events
    }
}
