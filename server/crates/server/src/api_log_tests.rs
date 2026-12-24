//! What the log says of requests made over HTTP, in-process.

use std::time::Duration;

use axum::body::{to_bytes, Body};
use axum::http::Request;
use axum::Router;
use allez_auth::{Claims, Hs256, KeyStore};
use allez_domain::ProjectId;
use allez_engine::{Engine, EngineConfig};
use allez_media::fake::FakeEngine;
use tokio::sync::mpsc::UnboundedReceiver;
use tower::ServiceExt;

use super::*;
use crate::inspect::Access;

const DEFAULT: &str = "default-secret-default-secret-default";
const ALICE: &str = "alice-secret-alice-secret-alice-secret";
const WRONG: &str = "wrong-secret-wrong-secret-wrong-secret";

fn app(access: Access) -> (Router, UnboundedReceiver<ApiRequest>) {
    let keys = serde_json::json!([{ "project": "p_alice", "kid": "k_alice", "secret": ALICE }]).to_string();
    let keys = KeyStore::single(DEFAULT.as_bytes()).unwrap().with_file(&keys).unwrap();
    let engine = Arc::new(Engine::new(FakeEngine::default(), keys, EngineConfig::default()));
    let (out, sent) = Outbox::to_test();
    (crate::api::routes(engine, access, None, Some(Arc::new(ApiLog::new(out)))), sent)
}

/// A token of Alice's key, made `ago` seconds ago to live 300.
fn token(secret: &str, room: &str, ago: u64) -> String {
    let iat = now_ms() / 1000 - ago;
    let claims = Claims { iss: "backend".into(), sub: "backend".into(), name: None, room: room.into(), role: "host".into(), caps: None, meta: None, iat, exp: iat + 300 };
    Hs256::key(ProjectId::new("p_alice"), Some("k_alice".into()), secret.as_bytes()).unwrap().sign(&claims).unwrap()
}

fn request(method: &str, path: &str, token: &str, body: &str) -> Request<Body> {
    Request::builder().method(method).uri(path).header("authorization", format!("Bearer {token}")).body(Body::from(body.to_owned())).unwrap()
}

/// The answer's status, request id and body.
async fn call(app: &Router, request: Request<Body>) -> (u16, String, String) {
    let res = app.clone().oneshot(request).await.unwrap();
    let id = res.headers()[REQUEST_ID].to_str().unwrap().to_owned();
    (res.status().as_u16(), id, String::from_utf8(to_bytes(res.into_body(), 1 << 20).await.unwrap().to_vec()).unwrap())
}

