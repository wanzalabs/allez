//! Session inspector routes: `GET /v0/inspect/rooms` and
//! `GET /v0/inspect/rooms/{id}`, JSON, and the page over them at
//! `GET /inspect` (one static file; it holds no data, so it needs no
//! secret, and asks for one when the JSON does). They show user ids and room state,
//! so they exist only in dev mode (open) or with `ALLEZ_INSPECT_SECRET`
//! (bearer token); otherwise they are not mounted at all.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use allez_auth::TokenVerifier;
use allez_engine::Engine;
use allez_media::MediaEngine;

/// Who may read the inspector.
#[derive(Clone)]
pub enum Access {
    /// Not mounted (production default).
    Off,
    /// Anyone who can reach the server (`allez dev`).
    Open,
    /// `Authorization: Bearer <secret>`.
    Bearer(Arc<str>),
}

impl std::fmt::Debug for Access {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Off => "off",
            Self::Open => "open",
            Self::Bearer(_) => "bearer",
        })
    }
}

impl Access {
    /// `ALLEZ_INSPECT_SECRET` (at least 32 bytes) enables it with a bearer token.
    pub fn from_env() -> anyhow::Result<Self> {
        Self::from_var("ALLEZ_INSPECT_SECRET")
    }

    /// A bearer secret from `var` (at least 32 bytes), else off.
    pub fn from_var(var: &str) -> anyhow::Result<Self> {
        match std::env::var(var) {
            Ok(s) if s.len() >= 32 => Ok(Self::Bearer(s.into())),
            Ok(_) => anyhow::bail!("{var} must be at least 32 bytes"),
            Err(_) => Ok(Self::Off),
        }
    }

    pub(crate) fn allows(&self, headers: &HeaderMap) -> bool {
        match self {
            Self::Off => false,
            Self::Open => true,
            Self::Bearer(secret) => headers
                .get(axum::http::header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.strip_prefix("Bearer "))
                .is_some_and(|given| equal(given.as_bytes(), secret.as_bytes())),
        }
    }
}

/// Constant-time comparison.
fn equal(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// The inspector page: no build step, no CDN (works offline).
const PAGE: &str = include_str!("../assets/inspector.html");

struct Inspect<E: MediaEngine, V: TokenVerifier + std::fmt::Debug> {
    engine: Arc<Engine<E, V>>,
    access: Access,
}

/// The inspector's routes for `engine`, or none when `access` is off.
pub fn routes<E: MediaEngine, V: TokenVerifier + std::fmt::Debug>(engine: Arc<Engine<E, V>>, access: Access) -> Router {
    if matches!(access, Access::Off) {
        return Router::new();
    }
    let state = Arc::new(Inspect { engine, access });
    Router::new()
        .route("/inspect", get(|| async { Html(PAGE) }))
        .route("/v0/inspect/rooms", get(rooms::<E, V>)).route("/v0/inspect/rooms/{id}", get(room::<E, V>)).with_state(state)
}

async fn rooms<E: MediaEngine, V: TokenVerifier + std::fmt::Debug>(State(s): State<Arc<Inspect<E, V>>>, headers: HeaderMap) -> Response {
    if !s.access.allows(&headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    Json(s.engine.inspect_rooms().await).into_response()
}

async fn room<E: MediaEngine, V: TokenVerifier + std::fmt::Debug>(State(s): State<Arc<Inspect<E, V>>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    if !s.access.allows(&headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match s.engine.inspect_room(&id).await {
        Some(room) => Json(room).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use axum::body::{to_bytes, Body};
    use axum::http::Request;
    use allez_auth::Hs256;
    use allez_engine::EngineConfig;
    use allez_media::fake::FakeEngine;
    use tower::ServiceExt;

    use super::*;

    fn app(access: Access) -> Router {
        let engine = Arc::new(Engine::new(FakeEngine::default(), Hs256::new(&[7u8; 32]).unwrap(), EngineConfig::default()));
        routes(engine, access)
    }

    async fn get(app: Router, path: &str, auth: Option<&str>) -> (StatusCode, String) {
        let mut req = Request::get(path);
        if let Some(a) = auth {
            req = req.header("authorization", a);
        }
        let res = app.oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
        let status = res.status();
        (status, String::from_utf8(to_bytes(res.into_body(), 1 << 20).await.unwrap().to_vec()).unwrap())
    }

    #[tokio::test]
    async fn off_by_default_not_even_mounted() {
        assert_eq!(get(app(Access::Off), "/v0/inspect/rooms", None).await.0, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn bearer_needs_the_secret() {
        let secret = "s".repeat(32);
        let access = || Access::Bearer(secret.clone().into());
        assert_eq!(get(app(access()), "/v0/inspect/rooms", None).await.0, StatusCode::UNAUTHORIZED);
        assert_eq!(get(app(access()), "/v0/inspect/rooms", Some("Bearer wrong")).await.0, StatusCode::UNAUTHORIZED);
        let (status, body) = get(app(access()), "/v0/inspect/rooms", Some(&format!("Bearer {secret}"))).await;
        assert_eq!((status, body.as_str()), (StatusCode::OK, "[]"));
    }

    #[tokio::test]
    async fn the_page_is_served_where_the_data_is() {
        let (status, body) = get(app(Access::Bearer("s".repeat(32).into())), "/inspect", None).await;
        assert_eq!(status, StatusCode::OK);
        assert!(body.contains("Allez inspector") && body.contains("/v0/inspect"));
        assert_eq!(get(app(Access::Off), "/inspect", None).await.0, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn open_in_dev_and_unknown_rooms_404() {
        assert_eq!(get(app(Access::Open), "/v0/inspect/rooms", None).await, (StatusCode::OK, "[]".into()));
        assert_eq!(get(app(Access::Open), "/v0/inspect/rooms/nope", None).await.0, StatusCode::NOT_FOUND);
    }
}
