//! The Server API: the customer's backend controls rooms
//! and egress over REST.
//! - **Gate:** `Authorization: Bearer <token>`, where the token is
//!   either `$ALLEZ_API_SECRET` (the default project) or a short-lived
//!   API token signed by a project's key (JWT, `kid` header, `room` `*`, at
//!   most 10 minutes), which picks that project. Under `allez dev` a
//!   request without a project's token acts on the default project. Every handler
//!   gets the caller's project and can reach only its rooms.
//! - **Request ids:** every answer has an `x-request-id`; with a console,
//!   that's what the request is called in its project's log (`api_log`).
//! - **Errors:** `{"error": ErrorPayload}` (`ApiError`), with the HTTP
//!   status of its code.

use std::sync::Arc;

use axum::extract::Request;
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use allez_auth::TokenVerifier;
use allez_domain::{DomainError, ProjectId};
use allez_engine::{Engine, EngineError};
use allez_media::MediaEngine;
use allez_protocol as wire;

use crate::api_log::{self, ApiLog, Failed, Whose};
use crate::egress::FfmpegRunner;
use crate::inspect::Access;

/// What the API's handlers share.
pub struct Api<E: MediaEngine, V: TokenVerifier + std::fmt::Debug> {
    pub engine: Arc<Engine<E, V>>,
    pub runner: Option<FfmpegRunner>,
}

/// The Server API's routes and, with a runner, the public HLS files. With
/// `log`, projects' requests go there.
pub fn routes<E: MediaEngine, V: TokenVerifier + std::fmt::Debug>(engine: Arc<Engine<E, V>>, access: Access, runner: Option<FfmpegRunner>, log: Option<Arc<ApiLog>>) -> Router {
    let mut router = Router::new();
    let api = Arc::new(Api { engine: engine.clone(), runner: runner.clone() });
    let access = Arc::new(access);
    let control = crate::rooms_api::routes::<E, V>().merge(crate::egress_api::routes::<E, V>()).with_state(api).layer(axum::middleware::from_fn(move |mut request: Request, next: Next| {
        let (access, engine, log) = (access.clone(), engine.clone(), log.clone());
        async move {
            let (id, header) = api_log::new_id();
            let (method, uri) = (request.method().clone(), request.uri().clone());
            let begin = |whose: Option<Whose>| Some(log.as_ref()?.begin(&id, whose?, &method, &uri));
            let mut response = match caller(&access, &engine, request.headers()) {
                Ok(caller) => {
                    let pending = begin(Some(Whose { project: Some(caller.project.as_str().to_owned()), key: caller.key }));
                    request.extensions_mut().insert(caller.project);
                    let response = next.run(request).await;
                    if let Some(pending) = pending {
                        pending.answered(&response, None);
                    }
                    response
                }
                Err(refused) => {
                    let whose = refused.whose.filter(|w| log.as_ref().is_some_and(|log| log.takes_refused(w)));
                    let response = failure(StatusCode::UNAUTHORIZED, wire::ErrorCode::Unauthorized, "missing or wrong API secret or token", None, None);
                    if let Some(pending) = begin(whose) {
                        pending.answered(&response, refused.why);
                    }
                    response
                }
            };
            if let Some(header) = header {
                response.headers_mut().insert(api_log::REQUEST_ID, header);
            }
            response
        }
    }));
    router = router.merge(control);
    if let Some(runner) = runner {
        router = router.merge(Router::new().route("/hls/{id}/{file}", get(crate::egress_api::hls)).with_state(Arc::new(runner)));
    }
    router
}

/// Who may act, and on what.
struct Caller {
    project: ProjectId,
    key: Option<String>,
}

/// A request nobody may make.
struct Refused {
    /// Whose key its token names, if it names one.
    whose: Option<Whose>,
    /// What's wrong with it. For that project's log; the caller isn't told.
    why: Option<String>,
}

