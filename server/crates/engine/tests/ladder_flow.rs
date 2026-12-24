//! The bandwidth ladder over real sessions.

mod support;

use std::time::Duration;

use allez_engine::{LadderConfig, TrialConfig};
use allez_media::fake::FakeEngine;
use serde_json::{json, Value};
use support::{engine_with_media, fast_config, Client, TestEngine};

fn engine() -> (TestEngine, FakeEngine) {
    let mut config = fast_config();
    config.layer_hold = Duration::from_millis(100);
    config.silence_timeout = Duration::from_secs(30); // tests wait for rate samples
    let trial = TrialConfig { wait: Duration::from_millis(500), max_wait: Duration::from_secs(4), length: Duration::from_millis(300), judge_after: Duration::from_millis(200) };
    config.ladder = LadderConfig { enabled: true, tick: Duration::from_millis(50), down_hold: Duration::from_millis(150), up_hold: Duration::from_millis(400), trial };
    engine_with_media(config)
}

fn rtp() -> Value {
    json!({ "codecs": [], "encodings": [{ "rid": "r0" }, { "rid": "r1" }, { "rid": "r2" }] })
}

/// `user` publishes a simulcast camera measured at 100 k / 250 k / 600 k.
async fn publish(engine: &TestEngine, media: &FakeEngine, user: &str, role: &str) -> (Client, String) {
    let mut c = Client::connect(engine);
    c.join("r", user, role).await;
    let send = c.transport("send").await;
    let track = c.ok("media.produce", json!({ "transport_id": send, "kind": "video", "source": "camera", "rtp_parameters": rtp() })).await["track_id"].as_str().unwrap().to_owned();
    media.set_layer_bitrates(&track, vec![100_000, 250_000, 600_000]);
    (c, track)
}

/// A viewer subscribed (and resumed); returns (viewer, recv transport, consumer).
async fn viewer(engine: &TestEngine, track: &str) -> (Client, String, String) {
    let mut c = Client::connect(engine);
    c.join("r", "v", "audience").await;
    c.ok("media.device", json!({ "rtp_capabilities": { "codecs": [{ "kind": "video" }] } })).await;
    let recv = c.transport("recv").await;
    let consumer = subscribe(&mut c, &recv, track).await;
    (c, recv, consumer)
}

async fn subscribe(c: &mut Client, recv: &str, track: &str) -> String {
    let consumer = c.ok("media.subscribe", json!({ "track_id": track, "transport_id": recv })).await["consumer_id"].as_str().unwrap().to_owned();
    c.ok("media.consumer_resume", json!({ "consumer_id": consumer })).await;
    consumer
}

