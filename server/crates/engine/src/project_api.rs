//! The Server API's view of one project: every call names a
//! room of that project only. A project's backend can't reach another's.

use allez_auth::TokenVerifier;
use allez_domain::{Policy, ProjectId};
use allez_media::MediaEngine;

use crate::{room_actor, wire, Engine, EngineError};

/// One project's rooms, from [`Engine::in_project`].
#[derive(Debug)]
pub struct InProject<'a, E: MediaEngine, V: TokenVerifier> {
    pub(crate) engine: &'a Engine<E, V>,
    pub(crate) project: ProjectId,
}

impl<E: MediaEngine, V: TokenVerifier> InProject<'_, E, V> {
    /// Start an egress output in live room `room`.
    pub async fn egress_start(&self, room: &str, request: allez_protocol::EgressStartRequest) -> Result<allez_protocol::Egress, EngineError> {
        self.room(room).await?.ask(|reply| room_actor::RoomCommand::EgressStart { request, reply }).await
    }

    /// One output of live room `room`.
    pub async fn egress_get(&self, room: &str, id: &str) -> Result<allez_protocol::Egress, EngineError> {
        self.room(room).await?.ask(|reply| room_actor::RoomCommand::EgressGet { id: id.to_owned(), reply }).await
    }

    /// Every output of live room `room`.
    pub async fn egress_list(&self, room: &str) -> Result<Vec<allez_protocol::Egress>, EngineError> {
        self.room(room).await?.ask(|reply| room_actor::RoomCommand::EgressList { reply }).await
    }

    /// Stop an output of live room `room`.
    pub async fn egress_stop(&self, room: &str, id: &str) -> Result<allez_protocol::Egress, EngineError> {
        self.room(room).await?.ask(|reply| room_actor::RoomCommand::EgressStop { id: id.to_owned(), reply }).await
    }

    /// `POST /v0/rooms`: start room `room` now with `policy`. A live room
    /// is a conflict; an ended one may be created again at once.
    pub async fn room_create(&self, room: &str, policy: Policy) -> Result<allez_protocol::RoomResponse, EngineError> {
        let handle = self.engine.registry.create(&self.project, &allez_domain::RoomId::new(room.to_owned()), policy).await?;
        handle.ask(|reply| room_actor::RoomCommand::Info { reply }).await
    }

    /// `GET /v0/rooms`: the project's live rooms, the newest `limit` of them.
    pub async fn room_list(&self, limit: usize) -> allez_protocol::RoomListResponse {
        let handles = self.engine.registry.of_project(&self.project).await;
        let total = i64::try_from(handles.len()).unwrap_or(i64::MAX);
        let mut rooms = Vec::new();
        for handle in handles.into_iter().take(limit) {
            // A room that ends meanwhile is left out.
            let Ok(r) = handle.ask(|reply| room_actor::RoomCommand::Info { reply }).await else { continue };
            rooms.push(allez_protocol::RoomSummary { id: r.room.id, started_at: r.room.started_at.unwrap_or_default(), counts: r.counts, tracks: i64::try_from(r.tracks.len()).unwrap_or(i64::MAX) });
        }
        allez_protocol::RoomListResponse { rooms, total }
    }

    /// `GET /v0/rooms/{room}`: a live room's state.
    pub async fn room_info(&self, room: &str) -> Result<allez_protocol::RoomResponse, EngineError> {
        self.room(room).await?.ask(|reply| room_actor::RoomCommand::Info { reply }).await
    }

    /// `POST /v0/rooms/{room}/end`: end a live room for everyone.
    pub async fn room_end(&self, room: &str) -> Result<(), EngineError> {
        self.room(room).await?.ask(|reply| room_actor::RoomCommand::Apply { command: allez_domain::Command::ServerEndRoom, reply }).await.map(|_| ())
    }

    /// `POST /v0/rooms/{room}/participants/{user}/kick`: remove someone
    /// (anyone, the host too), optionally banning them for `ban_ms`.
    pub async fn room_kick(&self, room: &str, user: &str, reason: Option<String>, ban_ms: Option<u64>) -> Result<(), EngineError> {
        let command = allez_domain::Command::ServerKick { target: allez_domain::UserId::new(user.to_owned()), reason, ban_ms, now_ms: wire::now_ms() };
        self.room(room).await?.ask(|reply| room_actor::RoomCommand::Apply { command, reply }).await.map(|_| ())
    }

    /// `PATCH /v0/rooms/{room}/state`: the server sets and deletes keys
    /// (JSON values), all or nothing; no role rules, the limits apply.
    pub async fn room_state_patch(&self, room: &str, set: Vec<(String, serde_json::Value)>, delete: Vec<String>) -> Result<(), EngineError> {
        for key in set.iter().map(|(k, _)| k).chain(&delete) {
            let ok = !key.is_empty() && key.len() <= 32 && key.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
            if !ok {
                return Err(EngineError::BadRequest(format!("state key {key:?}: 1-32 of a-z, 0-9, _")));
            }
        }
        // Like the apps' `state.set`: a key with null and no key would look the same.
        if let Some((key, _)) = set.iter().find(|(_, v)| v.is_null()) {
            return Err(EngineError::BadRequest(format!("state key {key:?}: null is not a value; use delete to remove it")));
        }
        let set = set.into_iter().map(|(k, v)| (k, v.to_string())).collect();
        let command = allez_domain::Command::ServerPatchState { set, delete };
        self.room(room).await?.ask(|reply| room_actor::RoomCommand::Apply { command, reply }).await.map(|_| ())
    }

    /// `POST /v0/rooms/{room}/data/{topic}`: the server publishes samples
    /// `(ts, payload)`; returns how many went out.
    pub async fn room_data(&self, room: &str, topic: &str, samples: Vec<(Option<u64>, serde_json::Value)>) -> Result<usize, EngineError> {
        self.room(room).await?.ask(|reply| room_actor::RoomCommand::ServerData { topic: topic.to_owned(), samples, reply }).await
    }

    async fn room(&self, room: &str) -> Result<room_actor::RoomHandle<E::Room>, EngineError> {
        self.engine.registry.get(&self.project, &allez_domain::RoomId::new(room.to_owned())).await.ok_or_else(|| EngineError::NotFound(format!("room {room}")))
    }

    /// The session inspector's view of live room `id`: people,
    /// tracks, wanted layers, speakers, latest client stats and the
    /// timeline. `None` if the room isn't live.
    pub async fn inspect_room(&self, id: &str) -> Option<serde_json::Value> {
        let handle = self.engine.registry.get(&self.project, &allez_domain::RoomId::new(id.to_owned())).await?;
        handle.ask(|reply| room_actor::RoomCommand::Inspect { reply }).await.ok()
    }
}
