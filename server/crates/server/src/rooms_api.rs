//! Rooms over the Server API: list the live rooms, read one, end it,
//! remove someone. The server acts as itself, not as a participant: no
//! role rules apply, and the host can be removed too.

use std::sync::Arc;

use axum::extract::rejection::QueryRejection;
use axum::extract::{Extension, Path, Query, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::Router;
use allez_auth::TokenVerifier;
use allez_domain::ProjectId;
use allez_media::MediaEngine;
use allez_protocol as wire;

use crate::api::{done, reply, Api};

/// Most samples in one data request (the schema's limit).
const MAX_SAMPLES: usize = 500;

/// Rooms in one list, unless asked for fewer or more.
const LISTED: usize = 100;
/// Most rooms in one list.
const MAX_LISTED: usize = 500;

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ListQuery {
    limit: Option<usize>,
}

type Shared<E, V> = Arc<Api<E, V>>;

/// The room routes.
pub fn routes<E: MediaEngine, V: TokenVerifier + std::fmt::Debug>() -> Router<Shared<E, V>> {
    Router::new()
        .route("/v0/rooms", get(list::<E, V>).post(create::<E, V>))
        .route("/v0/rooms/{room}", get(info::<E, V>))
        .route("/v0/rooms/{room}/end", post(end::<E, V>))
        .route("/v0/rooms/{room}/participants/{user}/kick", post(kick::<E, V>))
        .route("/v0/rooms/{room}/state", patch(state::<E, V>))
        .route("/v0/rooms/{room}/data/{topic}", post(data::<E, V>))
}

async fn state<E: MediaEngine, V: TokenVerifier + std::fmt::Debug>(State(api): State<Shared<E, V>>, Extension(project): Extension<ProjectId>, Path(room): Path<String>, body: axum::body::Bytes) -> Response {
    let request: wire::StatePatchRequest = match crate::api::body(&body, "state patch", "StatePatchRequest") {
        Ok(r) => r,
        Err(refused) => return refused,
    };
    done(api.engine.in_project(project).room_state_patch(&room, request.set.into_iter().collect(), request.delete.unwrap_or_default()).await)
}

async fn data<E: MediaEngine, V: TokenVerifier + std::fmt::Debug>(State(api): State<Shared<E, V>>, Extension(project): Extension<ProjectId>, Path((room, topic)): Path<(String, String)>, body: axum::body::Bytes) -> Response {
    let request: wire::DataPublishRequest = match crate::api::body(&body, "data samples", "DataPublishRequest") {
        Ok(r) => r,
        Err(refused) => return refused,
    };
    if request.samples.is_empty() || request.samples.len() > MAX_SAMPLES {
        return crate::api::error(&allez_engine::EngineError::BadRequest(format!("1 to {MAX_SAMPLES} samples")));
    }
    let samples = request.samples.into_iter().map(|s| (s.ts.and_then(|t| u64::try_from(t).ok()), serde_json::Value::Object(s.payload))).collect();
    reply(api.engine.in_project(project).room_data(&room, &topic, samples).await.map(|sent| serde_json::json!({ "sent": sent })))
}

async fn create<E: MediaEngine, V: TokenVerifier + std::fmt::Debug>(State(api): State<Shared<E, V>>, Extension(project): Extension<ProjectId>, body: axum::body::Bytes) -> Response {
    let request: wire::CreateRoomRequest = match crate::api::body(&body, "room", "CreateRoomRequest") {
        Ok(r) => r,
        Err(refused) => return refused,
    };
    let refuse = |m: String| crate::api::error(&allez_engine::EngineError::BadRequest(m));
    let id_ok = !request.room_id.is_empty() && request.room_id.len() <= 128 && request.room_id.bytes().all(|b| b.is_ascii_graphic());
    if !id_ok {
        return refuse("room_id: 1-128 printable characters, no spaces".into());
    }
    if request.meta.is_some() {
        return refuse("meta is not supported yet".into());
    }
    let policy = match &request.policy {
        Some(p) if p.auto_create.is_some() => return refuse("auto_create is a server setting (the policy file), not a room's".into()),
        Some(p) => match crate::policy_file::room_policy(p, &api.engine.default_policy(&project)) {
            Ok(policy) => policy,
            Err(e) => return refuse(format!("policy: {e:#}")),
        },
        None => api.engine.default_policy(&project),
    };
    match api.engine.in_project(project).room_create(&request.room_id, policy).await {
        Ok(room) => (axum::http::StatusCode::CREATED, axum::Json(room)).into_response(),
        Err(e) => crate::api::error(&e),
    }
}

async fn list<E: MediaEngine, V: TokenVerifier + std::fmt::Debug>(State(api): State<Shared<E, V>>, Extension(project): Extension<ProjectId>, query: Result<Query<ListQuery>, QueryRejection>) -> Response {
    let refuse = |m: String| crate::api::error(&allez_engine::EngineError::BadRequest(m));
    let limit = match query {
        Ok(Query(q)) => q.limit.unwrap_or(LISTED),
        Err(e) => return refuse(e.body_text()),
    };
    if !(1..=MAX_LISTED).contains(&limit) {
        return refuse(format!("limit: 1 to {MAX_LISTED}"));
    }
    axum::Json(api.engine.in_project(project).room_list(limit).await).into_response()
}

async fn info<E: MediaEngine, V: TokenVerifier + std::fmt::Debug>(State(api): State<Shared<E, V>>, Extension(project): Extension<ProjectId>, Path(room): Path<String>) -> Response {
    reply(api.engine.in_project(project).room_info(&room).await)
}

async fn end<E: MediaEngine, V: TokenVerifier + std::fmt::Debug>(State(api): State<Shared<E, V>>, Extension(project): Extension<ProjectId>, Path(room): Path<String>) -> Response {
    done(api.engine.in_project(project).room_end(&room).await)
}

async fn kick<E: MediaEngine, V: TokenVerifier + std::fmt::Debug>(State(api): State<Shared<E, V>>, Extension(project): Extension<ProjectId>, Path((room, user)): Path<(String, String)>, body: axum::body::Bytes) -> Response {
    let request: wire::KickRequest = if body.is_empty() {
        wire::KickRequest { reason: None, ban_ms: None }
    } else {
        match crate::api::body(&body, "kick request", "KickRequest") {
            Ok(r) => r,
            Err(refused) => return refused,
        }
    };
    let ban_ms = request.ban_ms.and_then(|ms| u64::try_from(ms).ok());
    done(api.engine.in_project(project).room_kick(&room, &user, request.reason, ban_ms).await)
}
