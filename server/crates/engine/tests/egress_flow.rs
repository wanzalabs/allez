//! Egress in the room: source choice, taps, top-layer pinning,
//! following republishes, crashes and stop, with a fake runner.

mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use allez_engine::egress::{EgressHook, EgressJob, EgressProcess, EgressRunner, ProcessEvent};
use allez_engine::EngineConfig;
use allez_protocol as wire;
use serde_json::{json, Value};
use support::{fast_config, Client, SECRET};

#[derive(Debug)]
struct FakeProcess(Arc<Mutex<Vec<bool>>>, usize);

impl EgressProcess for FakeProcess {}

impl Drop for FakeProcess {
    fn drop(&mut self) {
        self.0.lock().unwrap()[self.1] = false;
    }
}

/// Records jobs; keeps each one's exit hook so tests can crash it.
#[derive(Default)]
struct FakeRunner {
    jobs: Mutex<Vec<EgressJob>>,
    running: Arc<Mutex<Vec<bool>>>,
    hooks: Mutex<Vec<Option<EgressHook>>>,
}


impl std::fmt::Debug for FakeRunner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FakeRunner")
    }
}

impl EgressRunner for FakeRunner {
    fn start(&self, job: &EgressJob, events: EgressHook) -> Result<Box<dyn EgressProcess>, String> {
        self.jobs.lock().unwrap().push(job.clone());
        self.hooks.lock().unwrap().push(Some(events));
        let mut running = self.running.lock().unwrap();
        running.push(true);
        Ok(Box::new(FakeProcess(self.running.clone(), running.len() - 1)))
    }

    fn playback_url(&self, egress_id: &str) -> Option<String> {
        Some(format!("/hls/{egress_id}/index.m3u8"))
    }
}

impl FakeRunner {
    fn jobs(&self) -> Vec<EgressJob> {
        self.jobs.lock().unwrap().clone()
    }

    fn running(&self) -> Vec<bool> {
        self.running.lock().unwrap().clone()
    }

    fn crash(&self, n: usize) {
        let hook = self.hooks.lock().unwrap()[n].take().unwrap();
        hook(ProcessEvent::Exited { code: Some(1), detail: "Connection refused".into() });
    }
}

type Engine = allez_engine::Engine<allez_media::fake::FakeEngine, allez_auth::Hs256>;

fn setup() -> (Engine, allez_media::fake::FakeEngine, Arc<FakeRunner>) {
    let runner = Arc::new(FakeRunner::default());
    let media = allez_media::fake::FakeEngine::default();
    let config = EngineConfig { egress: Some(runner.clone()), ..fast_config() };
    (allez_engine::Engine::new(media.clone(), allez_auth::Hs256::new(SECRET).unwrap(), config), media, runner)
}

fn hls() -> wire::EgressStartRequest {
    serde_json::from_value(json!({ "type": "hls" })).unwrap()
}

async fn produce(c: &mut Client, kind: &str, source: &str) -> String {
    let send = c.transport("send").await;
    let rtp = if kind == "video" {
        json!({ "codecs": [], "encodings": [{ "rid": "r0" }, { "rid": "r1" }, { "rid": "r2" }] })
    } else {
        json!({ "codecs": [] })
    };
    c.ok("media.produce", json!({ "transport_id": send, "kind": kind, "source": source, "rtp_parameters": rtp })).await["track_id"].as_str().unwrap().to_owned()
}

/// Until `f` holds (the room works after each command).
async fn until(what: &str, f: impl Fn() -> bool) {
    for _ in 0..800 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never: {what}");
}

fn status(e: &wire::Egress) -> Value {
    serde_json::to_value(e.status).unwrap()
}

#[tokio::test]
async fn refused_without_a_runner_a_room_or_for_other_types() {
    let (engine, _, _) = setup();
    assert!(matches!(engine.egress_start("r", hls()).await, Err(allez_engine::EngineError::NotFound(_))), "not live");
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let rtmp = serde_json::from_value(json!({ "type": "rtmp" })).unwrap();
    assert!(matches!(engine.egress_start("r", rtmp).await, Err(allez_engine::EngineError::BadRequest(_))), "rtmp needs a url");
    let http = serde_json::from_value(json!({ "type": "rtmp", "rtmp_url": "http://x/y" })).unwrap();
    assert!(matches!(engine.egress_start("r", http).await, Err(allez_engine::EngineError::BadRequest(_))));
    let pip = serde_json::from_value(json!({ "type": "composite", "layout": "pip" })).unwrap();
    assert!(matches!(engine.egress_start("r", pip).await, Err(allez_engine::EngineError::BadRequest(_))), "grid only");

    let plain = support::engine(fast_config());
    let mut host = Client::connect(&plain);
    host.join("r", "host", "host").await;
    assert!(matches!(plain.egress_start("r", hls()).await, Err(allez_engine::EngineError::NotImplemented(_))), "no runner");
}

