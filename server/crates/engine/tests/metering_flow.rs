//! Metering: `usage.room` as a room ends, with
//! participant-minutes by tier, egress minutes and bytes out.

mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use allez_engine::egress::{EgressHook, EgressJob, EgressProcess, EgressRunner};
use allez_engine::events::{EventSink, Events};
use allez_engine::EngineConfig;
use allez_protocol as wire;
use serde_json::{json, Value};
use support::{engine_with_media, fast_config, Client};

#[derive(Debug, Default)]
struct Sink(Mutex<Vec<wire::WebhookEvent>>);

impl EventSink for Sink {
    fn send(&self, _project: &allez_domain::ProjectId, _session: &str, event: wire::WebhookEvent) {
        self.0.lock().unwrap().push(event);
    }
}

impl Sink {
    fn types(&self) -> Vec<String> {
        self.0.lock().unwrap().iter().map(|e| serde_json::to_value(e.r#type).unwrap().as_str().unwrap().to_owned()).collect()
    }

    fn data(&self, kind: &str) -> Value {
        let events = self.0.lock().unwrap();
        let e = events.iter().find(|e| serde_json::to_value(e.r#type).unwrap() == kind).unwrap_or_else(|| panic!("no {kind}"));
        serde_json::to_value(&e.data).unwrap()
    }
}

#[derive(Debug)]
struct Quiet;

impl EgressProcess for Quiet {}

#[derive(Debug)]
struct Runner;

impl EgressRunner for Runner {
    fn start(&self, _: &EgressJob, _: EgressHook) -> Result<Box<dyn EgressProcess>, String> {
        Ok(Box::new(Quiet))
    }

    fn playback_url(&self, _: &str) -> Option<String> {
        None
    }
}

async fn until(what: &str, f: impl Fn() -> bool) {
    for _ in 0..400 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never: {what}");
}

fn minutes(v: &Value) -> f64 {
    v.as_f64().unwrap()
}

#[tokio::test]
async fn a_room_reports_its_usage_as_it_ends() {
    let sink = Arc::new(Sink::default());
    let config = EngineConfig { events: Events { sink: Some(sink.clone()), app: "a".into(), usage: None, quality: None }, egress: Some(Arc::new(Runner)), ..fast_config() };
    let (engine, media) = engine_with_media(config);

    // 300 ms with one person and no media: data.
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    // Then a camera, a viewer and an HLS output, for 600 ms: video, two people.
    host.publish_camera().await;
    let mut viewer = Client::connect(&engine);
    viewer.join("r", "viewer", "audience").await;
    let recv = viewer.transport("recv").await;
    let egress = engine.egress_start("r", serde_json::from_value(json!({ "type": "hls" })).unwrap()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(600)).await;
    media.set_bytes_sent(&recv, 1_234_567);
    engine.egress_stop("r", &egress.egress_id).await.unwrap();
    engine.room_end("r").await.unwrap();
    until("usage", || sink.types().contains(&"room.ended".to_owned())).await;

    let types = sink.types();
    let (usage_at, ended_at) = (types.iter().position(|t| t == "usage.room").unwrap(), types.iter().position(|t| t == "room.ended").unwrap());
    assert!(usage_at < ended_at, "usage before the end: {types:?}");
    let usage = sink.data("usage.room");
    let p = &usage["participant_minutes"];
    let (video, audio, data) = (minutes(&p["video"]) * 60_000.0, minutes(&p["audio"]) * 60_000.0, minutes(&p["data"]) * 60_000.0);
    assert!((250.0..600.0).contains(&data), "one person, no media, ~300 ms: {data}");
    assert!((1_000.0..1_800.0).contains(&video), "two people with a camera, ~600 ms each: {video}");
    assert!(audio.abs() < f64::EPSILON, "{audio}");
    let egress_ms = minutes(&usage["egress_minutes"]) * 60_000.0;
    assert!((500.0..1_000.0).contains(&egress_ms), "{egress_ms}");
    assert_eq!(usage["bytes_out"], 1_234_567, "the viewer's last report, as the room ended");
}
