//! Visibility, priority and publisher layer control.

mod support;

use std::time::Duration;

use serde_json::{json, Value};
use support::{engine_with_media, fast_config, Client, TestEngine};

fn rtp() -> Value {
    json!({ "codecs": [], "encodings": [{ "rid": "r0" }, { "rid": "r1" }, { "rid": "r2" }] })
}

fn sizes() -> Value {
    json!([{ "id": "r0", "width": 320, "height": 180 }, { "id": "r1", "width": 640, "height": 360 }, { "id": "r2", "width": 1280, "height": 720 }])
}

fn engine() -> (TestEngine, allez_media::fake::FakeEngine) {
    let mut config = fast_config();
    config.layer_hold = Duration::from_millis(300);
    engine_with_media(config)
}

/// Host publishes a simulcast camera; returns (host, track id).
async fn publisher(engine: &TestEngine, layers: Option<Value>) -> (Client, String) {
    let mut host = Client::connect(engine);
    host.join("r", "host", "host").await;
    let send = host.transport("send").await;
    let mut d = json!({ "transport_id": send, "kind": "video", "source": "camera", "rtp_parameters": rtp() });
    if let Some(layers) = layers {
        d["layers"] = layers;
    }
    let reply = host.ok("media.produce", d).await;
    (host, reply["track_id"].as_str().unwrap().to_owned())
}

/// A viewer subscribed (and resumed) to `track`; returns (viewer, consumer id).
async fn viewer(engine: &TestEngine, user: &str, track: &str) -> (Client, String) {
    let mut c = Client::connect(engine);
    c.join("r", user, "audience").await;
    c.ok("media.device", json!({ "rtp_capabilities": { "codecs": [{ "kind": "video" }] } })).await;
    let recv = c.transport("recv").await;
    let sub = c.ok("media.subscribe", json!({ "track_id": track, "transport_id": recv })).await;
    let consumer = sub["consumer_id"].as_str().unwrap().to_owned();
    c.ok("media.consumer_resume", json!({ "consumer_id": consumer })).await;
    (c, consumer)
}

async fn visibility(c: &mut Client, consumer: &str, visible: bool, size: Option<(u32, u32)>) {
    let mut d = json!({ "consumer_id": consumer, "visible": visible });
    if let Some((w, h)) = size {
        d["size"] = json!({ "w": w, "h": h });
    }
    c.ok("media.set_visibility", d).await;
}

