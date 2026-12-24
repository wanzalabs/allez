//! Basic session flows: publish/subscribe, leave vs drop, rules, reaping.

mod support;

use std::time::Duration;

use serde_json::json;
use support::{engine, fast_config, token, Client};

#[tokio::test]
async fn host_publishes_viewer_subscribes() {
    let engine = engine(fast_config());
    let mut host = Client::connect(&engine);
    let mut viewer = Client::connect(&engine);

    let joined = host.join("r1", "host", "host").await;
    assert_eq!(joined["self"]["role"], "host");
    assert_eq!(joined["session_id"].as_str().unwrap().len(), 32, "random 128-bit session id");
    let track_id = host.publish_camera().await;

    let joined = viewer.join("r1", "viewer", "audience").await;
    assert_eq!(joined["snapshot"]["tracks"].as_array().unwrap().len(), 1, "late joiner sees the existing track");
    assert_eq!(host.event("participant.joined").await["participant"]["user_id"], "viewer");

    viewer.ok("media.device", json!({ "rtp_capabilities": { "codecs": [{ "kind": "video" }] } })).await;
    let recv = viewer.transport("recv").await;
    let sub = viewer.ok("media.subscribe", json!({ "track_id": track_id, "transport_id": recv })).await;
    viewer.ok("media.consumer_resume", json!({ "consumer_id": sub["consumer_id"] })).await;
}

#[tokio::test]
async fn dropped_host_is_reconnecting_then_times_out() {
    let engine = engine(fast_config());
    let mut host = Client::connect(&engine);
    let mut viewer = Client::connect(&engine);
    host.join("r1", "host", "host").await;
    let track_id = host.publish_camera().await;
    viewer.join("r1", "viewer", "audience").await;

    host.drop_socket();
    assert_eq!(viewer.event("track.unpublished").await["track_id"], track_id.as_str());
    assert_eq!(viewer.event("participant.reconnecting").await["user_id"], "host");
    let left = viewer.event("participant.left").await;
    assert_eq!((left["user_id"].as_str(), left["reason"].as_str()), (Some("host"), Some("timeout")), "after the grace period");
}

#[tokio::test]
async fn explicit_leave_is_immediate() {
    let engine = engine(fast_config());
    let mut host = Client::connect(&engine);
    let mut viewer = Client::connect(&engine);
    host.join("r1", "host", "host").await;
    viewer.join("r1", "viewer", "audience").await;

    host.ok("room.leave", json!({})).await;
    assert_eq!(host.closed().await, 4000);
    let left = viewer.event("participant.left").await;
    assert_eq!(left["reason"], "leave");
    assert!(!viewer.seen().await.contains(&"participant.reconnecting".to_owned()));
}

#[tokio::test]
async fn rules_are_enforced_server_side() {
    let engine = engine(fast_config());
    let mut c = Client::connect(&engine);
    assert_eq!(c.error_code("media.capabilities", json!({})).await, "unauthorized", "join first");

    let mut bad = Client::connect(&engine);
    let (kind, reply) = bad.join_with(format!("{}x", token("r2", "eve", "host")), "d-1", None).await;
    assert_eq!((kind.as_str(), reply["code"].as_str()), ("error", Some("unauthorized")));

    c.join("r2", "aud", "audience").await;
    let send = c.transport("send").await;
    let code = c.error_code("media.produce", json!({ "transport_id": send, "kind": "video", "source": "camera", "rtp_parameters": { "codecs": [] } })).await;
    assert_eq!(code, "forbidden", "audience cannot publish video");
    assert_eq!(c.error_code("media.subscribe", json!({ "track_id": "nope", "transport_id": send })).await, "bad_request", "media.device first");
    c.ok("media.device", json!({ "rtp_capabilities": { "codecs": [] } })).await;
    assert_eq!(c.error_code("media.subscribe", json!({ "track_id": "nope", "transport_id": send })).await, "not_found");
    assert_eq!(c.error_code("transport.restart_ice", json!({ "transport_id": "x" })).await, "bad_request", "not implemented yet");
    assert_eq!(c.error_code("room.explode", json!({})).await, "bad_request", "unknown type");
    let (kind, pong) = c.request("ping", json!({ "t0": 5 })).await;
    assert_eq!((kind.as_str(), pong["t0"].as_i64()), ("pong", Some(5)));
}

#[tokio::test]
async fn other_device_conflicts_and_empty_rooms_are_reaped() {
    let engine = engine(fast_config());
    let mut a = Client::connect(&engine);
    a.join("r3", "same", "audience").await;
    let mut b = Client::connect(&engine);
    let (kind, reply) = b.join_with(token("r3", "same", "audience"), "another-device", None).await;
    assert_eq!((kind.as_str(), reply["code"].as_str()), ("error", Some("conflict")));

    assert_eq!(engine.room_count().await, 1);
    a.drop_socket();
    drop(b);
    tokio::time::sleep(Duration::from_millis(900)).await; // grace (300) + empty timeout (200) + slack
    assert_eq!(engine.room_count().await, 0, "room closed once empty");
}

#[tokio::test]
async fn transports_carry_turn_relays_with_fresh_credentials() {
    let mut config = support::fast_config();
    config.turn = Some(allez_engine::TurnConfig { urls: vec!["turn:relay.example:3478?transport=udp".into()], secret: b"s3cret".to_vec(), ttl: std::time::Duration::from_secs(600) });
    let engine = support::engine(config);
    let mut c = support::Client::connect(&engine);
    c.join("r", "u", "host").await;
    let t = c.ok("transport.create", serde_json::json!({ "direction": "send" })).await;
    let ice = &t["ice_servers"][0];
    assert_eq!(ice["urls"][0], "turn:relay.example:3478?transport=udp");
    let username = ice["username"].as_str().unwrap();
    let id = username.split(':').nth(1).unwrap_or_default();
    assert!(id.len() == 16 && id.chars().all(|c| c.is_ascii_hexdigit()), "expiry:random id, no user id: {username}");
    assert_eq!(ice["credential"].as_str().unwrap(), allez_auth::turn_credential(b"s3cret", username));
    let second = c.ok("transport.create", serde_json::json!({ "direction": "recv" })).await;
    assert_ne!(second["ice_servers"][0]["username"], ice["username"], "fresh per transport");

    let mut none = support::Client::connect(&support::engine(support::fast_config()));
    none.join("r", "u", "host").await;
    assert_eq!(none.ok("transport.create", serde_json::json!({ "direction": "send" })).await["ice_servers"], serde_json::json!([]));
}

#[tokio::test]
async fn another_protocol_version_is_told_so_and_closed() {
    let engine = engine(fast_config());
    let mut viewer = Client::connect(&engine);
    viewer.join("r1", "viewer", "audience").await;
    let mut newer = Client::connect(&engine);
    newer.join("r1", "newer", "audience").await;
    newer.send_raw(&json!({ "v": 1, "t": "ping", "id": "x-1", "ts": 1, "d": { "t0": 1 } })).await;
    let mut reply = newer.next_frame().await;
    while reply["re"] != "x-1" {
        reply = newer.next_frame().await;
    }
    assert_eq!((reply["t"].as_str(), reply["d"]["code"].as_str()), (Some("error"), Some("unsupported_version")));
    assert_eq!(newer.closed().await, 4400);
    assert_eq!(viewer.event("participant.reconnecting").await["user_id"], "newer", "and doesn't stay as if connected");
}
