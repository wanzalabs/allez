//! What this room uses of its project's quota: itself, its
//! people and its outputs.

use std::collections::HashMap;

use allez_domain as dom;
use allez_media::RoomMedia;
use allez_protocol as wire;

use super::RoomActor;
use crate::error::EngineError;
use crate::limits::{Limit, Limits, Permit};

#[derive(Debug)]
pub(super) struct Permits {
    limits: Limits,
    /// The room's own.
    room: Option<Permit>,
    /// One for everyone in the room.
    people: HashMap<dom::UserId, Permit>,
    /// One for every output still going, by egress id.
    outputs: HashMap<String, Permit>,
}

impl Permits {
    pub(super) fn new(limits: Limits, room: Permit) -> Self {
        Self { limits, room: Some(room.used()), people: HashMap::new(), outputs: HashMap::new() }
    }

    /// The room closed: only its files may take a while longer.
    pub(super) fn room_is_over(&mut self) {
        self.room = None;
        self.people.clear();
    }
}

impl<R: RoomMedia> RoomActor<R> {
    /// Connect to the room. Someone new needs a permit; whoever is in it
    /// already has theirs (a resume, a takeover).
    pub(super) fn connect_permitted(&mut self, request: dom::ConnectRequest) -> Result<dom::Connected, EngineError> {
        let user_id = request.user_id.clone();
        let permit = if self.room.participants.contains_key(&user_id) {
            None
        } else {
            // The room's own refusals first: they aren't the quota's doing.
            self.room.may_join(&user_id, request.role, request.now_ms)?;
            Some(self.permits.limits.take(&self.project, Limit::Participants)?)
        };
        let connected = self.room.connect(request)?;
        if let Some(permit) = permit {
            self.permits.people.insert(user_id, permit.used());
        }
        Ok(connected)
    }

    /// Start an output somebody asked for, if the quota has room for it.
    pub(super) fn egress_start_permitted(&mut self, request: &wire::EgressStartRequest) -> Result<wire::Egress, EngineError> {
        let permit = self.permit_output()?;
        let output = self.egress_start(request)?;
        self.output_permitted(output.egress_id.clone(), permit);
        Ok(output)
    }

    /// A permit for one more output.
    pub(super) fn permit_output(&self) -> Result<Permit, EngineError> {
        self.permits.limits.take(&self.project, Limit::Egress)
    }

    pub(super) fn output_permitted(&mut self, id: String, permit: Permit) {
        self.permits.outputs.insert(id, permit.used());
    }

    /// Give back what's over: people who left, outputs that ended.
    pub(super) fn release_permits(&mut self) {
        // Everyone in the room has one, so as many means the same ones.
        if self.permits.people.len() != self.room.participants.len() {
            self.permits.people.retain(|user, _| self.room.participants.contains_key(user));
        }
        if !self.permits.outputs.is_empty() {
            let going: Vec<String> = self.egress_list().into_iter().filter(|e| matches!(e.status, wire::EgressStatus::Starting | wire::EgressStatus::Active | wire::EgressStatus::Stopping)).map(|e| e.egress_id).collect();
            self.permits.outputs.retain(|id, _| going.contains(id));
        }
    }
}