async fn send_layers(host: &mut Client) -> String {
    host.event("media.send_layers").await["max_layer"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn hidden_tiles_get_no_video_and_size_picks_the_layer() {
    let (engine, media) = engine();
    let (_host, track) = publisher(&engine, Some(sizes())).await;
    let (mut v, consumer) = viewer(&engine, "v", &track).await;

    visibility(&mut v, &consumer, true, Some((160, 90))).await;
    assert_eq!(media.max_layer(&consumer), Some(0));
    let ev = v.event("subscription.layer").await;
    assert_eq!((ev["layer"].as_str(), ev["reason"].as_str()), (Some("r0"), Some("visibility")));

    visibility(&mut v, &consumer, false, None).await;
    assert!(media.consumer_paused(&consumer), "hidden: no video");
    let ev = v.event("subscription.layer").await;
    assert_eq!((ev["layer"].clone(), ev["reason"].as_str()), (Value::Null, Some("visibility")));

    visibility(&mut v, &consumer, true, Some((1280, 720))).await;
    assert!(!media.consumer_paused(&consumer));
    assert_eq!(media.max_layer(&consumer), Some(2));
}

#[tokio::test]
async fn hidden_before_resume_stays_paused_and_sizes_fall_back() {
    let (engine, media) = engine();
    let (_host, track) = publisher(&engine, None).await;
    let mut v = Client::connect(&engine);
    v.join("r", "v", "audience").await;
    v.ok("media.device", json!({ "rtp_capabilities": { "codecs": [{ "kind": "video" }] } })).await;
    let recv = v.transport("recv").await;
    let consumer = v.ok("media.subscribe", json!({ "track_id": track, "transport_id": recv })).await["consumer_id"].as_str().unwrap().to_owned();

    visibility(&mut v, &consumer, false, Some((640, 360))).await;
    v.ok("media.consumer_resume", json!({ "consumer_id": consumer })).await;
    assert!(!media.consumer_paused(&consumer), "never resumed, so nothing to pause");
    assert!(v.seen().await.iter().all(|t| t != "subscription.layer"), "no video while hidden");

    visibility(&mut v, &consumer, true, None).await;
    assert_eq!(media.max_layer(&consumer), Some(1), "fallback sides 320/640/1280: 640 covers a 640-wide tile");
}

#[tokio::test]
async fn stated_layer_sizes_are_validated_and_broadcast() {
    let (engine, _media) = engine();
    let (mut host, _track) = publisher(&engine, Some(sizes())).await;
    let mut v = Client::connect(&engine);
    let joined = v.join("r", "v", "audience").await;
    assert_eq!(joined["snapshot"]["tracks"][0]["layers"][2], json!({ "id": "r2", "width": 1280, "height": 720 }));

    let send = host.transport("send").await;
    for bad in [json!([{ "id": "r0", "width": 320, "height": 180 }]), json!([{ "id": "r0", "width": 640, "height": 360 }, { "id": "r1", "width": 320, "height": 180 }, { "id": "r2", "width": 1280, "height": 720 }])] {
        let d = json!({ "transport_id": send, "kind": "video", "source": "camera", "rtp_parameters": rtp(), "layers": bad });
        assert_eq!(host.error_code("media.produce", d).await, "bad_request");
    }
}

#[tokio::test]
async fn priority_defaults_to_normal_and_audio_ignores_visibility() {
    let (engine, media) = engine();
    let (_host, track) = publisher(&engine, None).await;
    let (mut v, consumer) = viewer(&engine, "v", &track).await;
    assert_eq!(media.priority(&consumer), 2);
    v.ok("media.set_preference", json!({ "consumer_id": consumer, "priority": "high" })).await;
    assert_eq!(media.priority(&consumer), 3);
    v.ok("media.set_preference", json!({ "consumer_id": consumer, "max_layer": "r1" })).await;
    assert_eq!((media.priority(&consumer), media.max_layer(&consumer)), (2, Some(1)), "each call replaces the whole preference");

    let mut host2 = Client::connect(&engine);
    host2.join("r", "co", "cohost").await;
    let send = host2.transport("send").await;
    let audio = host2.ok("media.produce", json!({ "transport_id": send, "kind": "audio", "source": "microphone", "rtp_parameters": { "codecs": [] } })).await;
    let recv = v.transport("recv").await;
    let ac = v.ok("media.subscribe", json!({ "track_id": audio["track_id"], "transport_id": recv })).await["consumer_id"].as_str().unwrap().to_owned();
    visibility(&mut v, &ac, false, None).await;
    assert!(!media.consumer_paused(&ac), "audio is never paused");
}

#[tokio::test]
async fn publisher_is_told_the_highest_wanted_layer() {
    let (engine, _media) = engine();
    let (mut host, track) = publisher(&engine, Some(sizes())).await;
    assert_eq!(send_layers(&mut host).await, "r0", "no viewers: r0 only");

    let (mut a, ca) = viewer(&engine, "a", &track).await;
    assert_eq!(send_layers(&mut host).await, "r2", "a full-size viewer: raised at once");
    let (mut b, cb) = viewer(&engine, "b", &track).await;
    visibility(&mut b, &cb, true, Some((160, 90))).await;
    visibility(&mut a, &ca, true, Some((640, 360))).await;
    assert_eq!(send_layers(&mut host).await, "r1", "max over viewers, after the hold");

    visibility(&mut a, &ca, false, None).await;
    assert_eq!(send_layers(&mut host).await, "r0", "the hidden viewer no longer counts");

    visibility(&mut a, &ca, true, Some((1280, 720))).await;
    assert_eq!(send_layers(&mut host).await, "r2");
    a.drop_socket();
    assert_eq!(send_layers(&mut host).await, "r0", "a dropped connection's wants are cleared");
}

#[tokio::test]
async fn a_brief_dip_does_not_lower_the_publisher() {
    let (engine, _media) = engine();
    let (mut host, track) = publisher(&engine, Some(sizes())).await;
    assert_eq!(send_layers(&mut host).await, "r0");
    let (mut a, ca) = viewer(&engine, "a", &track).await;
    assert_eq!(send_layers(&mut host).await, "r2");

    visibility(&mut a, &ca, true, Some((160, 90))).await;
    visibility(&mut a, &ca, true, Some((1280, 720))).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(host.seen().await.iter().all(|t| t != "media.send_layers"), "within the hold: no change");
}

#[tokio::test]
async fn a_dip_rise_dip_waits_a_full_hold_from_the_last_dip() {
    let (engine, _media) = engine();
    let (mut host, track) = publisher(&engine, Some(sizes())).await;
    assert_eq!(send_layers(&mut host).await, "r0");
    let (mut a, ca) = viewer(&engine, "a", &track).await;
    assert_eq!(send_layers(&mut host).await, "r2");

    visibility(&mut a, &ca, true, Some((160, 90))).await; // hold #1 starts (300 ms)
    tokio::time::sleep(Duration::from_millis(200)).await;
    visibility(&mut a, &ca, true, Some((1280, 720))).await; // cancels it
    visibility(&mut a, &ca, true, Some((160, 90))).await; // hold #2 starts
    tokio::time::sleep(Duration::from_millis(200)).await; // hold #1 would have fired
    assert!(host.seen().await.iter().all(|t| t != "media.send_layers"), "not lowered on the old timer");
    assert_eq!(send_layers(&mut host).await, "r0", "lowered after hold #2");
}

#[tokio::test]
async fn unsubscribing_lowers_the_publisher() {
    let (engine, _media) = engine();
    let (mut host, track) = publisher(&engine, Some(sizes())).await;
    assert_eq!(send_layers(&mut host).await, "r0");
    let (mut a, ca) = viewer(&engine, "a", &track).await;
    assert_eq!(send_layers(&mut host).await, "r2");
    a.ok("media.unsubscribe", json!({ "consumer_id": ca })).await;
    assert_eq!(send_layers(&mut host).await, "r0");
}
