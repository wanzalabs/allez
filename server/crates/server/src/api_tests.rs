//! The Server API and webhooks across projects, over HTTP
//! in-process.

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::body::{to_bytes, Body};
use axum::http::{Request, StatusCode};
use axum::routing::post;
use axum::Router;
use allez_auth::{Claims, Hs256, KeyStore};
use allez_domain::ProjectId;
use allez_engine::events::EventSink;
use allez_engine::{Engine, EngineConfig};
use allez_media::fake::FakeEngine;
use allez_protocol as wire;
use tower::ServiceExt;

use crate::inspect::Access;

const DEFAULT: &str = "default-secret-default-secret-default";
const API_SECRET: &str = "api-secret-api-secret-api-secret-api";
const ALICE: &str = "alice-secret-alice-secret-alice-secret";
const BOB: &str = "bob-secret-bob-secret-bob-secret-bob!!";

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

fn keys_json() -> String {
    serde_json::json!([
        { "project": "p_alice", "kid": "k_alice", "secret": ALICE },
        { "project": "p_bob", "kid": "k_bob", "secret": BOB },
    ])
    .to_string()
}

fn app() -> Router {
    let keys = KeyStore::single(DEFAULT.as_bytes()).unwrap().with_file(&keys_json()).unwrap();
    let engine = Arc::new(Engine::new(FakeEngine::default(), keys, EngineConfig::default()));
    crate::api::routes(engine, Access::Bearer(API_SECRET.into()), None, None)
}

/// A Server API token from `kid`'s key, living `secs`.
fn api_token(project: &str, kid: &str, secret: &str, room: &str, secs: u64) -> String {
    let claims = Claims { iss: "backend".into(), sub: "backend".into(), name: None, room: room.into(), role: "host".into(), caps: None, meta: None, iat: now(), exp: now() + secs };
    format!("Bearer {}", Hs256::key(ProjectId::new(project), Some(kid.into()), secret.as_bytes()).unwrap().sign(&claims).unwrap())
}

async fn call(app: &Router, method: &str, path: &str, auth: Option<&str>, body: Option<serde_json::Value>) -> (StatusCode, String) {
    let mut req = Request::builder().method(method).uri(path);
    if let Some(a) = auth {
        req = req.header("authorization", a);
    }
    let body = match body {
        Some(b) => {
            req = req.header("content-type", "application/json");
            Body::from(b.to_string())
        }
        None => Body::empty(),
    };
    let res = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = res.status();
    (status, String::from_utf8(to_bytes(res.into_body(), 1 << 20).await.unwrap().to_vec()).unwrap())
}