/// Whose request this is: the project of its API token, or the default
/// project for the API secret (or under `allez dev`, unless its token
/// names a key: then it's meant for that key's project).
fn caller<E: MediaEngine, V: TokenVerifier + std::fmt::Debug>(access: &Access, engine: &Engine<E, V>, headers: &axum::http::HeaderMap) -> Result<Caller, Refused> {
    let bearer = headers.get(axum::http::header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer "));
    let named = bearer.and_then(|token| engine.key_named(token));
    let why = match bearer.map(|token| engine.api_project(token)) {
        Some(Ok(project)) => return Ok(Caller { project, key: named.map(|(_, key)| key) }),
        Some(Err(e)) => Some(e.to_string()),
        None => None,
    };
    let default = match access {
        Access::Open => named.is_none(),
        Access::Bearer(_) => access.allows(headers),
        Access::Off => false,
    };
    if default {
        return Ok(Caller { project: ProjectId::default_project(), key: None });
    }
    Err(Refused { whose: named.map(|(project, key)| Whose { project: project.map(|p| p.as_str().to_owned()), key: Some(key) }), why })
}

fn failure(status: StatusCode, code: wire::ErrorCode, message: &str, retry_after_ms: Option<u64>, reason: Option<&str>) -> Response {
    let error = wire::ErrorPayload { code, message: message.chars().take(500).collect(), retry_after_ms: retry_after_ms.and_then(|ms| i64::try_from(ms).ok()), reason: reason.map(str::to_owned) };
    let failed = Failed { code: error.code, reason: error.reason.clone(), message: Some(error.message.clone()) };
    let mut response = (status, Json(wire::ApiError { error })).into_response();
    response.extensions_mut().insert(failed);
    response
}

/// An engine error as `ApiError`.
pub fn error(e: &EngineError) -> Response {
    // Over the API, a user who isn't in the room is simply not found.
    let code = if matches!(e, EngineError::Domain(DomainError::NotInRoom(_))) { wire::ErrorCode::NotFound } else { e.code() };
    let status = match code {
        _ if matches!(e, EngineError::NotImplemented(_)) => StatusCode::NOT_IMPLEMENTED,
        wire::ErrorCode::BadRequest | wire::ErrorCode::UnsupportedVersion => StatusCode::BAD_REQUEST,
        wire::ErrorCode::Unauthorized => StatusCode::UNAUTHORIZED,
        wire::ErrorCode::Forbidden => StatusCode::FORBIDDEN,
        wire::ErrorCode::NotFound | wire::ErrorCode::RoomClosed => StatusCode::NOT_FOUND,
        wire::ErrorCode::Conflict | wire::ErrorCode::RoomFull => StatusCode::CONFLICT,
        wire::ErrorCode::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
        wire::ErrorCode::RateLimited | wire::ErrorCode::QuotaExceeded => StatusCode::TOO_MANY_REQUESTS,
        wire::ErrorCode::Internal => StatusCode::INTERNAL_SERVER_ERROR,
    };
    let retry = if let EngineError::RateLimited { retry_after_ms } = e { Some(*retry_after_ms) } else { None };
    failure(status, code, &e.to_string(), retry, e.reason())
}

/// A request's body as `T`, the schema's `definition`; `Err` is the answer.
pub fn body<T: serde::de::DeserializeOwned>(bytes: &[u8], what: &str, definition: &str) -> Result<T, Response> {
    let given = serde_json::from_slice(bytes).map_err(|e| bad_body(what, &e))?;
    crate::settings::check(&given, "server_api.schema.json", definition).map_err(|e| error(&EngineError::BadRequest(e.to_string())))?;
    // From the bytes again, so that an error says where.
    serde_json::from_slice(bytes).map_err(|e| bad_body(what, &e))
}

/// A JSON body that doesn't parse.
fn bad_body(what: &str, e: &serde_json::Error) -> Response {
    let mut response = failure(StatusCode::BAD_REQUEST, wire::ErrorCode::BadRequest, &format!("{what}: {e}"), None, None);
    // `e` quotes what was sent, which could be a stream key: not for the log.
    if let Some(failed) = response.extensions_mut().get_mut::<Failed>() {
        let problem = if e.is_data() { "a field is missing or wrong" } else { "not valid JSON" };
        failed.message = Some(format!("{what}: {problem} (line {}, column {})", e.line(), e.column()));
    }
    response
}

/// `Ok` as JSON, `Err` as `ApiError`.
pub fn reply<T>(result: Result<T, EngineError>) -> Response
where
    Json<T>: IntoResponse,
{
    match result {
        Ok(v) => Json(v).into_response(),
        Err(e) => error(&e),
    }
}

/// `Ok(())` as 204.
pub fn done(result: Result<(), EngineError>) -> Response {
    match result {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => error(&e),
    }
}
