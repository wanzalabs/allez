//! The session inspector's data: room state, timeline, stats.

mod support;

use std::time::Duration;

use allez_media::SpeakerUpdate;
use serde_json::{json, Value};
use support::{engine_with_media, fast_config, Client};

fn kinds(room: &Value) -> Vec<String> {
    room["timeline"].as_array().unwrap().iter().map(|e| e["kind"].as_str().unwrap().to_owned()).collect()
}

fn report(track: &str, freezes: i64) -> Value {
    json!({ "level": 0, "transports": [{ "transport_id": "t", "rtt_ms": 42.0, "bytes_sent": 1, "bytes_received": 2 }], "tracks": [{ "track_id": track, "direction": "in", "fps": 29.5, "freeze_count": freezes }] })
}

#[tokio::test]
async fn a_room_shows_people_tracks_timeline_and_stats() {
    let (engine, media) = engine_with_media(fast_config());
    assert!(engine.inspect_room("r").await.is_none(), "not live: nothing, and nothing started");
    assert_eq!(engine.inspect_rooms().await, Vec::<Value>::new());

    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let mut viewer = Client::connect(&engine);
    viewer.join("r", "viewer", "audience").await;
    let camera = host.publish_camera().await;
    let send = host.transport("send").await;
    let mic = host.ok("media.produce", json!({ "transport_id": send, "kind": "audio", "source": "microphone", "rtp_parameters": { "codecs": [] } })).await["track_id"].as_str().unwrap().to_owned();
    viewer.event("track.published").await;

    viewer.ok("stats.report", report(&camera, 0)).await;
    tokio::time::sleep(Duration::from_millis(2100)).await;
    viewer.ok("stats.report", report(&camera, 2)).await;
    // Over the limit (1 per 2 s): refused, the latest stays.
    assert_eq!(viewer.error_code("stats.report", report(&camera, 9)).await, "rate_limited");
    while !media.speakers(SpeakerUpdate::Dominant(mic.clone())) {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    let rooms = engine.inspect_rooms().await;
    assert_eq!(rooms, vec![json!({ "project": "default", "room": "r", "participants": 2, "tracks": 2 })]);
    let room = engine.inspect_room("r").await.unwrap();
    let people: Vec<&str> = room["participants"].as_array().unwrap().iter().map(|p| p["user_id"].as_str().unwrap()).collect();
    assert_eq!(people, ["host", "viewer"]);
    let stats = &room["participants"][1]["stats"]["report"];
    assert_eq!((stats["transports"][0]["rtt_ms"].as_f64(), stats["tracks"][0]["freeze_count"].as_i64()), (Some(42.0), Some(2)), "the latest allowed report");
    assert!(room["participants"][0]["stats"].is_null(), "the host sent none");
    assert_eq!(room["tracks"][0]["owner"], "host");
    assert_eq!(room["speakers"]["dominant"], "host");

    let seen = kinds(&room);
    for want in ["participant.joined", "track.published", "freeze", "speakers.dominant"] {
        assert!(seen.iter().any(|k| k == want), "{want} on the timeline: {seen:?}");
    }
    let freeze = room["timeline"].as_array().unwrap().iter().find(|e| e["kind"] == "freeze").unwrap();
    assert_eq!((freeze["user"].as_str(), freeze["detail"]["new"].as_i64()), (Some("viewer"), Some(2)));

    viewer.ok("room.leave", json!({})).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    let room = engine.inspect_room("r").await.unwrap();
    assert_eq!(room["participants"].as_array().unwrap().len(), 1);
    assert!(kinds(&room).iter().any(|k| k == "participant.left"));
}