#[tokio::test]
async fn each_request_is_logged_as_it_was_answered() {
    let (app, mut sent) = app(Access::Bearer(WRONG.into()));
    let good = token(ALICE, "*", 0);
    let before = now_ms();
    let (_, id, _) = call(&app, request("POST", "/v0/rooms", &good, r#"{"room_id":"lobby"}"#)).await;
    let made = sent.try_recv().unwrap();
    assert!(made.at_ms >= before && made.duration_ms < 5_000, "{made:?}");
    assert_eq!(made, ApiRequest { id, project: Some("p_alice".into()), key: Some("k_alice".into()), at_ms: made.at_ms, method: "POST".into(), path: "/v0/rooms".into(), status: 201, duration_ms: made.duration_ms, error: None, reason: None, message: None });

    // An error, by a path that has a token in its query.
    let (_, id, _) = call(&app, request("GET", "/v0/rooms/gone?token=hidden", &good, "")).await;
    let missing = sent.try_recv().unwrap();
    assert_eq!((missing.id, missing.path.as_str(), missing.status, missing.error.as_deref()), (id, "/v0/rooms/gone", 404, Some("not_found")));
    assert!(missing.message.is_some());

    // The default project's, with the API secret.
    call(&app, request("GET", "/v0/rooms/lobby", WRONG, "")).await;
    let ours = sent.try_recv().unwrap();
    assert_eq!((ours.project.as_deref(), ours.key, ours.status), (Some("default"), None, 404));
    assert!(sent.try_recv().is_err(), "one each");
}

#[tokio::test]
async fn what_was_sent_is_never_in_it() {
    let (app, mut sent) = app(Access::Off);
    let good = token(ALICE, "*", 0);
    call(&app, request("POST", "/v0/rooms", &good, r#"{"room_id":"lobby"}"#)).await;
    sent.try_recv().unwrap();
    // The answer quotes the wrong value; the log mustn't.
    let (status, _, answer) = call(&app, request("POST", "/v0/rooms/lobby/egress", &good, r#"{"type":"rtmp://a.example/live/stream-key"}"#)).await;
    assert!(status == 400 && answer.contains("stream-key"), "{answer}");
    let logged = sent.try_recv().unwrap();
    assert_eq!(logged.message.as_deref().map(|m| m.split(" (").next().unwrap()), Some("egress request: a field is missing or wrong"));
    call(&app, request("POST", "/v0/rooms/lobby/egress", &good, "stream-key")).await;
    let garbage = sent.try_recv().unwrap();
    assert_eq!(garbage.message.as_deref(), Some("egress request: not valid JSON (line 1, column 1)"));
    assert!(!serde_json::to_string(&[logged, garbage]).unwrap().contains("stream-key"));
}

#[tokio::test]
async fn a_refused_request_says_why_to_the_project_it_named() {
    // Under `allez dev` too: a project's bad token isn't the default project's.
    for access in [Access::Off, Access::Open] {
        let (app, mut sent) = app(access);
        for (token, why) in [(token(ALICE, "*", 1_000), "it has expired"), (token(WRONG, "*", 0), "it was signed with another secret"), (token(ALICE, "lobby", 0), "not a Server API token")] {
            let (status, id, answer) = call(&app, request("GET", "/v0/rooms/lobby", &token, "")).await;
            assert!(status == 401 && !answer.contains(why), "{answer}");
            let refused = sent.try_recv().unwrap();
            assert_eq!((refused.id, refused.project.as_deref(), refused.key.as_deref(), refused.status), (id, Some("p_alice"), Some("k_alice"), 401));
            assert!(refused.message.as_deref().is_some_and(|m| m.contains(why)), "{:?}", refused.message);
        }
    }
    // A key this server doesn't have (revoked, say): the console knows whose it was.
    let gone = |kid: &str| Hs256::key(ProjectId::new("p_alice"), Some(kid.into()), ALICE.as_bytes()).unwrap().sign(&Claims { iss: "b".into(), sub: "b".into(), name: None, room: "*".into(), role: "host".into(), caps: None, meta: None, iat: 1, exp: 2 }).unwrap();
    let (app, mut sent) = app(Access::Open);
    assert_eq!(call(&app, request("GET", "/v0/rooms/lobby", &gone("k_gone"), "")).await.0, 401);
    let revoked = sent.try_recv().unwrap();
    assert_eq!((revoked.project, revoked.key.as_deref()), (None, Some("k_gone")));
    assert!(revoked.message.as_deref().is_some_and(|m| m.contains("unknown or revoked")), "{:?}", revoked.message);
    // Made-up ones can't fill the queue either.
    call(&app, request("GET", "/v0/rooms/lobby", &gone(&"k".repeat(65)), "")).await;
    assert!(sent.try_recv().is_err());
    for n in 0..3 * UNKNOWN_PER_MINUTE {
        call(&app, request("GET", "/v0/rooms/lobby", &gone(&format!("k_{n}")), "")).await;
    }
    let mut kept = 0;
    while sent.try_recv().is_ok() {
        kept += 1;
    }
    // Twice as many, if a minute ended in between.
    assert!(kept > 0 && kept <= 2 * UNKNOWN_PER_MINUTE, "{kept}");
}

#[tokio::test]
async fn a_token_that_names_no_key_is_nobodys() {
    let (app, mut sent) = app(Access::Off);
    assert_eq!(call(&app, request("GET", "/v0/rooms/lobby", "nonsense", "")).await.0, 401);
    assert!(sent.try_recv().is_err());
}

#[tokio::test]
async fn refused_requests_cant_fill_a_projects_log() {
    let (app, mut sent) = app(Access::Off);
    let (bad, good) = (token(WRONG, "*", 0), token(ALICE, "*", 0));
    for _ in 0..200 {
        call(&app, request("GET", "/v0/rooms/lobby", &bad, "")).await;
    }
    let mut kept = 0;
    while sent.try_recv().is_ok() {
        kept += 1;
    }
    // Twice, if a minute ended in between.
    assert!((REFUSED_PER_MINUTE..=2 * REFUSED_PER_MINUTE).contains(&kept), "{kept}");
    call(&app, request("GET", "/v0/rooms/lobby", &good, "")).await;
    assert_eq!(sent.try_recv().unwrap().status, 404, "its own requests are all there");
}

#[tokio::test]
async fn a_caller_that_hangs_up_is_logged_as_that() {
    let (out, mut sent) = Outbox::to_test();
    let log = Arc::new(ApiLog::new(out));
    let pending = log.begin("req_1", Whose { project: Some("p_alice".into()), key: None }, &Method::POST, &Uri::from_static("/v0/rooms/lobby/egress"));
    let handler = tokio::spawn(async move {
        let _pending = pending;
        std::future::pending::<()>().await;
    });
    tokio::time::sleep(Duration::from_millis(20)).await;
    handler.abort();
    let _ = handler.await;
    let gone = sent.recv().await.unwrap();
    assert!(gone.status == 499 && gone.duration_ms >= 20, "{gone:?}");
}
