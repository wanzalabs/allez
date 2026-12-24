//! Composite egress tests: a fake runner that records jobs and process
//! states, and the helpers the composite and restream flows share.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use allez_engine::egress::{EgressHook, EgressJob, EgressProcess, EgressRunner, EgressStore, ProcessEvent, SavedFile};
use allez_engine::EngineConfig;
use allez_protocol as wire;
use serde_json::{json, Value};

use super::{fast_config, Client, SECRET};

pub type States = Arc<Mutex<Vec<&'static str>>>;

#[derive(Debug)]
pub struct Proc(States, usize);

impl EgressProcess for Proc {
    fn finish(self: Box<Self>) {
        self.0.lock().unwrap()[self.1] = "finished";
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        let mut states = self.0.lock().unwrap();
        if states[self.1] == "running" {
            states[self.1] = "dropped";
        }
    }
}

#[derive(Debug, Default)]
pub struct Written {
    pub data: Mutex<Vec<String>>,
    pub manifest: Mutex<String>,
}

#[derive(Debug)]
pub struct Store(Arc<Written>);

impl EgressStore for Store {
    fn data(&self, line: String) -> bool {
        self.0.data.lock().unwrap().push(line);
        true
    }

    fn manifest(&self, json: String) {
        *self.0.manifest.lock().unwrap() = json;
    }
}

/// A join request: (parts, name, duration, hook).
pub type Join = (Vec<String>, String, u64, Arc<EgressHook>);

#[derive(Default)]
pub struct Runner {
    pub jobs: Mutex<Vec<EgressJob>>,
    pub hooks: Mutex<Vec<Arc<EgressHook>>>,
    pub states: States,
    pub stores: Mutex<HashMap<String, Arc<Written>>>,
    pub joins: Mutex<Vec<Join>>,
}

impl std::fmt::Debug for Runner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Runner")
    }
}

impl EgressRunner for Runner {
    fn start(&self, job: &EgressJob, events: EgressHook) -> Result<Box<dyn EgressProcess>, String> {
        self.jobs.lock().unwrap().push(job.clone());
        self.hooks.lock().unwrap().push(Arc::new(events));
        let mut states = self.states.lock().unwrap();
        states.push("running");
        Ok(Box::new(Proc(self.states.clone(), states.len() - 1)))
    }

    fn playback_url(&self, _: &str) -> Option<String> {
        None
    }

    fn store(&self, egress_id: &str) -> Result<Box<dyn EgressStore>, String> {
        let written = Arc::new(Written::default());
        self.stores.lock().unwrap().insert(egress_id.to_owned(), written.clone());
        Ok(Box::new(Store(written)))
    }

    fn join(&self, _: &str, parts: Vec<String>, name: String, duration_ms: u64, events: EgressHook) {
        self.joins.lock().unwrap().push((parts, name, duration_ms, Arc::new(events)));
    }
}

impl Runner {
    pub fn jobs(&self) -> Vec<EgressJob> {
        self.jobs.lock().unwrap().clone()
    }

    pub fn state(&self, n: usize) -> &'static str {
        self.states.lock().unwrap()[n]
    }

    pub fn report(&self, n: usize, event: ProcessEvent) {
        let hook = self.hooks.lock().unwrap()[n].clone();
        hook(event);
    }

    pub fn saved(&self, n: usize, duration_ms: u64) {
        self.report(n, ProcessEvent::Saved(Some(SavedFile { bytes: duration_ms * 100, duration_ms })));
    }

    pub fn written(&self, id: &str) -> Arc<Written> {
        self.stores.lock().unwrap()[id].clone()
    }
}

pub type Engine = allez_engine::Engine<allez_media::fake::FakeEngine, allez_auth::Hs256>;

pub fn setup() -> (Engine, allez_media::fake::FakeEngine, Arc<Runner>) {
    let runner = Arc::new(Runner::default());
    let media = allez_media::fake::FakeEngine::default();
    let mut config = EngineConfig { egress: Some(runner.clone()), ..fast_config() };
    config.silence_timeout = Duration::from_secs(30);
    config.layer_hold = Duration::from_millis(100);
    (allez_engine::Engine::new(media.clone(), allez_auth::Hs256::new(SECRET).unwrap(), config), media, runner)
}

pub fn request(v: Value) -> wire::EgressStartRequest {
    serde_json::from_value(v).unwrap()
}

pub async fn produce(c: &mut Client, kind: &str, source: &str) -> String {
    let send = c.transport("send").await;
    // Cameras send simulcast; screen shares and audio one stream.
    let rtp = if source == "camera" { json!({ "codecs": [], "encodings": [{ "rid": "r0" }, { "rid": "r1" }, { "rid": "r2" }] }) } else { json!({ "codecs": [] }) };
    c.ok("media.produce", json!({ "transport_id": send, "kind": kind, "source": source, "rtp_parameters": rtp })).await["track_id"].as_str().unwrap().to_owned()
}

pub async fn until(what: &str, f: impl Fn() -> bool) {
    for _ in 0..800 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never: {what}");
}

pub async fn get(engine: &Engine, id: &str) -> Value {
    serde_json::to_value(engine.egress_get("r", id).await.unwrap()).unwrap()
}

pub fn media_lines(sdp: &str) -> (usize, usize) {
    (sdp.matches("m=video").count(), sdp.matches("m=audio").count())
}

/// The `max_layer` of the next `media.send_layers` for `track`.
pub async fn layer_of(c: &mut Client, track: &str) -> String {
    loop {
        let ev = c.event("media.send_layers").await;
        if ev["track_id"] == track {
            return ev["max_layer"].as_str().unwrap().to_owned();
        }
    }
}

/// The tracks a job draws, in draw order (its SDP's video ports, mapped back through the taps).
pub fn drawn(sdp: &str, taps: &[allez_media::fake::TapState]) -> Vec<String> {
    sdp.lines()
        .filter_map(|l| l.strip_prefix("m=video ")?.split(' ').next()?.parse::<u16>().ok())
        .filter_map(|port| taps.iter().rev().find(|t| t.rtp_port == port).map(|t| t.track_id.clone()))
        .collect()
}

