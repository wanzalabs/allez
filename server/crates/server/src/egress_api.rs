//! Egress over the Server API, behind its gate (`api`):
//! - `POST /v0/rooms/{room}/egress` (`EgressStartRequest` → `Egress`),
//!   `GET /v0/rooms/{room}/egress[/{id}]`, `DELETE /v0/rooms/{room}/egress/{id}`;
//! - `GET /v0/rooms/{room}/egress/{id}/files/{name}`: a recording's files
//!   (they outlive the room). One that's in storage by now is a redirect
//!   to a link there, good for `LINK`.
//!
//! And `GET /hls/{id}/{file}`: the live playlist and segments, public (the
//! egress id is random), mounted when egress runs.

use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Extension, Path, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use allez_auth::TokenVerifier;
use allez_domain::ProjectId;
use allez_media::MediaEngine;
use allez_protocol::EgressStartRequest;

use crate::api::{reply, Api};
use crate::buckets::Place;
use crate::egress::{servable, FfmpegRunner};
use crate::recorder::downloadable;

type Shared<E, V> = Arc<Api<E, V>>;

/// The egress routes.
pub fn routes<E: MediaEngine, V: TokenVerifier + std::fmt::Debug>() -> Router<Shared<E, V>> {
    Router::new()
        .route("/v0/rooms/{room}/egress", get(list::<E, V>).post(start::<E, V>))
        .route("/v0/rooms/{room}/egress/{id}", get(one::<E, V>).delete(stop::<E, V>))
        .route("/v0/rooms/{room}/egress/{id}/files/{name}", get(file::<E, V>))
}

async fn start<E: MediaEngine, V: TokenVerifier + std::fmt::Debug>(State(api): State<Shared<E, V>>, Extension(project): Extension<ProjectId>, Path(room): Path<String>, body: axum::body::Bytes) -> Response {
    match crate::api::body::<EgressStartRequest>(&body, "egress request", "EgressStartRequest") {
        Ok(request) => reply(api.engine.in_project(project).egress_start(&room, request).await),
        Err(refused) => refused,
    }
}

async fn list<E: MediaEngine, V: TokenVerifier + std::fmt::Debug>(State(api): State<Shared<E, V>>, Extension(project): Extension<ProjectId>, Path(room): Path<String>) -> Response {
    reply(api.engine.in_project(project).egress_list(&room).await)
}

async fn one<E: MediaEngine, V: TokenVerifier + std::fmt::Debug>(State(api): State<Shared<E, V>>, Extension(project): Extension<ProjectId>, Path((room, id)): Path<(String, String)>) -> Response {
    reply(api.engine.in_project(project).egress_get(&room, &id).await)
}

async fn stop<E: MediaEngine, V: TokenVerifier + std::fmt::Debug>(State(api): State<Shared<E, V>>, Extension(project): Extension<ProjectId>, Path((room, id)): Path<(String, String)>) -> Response {
    reply(api.engine.in_project(project).egress_stop(&room, &id).await)
}

pub async fn hls(State(runner): State<Arc<FfmpegRunner>>, Path((id, file)): Path<(String, String)>) -> Response {
    let id_ok = id.starts_with("eg_") && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !id_ok || !servable(&file) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Ok(bytes) = tokio::fs::read(runner.output_dir(&id).join(&file)).await else { return StatusCode::NOT_FOUND.into_response() };
    let playlist = std::path::Path::new(&file).extension().is_some_and(|e| e == "m3u8");
    let bytes = if playlist {
        // Reads segments' headers: off the async threads.
        let (runner, dir, id) = (runner.clone(), runner.output_dir(&id), id.clone());
        let filled = tokio::task::spawn_blocking(move || runner.playlists.fill(&id, &dir, &String::from_utf8_lossy(&bytes), crate::recorder::now_ms()));
        let Ok(filled) = filled.await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response() };
        filled.into_bytes()
    } else {
        bytes
    };
    let kind = if playlist { "application/vnd.apple.mpegurl" } else { "video/mp2t" };
    let cache = if playlist { "no-cache" } else { "max-age=60" };
    ([(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, cache), (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")], Body::from(bytes)).into_response()
}

/// Chunks for a streamed download.
const CHUNK: usize = 64 * 1024;

async fn file<E: MediaEngine, V: TokenVerifier + std::fmt::Debug>(State(api): State<Shared<E, V>>, Extension(project): Extension<ProjectId>, Path((room, id, name)): Path<(String, String, String)>) -> Response {
    let id_ok = id.starts_with("eg_") && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    let Some(runner) = api.runner.as_ref().filter(|_| id_ok && downloadable(&name)) else { return StatusCode::NOT_FOUND.into_response() };
    // Only the project and room that made it; others get nothing, not even a 403.
    if runner.buckets.any() && !runner.output_dir(&id).exists() {
        return stored(runner.buckets.all(project.as_str()), project.as_str(), &room, &id, &name).await;
    }
    if !crate::egress::owned_by(&runner.output_dir(&id), project.as_str(), &room) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Ok(f) = tokio::fs::File::open(runner.output_dir(&id).join(&name)).await else { return StatusCode::NOT_FOUND.into_response() };
    let len = f.metadata().await.map_or(0, |m| m.len());
    let kind = crate::recordings::content_type(&name);
    // A live data.jsonl keeps growing: send what Content-Length says.
    let f = tokio::io::AsyncReadExt::take(f, len);
    let chunks = futures_util::stream::unfold(f, |mut f| async move {
        let mut buf = vec![0u8; CHUNK];
        match tokio::io::AsyncReadExt::read(&mut f, &mut buf).await {
            Ok(0) => None,
            Ok(n) => {
                buf.truncate(n);
                Some((Ok::<_, std::io::Error>(axum::body::Bytes::from(buf)), f))
            }
            Err(e) => Some((Err(e), f)),
        }
    });
    ([(header::CONTENT_TYPE, kind.to_owned()), (header::CONTENT_LENGTH, len.to_string())], Body::from_stream(chunks)).into_response()
}

/// How long a link to a stored file works.
const LINK: std::time::Duration = std::time::Duration::from_secs(3600);

/// A project that changed buckets has recordings in more than one.
async fn stored(places: Vec<Place>, project: &str, room: &str, id: &str, name: &str) -> Response {
    let mut failed = false;
    for place in places {
        let key = place.key(project, id, name);
        let found = match place.bucket() {
            Ok(bucket) => bucket.room_of(&key).await.map(|from| from.map(|from| (from, bucket.link(&key, LINK)))),
            Err(e) => Err(e),
        };
        match found {
            Ok(Some((from, link))) if from == room => return (StatusCode::FOUND, [(header::LOCATION, link), (header::CACHE_CONTROL, "no-store".into())]).into_response(),
            Ok(_) => {}
            Err(e) => {
                tracing::warn!(egress = id, bucket = place.id, error = format!("{e:#}"), "stored recording");
                failed = true;
            }
        }
    }
    // Not "it isn't there", when nobody could look.
    if failed { StatusCode::BAD_GATEWAY } else { StatusCode::NOT_FOUND }.into_response()
}