/// Feed `bps` for `ms` (the ladder ticks every 50 ms).
async fn estimate(media: &FakeEngine, transport: &str, bps: u64, ms: u64) {
    for _ in 0..ms / 50 {
        assert!(media.set_bandwidth(transport, bps), "the session watches its recv transport");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn level(c: &mut Client) -> i64 {
    c.event("subscription.level").await["level"].as_i64().unwrap()
}

/// Wait until the viewer is told `want` (L4 trials may come in between).
async fn reaches(c: &mut Client, want: i64) -> bool {
    for _ in 0..10 {
        if level(c).await == want {
            return true;
        }
    }
    false
}

#[tokio::test]
async fn levels_follow_the_estimate_down_and_back() {
    let (engine, media) = engine();
    let (mut host, track) = publish(&engine, &media, "host", "host").await;
    let (mut v, recv, consumer) = viewer(&engine, &track).await;
    tokio::time::sleep(Duration::from_millis(2200)).await; // let the room sample the rates
    estimate(&media, &recv, 1_000_000, 100).await; // mediasoup's starting value: ignored

    estimate(&media, &recv, 200_000, 500).await;
    assert_eq!(media.max_layer(&consumer), Some(2), "r0 fits: no cap, mediasoup picks the layer");
    let _ = &mut host;

    estimate(&media, &recv, 50_000, 500).await;
    assert_eq!(level(&mut v).await, 4, "even r0 doesn't fit: no video");
    assert!(media.consumer_paused(&consumer));
    let mut stopped = None;
    for _ in 0..10 {
        let ev = v.event("subscription.layer").await;
        if ev["layer"].is_null() {
            stopped = Some(ev);
            break;
        }
    }
    assert_eq!(stopped.and_then(|e| e["reason"].as_str().map(str::to_owned)).as_deref(), Some("bandwidth"));

    estimate(&media, &recv, 2_000_000, 600).await;
    assert!(reaches(&mut v, 0).await, "back after the up-hold, straight to L0");
    assert!(!media.consumer_paused(&consumer));
    assert_eq!(media.max_layer(&consumer), Some(2));
}

#[tokio::test]
async fn data_saver_applies_at_once_and_new_subscriptions_follow_the_level() {
    let (engine, media) = engine();
    let (_host, track) = publish(&engine, &media, "host", "host").await;
    let (mut v, recv, consumer) = viewer(&engine, &track).await;

    v.ok("media.set_data_saver", json!({ "max_level": 2 })).await;
    assert_eq!(level(&mut v).await, 2, "no hold");
    assert_eq!(media.max_layer(&consumer), Some(0));
    v.ok("media.set_data_saver", json!({ "max_level": 3 })).await;
    assert_eq!(level(&mut v).await, 4, "L3 acts as L4 for now");

    // A track subscribed while at L4 gets no video from the start.
    let (_co, second) = publish(&engine, &media, "co", "cohost").await;
    let c2 = subscribe(&mut v, &recv, &second).await;
    assert!(!media.forwarding(&c2), "never forwarded");

    v.ok("media.set_data_saver", json!({ "max_level": 0 })).await;
    assert_eq!(level(&mut v).await, 0);
    assert!(media.forwarding(&consumer) && media.forwarding(&c2));
}

#[tokio::test]
async fn a_switched_off_ladder_never_moves() {
    let (_, media) = engine();
    let mut config = fast_config();
    config.ladder = LadderConfig { enabled: false, tick: Duration::from_millis(50), ..LadderConfig::default() };
    let engine = Engine::new(media.clone(), allez_auth::Hs256::new(support::SECRET).unwrap(), config);
    let (_host, track) = publish(&engine, &media, "host", "host").await;
    let (mut v, recv, consumer) = viewer(&engine, &track).await;
    estimate(&media, &recv, 1_000_000, 100).await;
    estimate(&media, &recv, 50_000, 500).await;
    assert!(!media.consumer_paused(&consumer));
    assert!(v.seen().await.iter().all(|t| t != "subscription.level"));
}

use allez_engine::Engine;

#[tokio::test]
async fn a_viewer_stuck_low_gets_a_trial_one_layer_up() {
    let (engine, media) = engine();
    let (_host, track) = publish(&engine, &media, "host", "host").await;
    let (_v, recv, consumer) = viewer(&engine, &track).await;
    // r1/r2 are measured once sent for 4 s, at the next 2 s sample.
    tokio::time::sleep(Duration::from_millis(6500)).await;
    estimate(&media, &recv, 1_000_000, 100).await; // the starting value
    assert!(media.switch_layer(&consumer, Some(0)), "mediasoup forwards r0");
    // Flat at 150 k: stuck for the 500 ms wait, then a trial.
    estimate(&media, &recv, 150_000, 700).await;
    let floors = media.floors(&recv);
    // (150 k - 100 k + 250 k) × 1.15
    assert_eq!(floors.first(), Some(&345_000), "floor for one layer more");
    assert_eq!(media.max_layer(&consumer), Some(1), "capped at r1 during the trial");
    estimate(&media, &recv, 150_000, 400).await;
    assert_eq!(media.floors(&recv).get(1), Some(&0), "floor removed after the trial");
    assert_eq!(media.max_layer(&consumer), Some(2), "trial cap gone");
    media.switch_layer(&consumer, Some(0)); // the link can't take it: back to r0
    // It didn't hold: the next trial waits twice as long (1 s).
    estimate(&media, &recv, 150_000, 550).await;
    assert_eq!(media.floors(&recv).len(), 2, "no trial within the doubled wait");
    estimate(&media, &recv, 150_000, 1000).await;
    assert!(media.floors(&recv).len() >= 3, "then the next trial");
}

#[tokio::test]
async fn data_only_pauses_audio_too() {
    let (engine, media) = engine();
    let (mut host, video) = publish(&engine, &media, "host", "host").await;
    let send = host.transport("send").await;
    let audio = host.ok("media.produce", json!({ "transport_id": send, "kind": "audio", "source": "microphone", "rtp_parameters": { "codecs": [] } })).await["track_id"].as_str().unwrap().to_owned();
    let (mut v, recv, video_consumer) = viewer(&engine, &video).await;
    let audio_consumer = subscribe(&mut v, &recv, &audio).await;
    assert!(media.forwarding(&audio_consumer) && media.forwarding(&video_consumer));

    v.ok("media.set_data_saver", json!({ "max_level": 4 })).await;
    assert!(reaches(&mut v, 4).await);
    assert!(media.forwarding(&audio_consumer), "L4: audio stays");
    assert!(!media.forwarding(&video_consumer));

    v.ok("media.set_data_saver", json!({ "max_level": 5 })).await;
    assert!(reaches(&mut v, 5).await);
    assert!(!media.forwarding(&audio_consumer), "L5: data only");

    v.ok("media.set_data_saver", json!({ "max_level": 0 })).await;
    assert!(reaches(&mut v, 0).await);
    assert!(media.forwarding(&audio_consumer) && media.forwarding(&video_consumer));
}