#[tokio::test]
async fn follows_the_host_taps_at_the_top_layer_and_restarts_on_changes() {
    let (engine, media, runner) = setup();
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let mut viewer = Client::connect(&engine);
    viewer.join("r", "viewer", "audience").await;

    let started = engine.egress_start("r", hls()).await.unwrap();
    assert_eq!((status(&started), started.playback_url.clone()), (json!("starting"), Some(format!("/hls/{}/index.m3u8", started.egress_id))));
    assert_eq!(host.event("egress.updated").await["status"], "starting", "the host may record");
    assert!(!viewer.seen().await.contains(&"egress.updated".to_owned()), "the audience may not");

    // A camera: tapped, the runner started, then the tap resumed with a keyframe.
    let camera = produce(&mut host, "video", "camera").await;
    until("a job", || runner.jobs().len() == 1).await;
    let job = &runner.jobs()[0];
    assert!(job.video && !job.audio && job.sdp.contains("m=video") && job.restart == 0);
    assert_eq!(host.event("media.send_layers").await["max_layer"], "r0", "published with no viewer");
    let send_layers = host.event("media.send_layers").await;
    assert_eq!((send_layers["track_id"].as_str(), send_layers["max_layer"].as_str()), (Some(camera.as_str()), Some("r2")), "the tap holds the top layer with no viewer");
    until("tap resumed", || media.taps().first().is_some_and(|t| t.resumed && t.key_frames >= 1)).await;
    assert_eq!(host.event("egress.updated").await["status"], "active");

    // A microphone joins: restarted with audio, the old process stopped.
    produce(&mut host, "audio", "microphone").await;
    until("a second job", || runner.jobs().len() == 2).await;
    let job = &runner.jobs()[1];
    assert!(job.audio && job.sdp.contains("m=audio") && job.restart == 1);
    assert_eq!(runner.running(), [false, true]);

    // The camera is republished under a new id: re-tapped.
    host.ok("media.unpublish", json!({ "track_id": camera })).await;
    let camera2 = produce(&mut host, "video", "camera").await;
    until("re-tapped", || media.taps().iter().any(|t| t.track_id == camera2)).await;
    until("third job running", || runner.running().last() == Some(&true) && runner.jobs().len() >= 3).await;

    // Stop: complete, nothing running, every tap closed.
    let stopped = engine.egress_stop("r", &started.egress_id).await.unwrap();
    assert_eq!(status(&stopped), json!("complete"));
    assert!(stopped.ended_at.is_some());
    assert!(runner.running().iter().all(|r| !r));
    assert!(!media.taps().last().unwrap().closed, "the last taps keep sending while the output finishes");
    assert_eq!(engine.egress_list("r").await.unwrap().len(), 1);
    until("taps closed", || media.taps().iter().all(|t| t.closed)).await;
}

#[tokio::test]
async fn a_crashing_process_restarts_then_fails() {
    let (engine, _media, runner) = setup();
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    produce(&mut host, "video", "camera").await;
    let e = engine.egress_start("r", hls()).await.unwrap();
    for n in 0..=5 {
        until("running", || runner.jobs().len() == n + 1).await;
        runner.crash(n);
    }
    until("six starts", || runner.jobs().len() == 6).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    let now = engine.egress_get("r", &e.egress_id).await.unwrap();
    assert_eq!(status(&now), json!("failed"));
    let error = now.error.unwrap();
    assert!(error.contains("kept exiting") && error.contains("Connection refused"), "{error}");
    assert_eq!(runner.jobs().len(), 6, "no seventh start");
}

#[tokio::test]
async fn rtmp_pushes_the_same_source_to_its_url() {
    let (engine, _media, runner) = setup();
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    produce(&mut host, "video", "camera").await;
    let request = serde_json::from_value(json!({ "type": "rtmp", "rtmp_url": "rtmps://live.example/app/key" })).unwrap();
    let e = engine.egress_start("r", request).await.unwrap();
    assert_eq!((serde_json::to_value(e.r#type).unwrap(), e.playback_url), (json!("rtmp"), None), "nothing to play here");
    until("a job", || runner.jobs().len() == 1).await;
    assert_eq!(runner.jobs()[0].target, allez_engine::egress::EgressTarget::Rtmp("rtmps://live.example/app/key".into()));
}
