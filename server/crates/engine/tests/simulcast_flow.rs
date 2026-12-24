//! Simulcast over real sessions.

mod support;

use serde_json::{json, Value};
use support::{engine_with_media, fast_config, Client};

fn simulcast_rtp() -> Value {
    json!({ "codecs": [], "encodings": [
        { "rid": "r0", "maxBitrate": 150_000 },
        { "rid": "r1", "maxBitrate": 500_000 },
        { "rid": "r2", "maxBitrate": 2_000_000 },
    ] })
}

async fn produce(c: &mut Client, source: &str, rtp: Value) -> (String, Value) {
    let send = c.transport("send").await;
    c.request("media.produce", json!({ "transport_id": send, "kind": "video", "source": source, "rtp_parameters": rtp })).await
}

/// Subscribe `c` to `track`; returns the consumer id.
async fn subscribe(c: &mut Client, track: &str) -> String {
    c.ok("media.device", json!({ "rtp_capabilities": { "codecs": [{ "kind": "video" }] } })).await;
    let recv = c.transport("recv").await;
    let sub = c.ok("media.subscribe", json!({ "track_id": track, "transport_id": recv })).await;
    sub["consumer_id"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn layers_are_offered_validated_and_broadcast() {
    let (engine, _media) = engine_with_media(fast_config());
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let mut viewer = Client::connect(&engine);
    viewer.join("r", "viewer", "audience").await;

    let (kind, reply) = produce(&mut host, "camera", simulcast_rtp()).await;
    assert_eq!(kind, "ok", "{reply}");
    let layers = viewer.event("track.published").await["track"]["layers"].clone();
    assert_eq!(layers, json!([
        { "id": "r0", "max_bitrate_bps": 150_000 },
        { "id": "r1", "max_bitrate_bps": 500_000 },
        { "id": "r2", "max_bitrate_bps": 2_000_000 },
    ]));

    let mut late = Client::connect(&engine);
    let joined = late.join("r", "late", "audience").await;
    assert_eq!(joined["snapshot"]["tracks"][0]["layers"].as_array().map(Vec::len), Some(3), "snapshots carry layers");

    let (_, single) = produce(&mut host, "camera", json!({ "codecs": [], "encodings": [{ "ssrc": 1 }] })).await;
    let published = viewer.event("track.published").await;
    assert!(published["track"].get("layers").is_none(), "single stream: no layers ({single})");

    let (kind, reply) = produce(&mut host, "screen", simulcast_rtp()).await;
    assert_eq!((kind.as_str(), reply["code"].as_str()), ("error", Some("bad_request")), "camera only: {reply}");
    let (kind, reply) = produce(&mut host, "camera", json!({ "codecs": [], "encodings": [{ "rid": "r1" }, { "rid": "r0" }] })).await;
    assert_eq!((kind.as_str(), reply["code"].as_str()), ("error", Some("bad_request")), "rids in order: {reply}");
}

#[tokio::test]
async fn preference_caps_the_layer_and_changes_are_reported() {
    let (engine, media) = engine_with_media(fast_config());
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let (_, reply) = produce(&mut host, "camera", simulcast_rtp()).await;
    let track = reply["track_id"].as_str().unwrap().to_owned();
    let mut viewer = Client::connect(&engine);
    viewer.join("r", "viewer", "audience").await;
    let consumer = subscribe(&mut viewer, &track).await;

    viewer.ok("media.set_preference", json!({ "consumer_id": consumer, "max_layer": "r0" })).await;
    assert_eq!(media.max_layer(&consumer), Some(0));
    let ev = viewer.event("subscription.layer").await;
    assert_eq!((ev["consumer_id"].as_str(), ev["layer"].as_str(), ev["reason"].as_str()), (Some(consumer.as_str()), Some("r0"), Some("preference")));

    // Bursts are debounced to the latest layer.
    for layer in [Some(1), None, Some(1)] {
        assert!(media.switch_layer(&consumer, layer));
    }
    let ev = viewer.event("subscription.layer").await;
    assert_eq!((ev["layer"].as_str(), ev["reason"].as_str()), (Some("r1"), Some("bandwidth")));
    assert!(!viewer.seen().await.contains(&"subscription.layer".to_owned()), "one event per burst");

    media.switch_layer(&consumer, None);
    let ev = viewer.event("subscription.layer").await;
    assert_eq!((ev["layer"].clone(), ev["reason"].as_str()), (Value::Null, Some("publisher")));

    viewer.ok("media.set_preference", json!({ "consumer_id": consumer })).await;
    assert_eq!(media.max_layer(&consumer), Some(2), "no cap = the top layer");
}

#[tokio::test]
async fn preference_edge_cases() {
    let (engine, media) = engine_with_media(fast_config());
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let (_, reply) = produce(&mut host, "camera", json!({ "codecs": [] })).await;
    let single = reply["track_id"].as_str().unwrap().to_owned();
    let mut viewer = Client::connect(&engine);
    viewer.join("r", "viewer", "audience").await;
    let consumer = subscribe(&mut viewer, &single).await;

    viewer.ok("media.set_preference", json!({ "consumer_id": consumer, "max_layer": "r0" })).await;
    assert_eq!(media.max_layer(&consumer), None, "single stream: ok, no effect");
    assert_eq!(viewer.error_code("media.set_preference", json!({ "consumer_id": "nope", "max_layer": "r0" })).await, "not_found");
    assert_eq!(viewer.error_code("media.consumer_resume", json!({ "consumer_id": "nope" })).await, "not_found", "same code");
}