#[tokio::test]
async fn each_projects_backend_reaches_only_its_own_rooms() {
    let app = app();
    let alice = api_token("p_alice", "k_alice", ALICE, "*", 300);
    let bob = api_token("p_bob", "k_bob", BOB, "*", 300);
    let secret = format!("Bearer {API_SECRET}");
    let lobby = Some(serde_json::json!({ "room_id": "lobby" }));
    // Both create "lobby": two rooms.
    assert_eq!(call(&app, "POST", "/v0/rooms", Some(&alice), lobby.clone()).await.0, StatusCode::CREATED);
    assert_eq!(call(&app, "POST", "/v0/rooms", Some(&bob), lobby.clone()).await.0, StatusCode::CREATED);
    // The API secret is the default project's: it has no lobby yet.
    assert_eq!(call(&app, "GET", "/v0/rooms/lobby", Some(&secret), None).await.0, StatusCode::NOT_FOUND);
    // Alice ends hers; Bob's lives on.
    assert_eq!(call(&app, "POST", "/v0/rooms/lobby/end", Some(&alice), None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&app, "GET", "/v0/rooms/lobby", Some(&alice), None).await.0, StatusCode::NOT_FOUND);
    let (status, body) = call(&app, "GET", "/v0/rooms/lobby", Some(&bob), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // The default project works as before, with the secret.
    assert_eq!(call(&app, "POST", "/v0/rooms", Some(&secret), lobby).await.0, StatusCode::CREATED);
}

#[tokio::test]
async fn lists_the_projects_live_rooms_newest_first() {
    let app = app();
    let alice = api_token("p_alice", "k_alice", ALICE, "*", 300);
    let bob = api_token("p_bob", "k_bob", BOB, "*", 300);
    let list = |auth: String, query: &'static str| {
        let app = app.clone();
        async move {
            let (status, body) = call(&app, "GET", &format!("/v0/rooms{query}"), Some(&auth), None).await;
            (status, serde_json::from_str::<serde_json::Value>(&body).unwrap())
        }
    };
    let ids = |body: &serde_json::Value| body["rooms"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    assert_eq!(list(alice.clone(), "").await, (StatusCode::OK, serde_json::json!({ "rooms": [], "total": 0 })));
    for room in ["one", "two", "three"] {
        assert_eq!(call(&app, "POST", "/v0/rooms", Some(&alice), Some(serde_json::json!({ "room_id": room }))).await.0, StatusCode::CREATED);
    }
    assert_eq!(call(&app, "POST", "/v0/rooms", Some(&bob), Some(serde_json::json!({ "room_id": "bobs" }))).await.0, StatusCode::CREATED);
    assert_eq!(call(&app, "POST", "/v0/rooms/two/end", Some(&alice), None).await.0, StatusCode::NO_CONTENT);

    let (_, all) = list(alice.clone(), "").await;
    assert_eq!((ids(&all), all["total"].as_i64()), (vec!["three".to_owned(), "one".to_owned()], Some(2)), "neither Bob's nor ended ones");
    assert_eq!((all["rooms"][0]["counts"].clone(), all["rooms"][0]["tracks"].as_i64()), (serde_json::json!({ "viewers": 0, "cohosts": 0 }), Some(0)));
    assert!(all["rooms"][0]["started_at"].as_i64().unwrap() > 0);
    let (_, newest) = list(alice.clone(), "?limit=1").await;
    assert_eq!((ids(&newest), newest["total"].as_i64()), (vec!["three".to_owned()], Some(2)));
    for wrong in ["?limit=0", "?limit=501", "?limit=many", "?page=2"] {
        assert_eq!(list(alice.clone(), wrong).await.0, StatusCode::BAD_REQUEST, "{wrong}");
    }
}

#[tokio::test]
async fn a_room_with_a_mistake_in_its_settings_is_refused() {
    let app = app();
    let secret = format!("Bearer {API_SECRET}");
    let post = |body: serde_json::Value| call(&app, "POST", "/v0/rooms", Some(&secret), Some(body));
    for (body, says) in [
        (serde_json::json!({ "room_id": "a", "policy": { "max_participant": 5 } }), "policy.max_participant is not a known field (did you mean max_participants?)"),
        (serde_json::json!({ "room_id": "a", "policy": { "max_cohosts": 1000 } }), "policy.max_cohosts: 1000 is more than 50"),
        (serde_json::json!({ "room_id": "a", "polcy": {} }), "polcy is not a known field (did you mean policy?)"),
        (serde_json::json!({ "room_id": "a", "policy": { "cohost_mode": "opne" } }), "opne"),
    ] {
        let (status, reply) = post(body).await;
        assert!(status == StatusCode::BAD_REQUEST && reply.contains(says), "{status} {reply}");
    }
    let (status, reply) = post(serde_json::json!({ "room_id": "a/b#1", "policy": { "max_participants": 5 } })).await;
    assert_eq!(status, StatusCode::CREATED, "nothing was made of the refused ones, and ids are as free as before: {reply}");
}

#[tokio::test]
async fn every_request_with_a_mistake_is_refused() {
    let app = app();
    let secret = format!("Bearer {API_SECRET}");
    for (method, path, body, says) in [
        ("POST", "/v0/rooms/a/egress", serde_json::json!({ "type": "hls", "include_dat": true }), "include_dat is not a known field (did you mean include_data?)"),
        ("POST", "/v0/rooms/a/egress", serde_json::json!({ "type": "hsl" }), "hsl"),
        ("POST", "/v0/rooms/a/participants/u/kick", serde_json::json!({ "ban": 60_000 }), "ban is not a known field"),
        ("PATCH", "/v0/rooms/a/state", serde_json::json!({ "set": {}, "delet": ["x"] }), "delet is not a known field (did you mean delete?)"),
        ("POST", "/v0/rooms/a/data/hr", serde_json::json!({ "samples": [{ "payload": {}, "ts": -5 }] }), "samples[0].ts: -5 is less than 0"),
    ] {
        let (status, reply) = call(&app, method, path, Some(&secret), Some(body)).await;
        assert!(status == StatusCode::BAD_REQUEST && reply.contains(says), "{path}: {status} {reply}");
    }
    let (status, _) = call(&app, "POST", "/v0/rooms/a/participants/u/kick", Some(&secret), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "a kick needs no body");
}

#[tokio::test]
async fn bad_credentials_are_refused() {
    let app = app();
    let refused = [
        None,
        Some("Bearer wrong-secret-wrong-secret-wrong-secret".to_owned()),
        // A join token (a room, not "*") isn't an API token.
        Some(api_token("p_alice", "k_alice", ALICE, "lobby", 300)),
        // Longer than 10 minutes.
        Some(api_token("p_alice", "k_alice", ALICE, "*", 3_600)),
        // An unknown key, and Bob's secret under Alice's key.
        Some(api_token("p_alice", "k_gone", ALICE, "*", 300)),
        Some(api_token("p_alice", "k_alice", BOB, "*", 300)),
    ];
    for auth in refused {
        let (status, body) = call(&app, "GET", "/v0/rooms/lobby", auth.as_deref(), None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{auth:?}: {body}");
    }
}

#[test]
fn egress_files_belong_to_their_project_and_room() {
    let dir = std::env::temp_dir().join(format!("allez-owner-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // Before owners were recorded: the default project's.
    assert!(crate::egress::owned_by(&dir, "default", "anything"));
    assert!(!crate::egress::owned_by(&dir, "p_alice", "lobby"));
    std::fs::write(dir.join(crate::egress::OWNER_FILE), r#"{"project":"p_alice","room":"lobby"}"#).unwrap();
    assert!(crate::egress::owned_by(&dir, "p_alice", "lobby"));
    assert!(!crate::egress::owned_by(&dir, "p_alice", "other"), "another room of the same project");
    assert!(!crate::egress::owned_by(&dir, "p_bob", "lobby"), "the same room name in another project");
    assert!(!crate::egress::owned_by(&dir, "default", "lobby"));
    assert!(!crate::recorder::downloadable(crate::egress::OWNER_FILE), "the owner file itself isn't served");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A webhook receiver counting what it got.
async fn receiver() -> (String, Arc<Mutex<Vec<String>>>) {
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = seen.clone();
    let app = Router::new().route(
        "/hook",
        post(move |body: axum::body::Bytes| {
            let log = log.clone();
            async move {
                log.lock().unwrap().push(String::from_utf8_lossy(&body).into_owned());
                StatusCode::OK
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}/hook"), seen)
}

fn event(id: &str) -> wire::WebhookEvent {
    let data = wire::WhRoom { room_id: "lobby".into(), started_at: 1, ended_at: None, reason: None };
    wire::WebhookEvent { id: id.into(), r#type: wire::WebhookType::RoomStarted, created_at: 1, app: "x".into(), data: wire::WebhookEventData::WhRoom(data) }
}

#[tokio::test]
async fn each_projects_events_go_to_its_own_endpoint_only() {
    let spool = std::env::temp_dir().join(format!("allez-project-hooks-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&spool);
    let (url, seen) = receiver().await;
    let file = serde_json::json!({
        "keys": [{ "project": "p_alice", "kid": "k_alice", "secret": ALICE }],
        "projects": [{ "id": "p_alice", "webhook_url": url, "webhook_secret": ALICE }, { "id": "p_bob" }],
    })
    .to_string();
    let hooks = crate::project_webhooks::start(None, Some(&file), &spool).unwrap();
    assert_eq!(hooks.len(), 1, "Bob has no endpoint");
    hooks.send(&ProjectId::new("p_bob"), "rs_1", event("ev_bob"));
    hooks.send(&ProjectId::default_project(), "rs_1", event("ev_default"));
    hooks.send(&ProjectId::new("p_alice"), "rs_1", event("ev_alice"));
    for _ in 0..300 {
        if !seen.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    let got = seen.lock().unwrap().clone();
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].contains("ev_alice"), "never Bob's or the default project's");
    assert!(spool.join("p_alice").is_dir(), "spooled apart");
    let _ = std::fs::remove_dir_all(&spool);
}

#[test]
fn project_webhook_settings_are_checked() {
    let spool = std::env::temp_dir();
    let half = r#"{"keys":[],"projects":[{"id":"p","webhook_url":"http://x/hook"}]}"#;
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        assert!(crate::project_webhooks::start(None, Some(half), &spool).is_err(), "url without secret");
        let default = format!(r#"{{"keys":[],"projects":[{{"id":"default","webhook_url":"http://x/hook","webhook_secret":"{ALICE}"}}]}}"#);
        assert!(crate::project_webhooks::start(None, Some(&default), &spool).is_err(), "the default project's comes from env");
        assert!(crate::project_webhooks::start(None, Some(&keys_json()), &spool).unwrap().is_empty(), "a plain list has no project settings");
    });
}
