//! Connection quality: windows of each connection reach the sink
//! with the room's session, a dropped connection that comes back shows as
//! lost, and nothing is measured when nobody asks.

mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use allez_engine::events::{Events, Grade, QualitySample, QualitySink, Reason};
use allez_engine::{EngineConfig, LadderConfig, TrialConfig};
use allez_media::{LinkStats, StreamStats};
use serde_json::json;
use support::{engine_with_media, fast_config, Client};

type Told = (String, String, String, Vec<QualitySample>);

#[derive(Debug, Default)]
struct Sink(Mutex<Vec<Told>>);

impl QualitySink for Sink {
    fn quality(&self, project: &allez_domain::ProjectId, session: &str, user_id: &str, samples: Vec<QualitySample>) {
        self.0.lock().unwrap().push((project.to_string(), session.into(), user_id.into(), samples));
    }
}

impl Sink {
    fn of(&self, user: &str) -> Vec<QualitySample> {
        self.0.lock().unwrap().iter().filter(|t| t.2 == user).flat_map(|t| t.3.clone()).collect()
    }
}

async fn until(what: &str, f: impl Fn() -> bool) {
    for _ in 0..500 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never: {what}");
}

fn config(sink: &Arc<Sink>, every: Duration) -> EngineConfig {
    EngineConfig { events: Events { quality: Some(sink.clone()), ..Events::default() }, quality_every: every, ..fast_config() }
}

fn losing(packets: u64, lost: u64) -> LinkStats {
    LinkStats { rtt_ms: Some(30.0), cut: false, streams: vec![StreamStats { id: "1".into(), packets, lost, bytes: 1, jitter_ms: None }] }
}

#[tokio::test]
async fn windows_reach_the_sink_and_the_last_one_as_the_room_ends() {
    let sink = Arc::new(Sink::default());
    let (engine, media) = engine_with_media(config(&sink, Duration::from_millis(1_100)));
    let mut viewer = Client::connect(&engine);
    viewer.join("r", "viewer", "audience").await;
    let recv = viewer.transport("recv").await;
    let mut quiet = Client::connect(&engine);
    quiet.join("r", "quiet", "audience").await;
    media.set_link(&recv, losing(1_000, 100));
    tokio::time::sleep(Duration::from_millis(1_300)).await;
    assert!(sink.0.lock().unwrap().is_empty(), "several go together");
    media.set_link(&recv, losing(2_000, 100));
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    engine.room_end("r").await.unwrap();
    until("told", || !sink.of("viewer").is_empty()).await;
    let samples = sink.of("viewer");
    assert_eq!(samples[0].grade, Grade::Poor, "{samples:?}");
    assert_eq!(samples[0].reasons, [Reason::DownloadLoss], "the client receives on that transport");
    assert_eq!(samples[1].grade, Grade::Excellent);
    assert_eq!(samples[1].from_ms, samples[0].to_ms, "no gap");
    let told = sink.0.lock().unwrap().clone();
    assert!(told.iter().all(|t| t.0 == "default" && t.1.starts_with("rs_")), "{told:?}");
    assert!(sink.of("quiet").is_empty(), "no media, no verdict");
}

#[tokio::test]
async fn a_connection_that_comes_back_was_lost_meanwhile() {
    let sink = Arc::new(Sink::default());
    let (engine, _) = engine_with_media(EngineConfig { resume_grace: Duration::from_secs(5), ..config(&sink, Duration::from_secs(60)) });
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let (session, rev) = (host.session_id.clone(), host.rev);
    host.drop_socket();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(sink.of("host").is_empty(), "it may be gone for good");
    let mut back = Client::connect(&engine);
    back.join_with(support::token("r", "host", "host"), "d-host", Some((&session, rev))).await;
    until("told", || !sink.of("host").is_empty()).await;
    let samples = sink.of("host");
    assert_eq!((samples.len(), samples[0].grade), (1, Grade::Lost));
    let away = samples[0].to_ms - samples[0].from_ms;
    assert!((300..2_000).contains(&away), "{away} ms");
}

/// A viewer whose downlink fits no video, while the host's camera is on or
/// off. Returns how the windows were judged.
async fn starved(camera_on: bool) -> Vec<QualitySample> {
    let sink = Arc::new(Sink::default());
    let mut config = config(&sink, Duration::from_millis(1_100));
    config.silence_timeout = Duration::from_secs(30);
    let trial = TrialConfig { wait: Duration::from_secs(9), max_wait: Duration::from_secs(9), length: Duration::from_secs(1), judge_after: Duration::from_secs(1) };
    config.ladder = LadderConfig { enabled: true, tick: Duration::from_millis(50), down_hold: Duration::from_millis(100), up_hold: Duration::from_secs(9), trial };
    let (engine, media) = engine_with_media(config);
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let send = host.transport("send").await;
    let rtp = json!({ "codecs": [], "encodings": [{ "rid": "r0" }, { "rid": "r1" }] });
    let track = host.ok("media.produce", json!({ "transport_id": send, "kind": "video", "source": "camera", "rtp_parameters": rtp })).await["track_id"].as_str().unwrap().to_owned();
    let mut viewer = Client::connect(&engine);
    viewer.join("r", "viewer", "audience").await;
    viewer.ok("media.device", json!({ "rtp_capabilities": { "codecs": [{ "kind": "video" }] } })).await;
    let recv = viewer.transport("recv").await;
    let consumer = viewer.ok("media.subscribe", json!({ "track_id": track, "transport_id": recv })).await["consumer_id"].as_str().unwrap().to_owned();
    viewer.ok("media.consumer_resume", json!({ "consumer_id": consumer })).await;
    if !camera_on {
        host.ok("media.pause", json!({ "track_id": track })).await;
    }
    // mediasoup's starting value is ignored.
    assert!(media.set_bandwidth(&recv, 1_000_000));
    for _ in 0..70 {
        assert!(media.set_bandwidth(&recv, 20_000));
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    engine.room_end("r").await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    sink.of("viewer")
}

#[tokio::test]
async fn no_room_for_video_is_poor_only_while_there_is_video() {
    let (on, off) = tokio::join!(starved(true), starved(false));
    assert!(on.iter().skip(1).any(|s| s.grade == Grade::Poor && s.reasons == [Reason::Bandwidth] && s.down.is_none()), "{on:?}");
    assert!(off.iter().all(|s| s.grade == Grade::Excellent), "nobody misses a camera that is off: {off:?}");
}
