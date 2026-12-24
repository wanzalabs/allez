//! Per-track recordings with a fake runner: a file per
//! track, new files for republishes, the data timeline, crashes, stop and
//! room end waiting for files to be saved.

mod support;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use ciborium::Value as Cbor;
use allez_domain as dom;
use allez_engine::egress::{EgressHook, EgressJob, EgressProcess, EgressRunner, EgressStore, EgressTarget, ProcessEvent, SavedFile};
use allez_engine::{EngineConfig, EngineError};
use allez_protocol as wire;
use serde_json::{json, Value};
use support::{fast_config, token_caps, Client, SECRET};

type States = Arc<Mutex<Vec<&'static str>>>;

#[derive(Debug)]
struct Proc(States, usize);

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
struct Written {
    data: Mutex<Vec<String>>,
    manifest: Mutex<String>,
    writes: std::sync::atomic::AtomicUsize,
}

#[derive(Debug)]
struct Store(Arc<Written>);

impl EgressStore for Store {
    fn data(&self, line: String) -> bool {
        self.0.data.lock().unwrap().push(line);
        true
    }

    fn manifest(&self, json: String) {
        *self.0.manifest.lock().unwrap() = json;
        self.0.writes.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}

#[derive(Default)]
struct Runner {
    jobs: Mutex<Vec<EgressJob>>,
    hooks: Mutex<Vec<Arc<EgressHook>>>,
    states: States,
    stores: Mutex<HashMap<String, Arc<Written>>>,
    /// Samples for HLS viewers: the output, when, topic, sender, JSON.
    hls: Mutex<Vec<(String, u64, String, String, String)>>,
    /// Its projects have nowhere to keep recordings.
    homeless: std::sync::atomic::AtomicBool,
}

impl std::fmt::Debug for Runner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Runner")
    }
}

impl EgressRunner for Runner {
    fn hls_sample(&self, egress_id: &str, ts: u64, topic: &str, user_id: &str, json: String) {
        self.hls.lock().unwrap().push((egress_id.into(), ts, topic.into(), user_id.into(), json));
    }

    fn may_record(&self, project: &str) -> Result<(), String> {
        if self.homeless.load(std::sync::atomic::Ordering::Relaxed) { Err(format!("no bucket for {project}")) } else { Ok(()) }
    }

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
}

impl Runner {
    fn names(&self) -> Vec<String> {
        self.jobs.lock().unwrap().iter().map(|j| if let EgressTarget::File(n) = &j.target { n.clone() } else { panic!("not a file job") }).collect()
    }

    fn job(&self, name: &str) -> usize {
        self.names().iter().position(|n| n == name).unwrap_or_else(|| panic!("no job {name}"))
    }

    fn state(&self, n: usize) -> &'static str {
        self.states.lock().unwrap()[n]
    }

    fn report(&self, n: usize, event: ProcessEvent) {
        let hook = self.hooks.lock().unwrap()[n].clone();
        hook(event);
    }

    fn saved(&self, n: usize, bytes: u64) {
        self.report(n, ProcessEvent::Saved((bytes > 0).then_some(SavedFile { bytes, duration_ms: bytes * 10 })));
    }

    fn written(&self, id: &str) -> Arc<Written> {
        self.stores.lock().unwrap()[id].clone()
    }
}

type Engine = allez_engine::Engine<allez_media::fake::FakeEngine, allez_auth::Hs256>;

const HR: u16 = 0; // topics sorted by name: hr 0, score 1

fn setup() -> (Engine, allez_media::fake::FakeEngine, Arc<Runner>) {
    let runner = Arc::new(Runner::default());
    let media = allez_media::fake::FakeEngine::default();
    let mut config = EngineConfig { egress: Some(runner.clone()), ..fast_config() };
    config.silence_timeout = Duration::from_secs(30);
    let topic = |name: &str, record| dom::DataTopic { name: name.into(), delivery: dom::Delivery::Every, rate_in_millihz: 10_000, rate_out_millihz: 0, fanout: dom::Fanout::All, max_bytes: 32, aggregates: vec![], schema: None, record };
    config.policy.data = dom::DataPolicy::new(vec![topic("hr", true), topic("score", false)]);
    (allez_engine::Engine::new(media.clone(), allez_auth::Hs256::new(SECRET).unwrap(), config), media, runner)
}

fn request(v: Value) -> wire::EgressStartRequest {
    serde_json::from_value(v).unwrap()
}

async fn produce(c: &mut Client, kind: &str, source: &str) -> String {
    let send = c.transport("send").await;
    let rtp = if kind == "video" { json!({ "codecs": [], "encodings": [{ "rid": "r0" }, { "rid": "r1" }, { "rid": "r2" }] }) } else { json!({ "codecs": [] }) };
    c.ok("media.produce", json!({ "transport_id": send, "kind": kind, "source": source, "rtp_parameters": rtp })).await["track_id"].as_str().unwrap().to_owned()
}

fn sample(topic_id: u16, seq: u32, bpm: u32) -> String {
    let v = Cbor::Array(vec![0.into(), topic_id.into(), seq.into(), 0u64.into(), Cbor::Map(vec![("bpm".into(), bpm.into())])]);
    let mut buf = Vec::new();
    ciborium::into_writer(&v, &mut buf).unwrap();
    base64::engine::general_purpose::STANDARD.encode(buf)
}

async fn until(what: &str, f: impl Fn() -> bool) {
    for _ in 0..800 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never: {what}");
}

async fn get(engine: &Engine, id: &str) -> Value {
    serde_json::to_value(engine.egress_get("r", id).await.unwrap()).unwrap()
}

async fn until_status(engine: &Engine, id: &str, status: &str) -> Value {
    for _ in 0..800 {
        let e = get(engine, id).await;
        if e["status"] == status {
            return e;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never {status}");
}

fn file<'a>(e: &'a Value, name: &str) -> Option<&'a Value> {
    e["files"].as_array().unwrap().iter().find(|f| f["url"].as_str().unwrap().ends_with(&format!("/{name}")))
}

#[tokio::test]
async fn each_track_gets_its_own_file_and_the_recording_completes_when_all_are_saved() {
    let (engine, media, runner) = setup();
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let camera = produce(&mut host, "video", "camera").await;
    let mic = produce(&mut host, "audio", "microphone").await;

    let e = engine.egress_start("r", request(json!({ "type": "track", "include_data": true }))).await.unwrap();
    let id = e.egress_id.clone();
    assert_eq!((serde_json::to_value(e.r#type).unwrap(), serde_json::to_value(e.status).unwrap(), e.playback_url), (json!("track"), json!("starting"), None));

    // One process per track, one stream each, codecs kept.
    until("two jobs", || runner.names().len() == 2).await;
    let (cam_file, mic_file) = (format!("camera-{camera}.webm"), format!("microphone-{mic}.webm"));
    let (cam_job, mic_job) = (runner.job(&cam_file), runner.job(&mic_file));
    let jobs = runner.jobs.lock().unwrap().clone();
    assert!(jobs[cam_job].video && !jobs[cam_job].audio && jobs[cam_job].sdp.matches("m=").count() == 1);
    assert!(jobs[mic_job].audio && jobs[mic_job].sdp.contains("m=audio"));
    until_status(&engine, &id, "active").await;
    assert_eq!(host.event("media.send_layers").await["max_layer"], "r0");
    assert_eq!(host.event("media.send_layers").await["max_layer"], "r2", "the recorded camera is held at its top layer");
    until("taps resumed, keyframe asked", || media.taps().iter().all(|t| t.resumed) && media.taps().iter().any(|t| t.key_frames >= 1)).await;

    // Media time 0 is reported: on the file, and as an anchor in the timeline.
    runner.report(cam_job, ProcessEvent::Started { at_ms: 1_000 });
    until("anchor", || runner.written(&id).data.lock().unwrap().iter().any(|l| l.contains("\"type\":\"file\"") && l.contains(&cam_file))).await;
    assert_eq!(file(&get(&engine, &id).await, &cam_file).unwrap()["started_at"], 1_000);

    // Samples of `record` topics go to the timeline, whoever receives them.
    let mut p = Client::connect(&engine);
    let (kind, reply) = p.join_with(token_caps("r", "p", "audience", &["subscribe", "chat:send", "publish:data:hr", "publish:data:score"]), "d-p", None).await;
    assert_eq!(kind, "ok", "{reply}");
    p.ok("data.open", json!({ "topic": "hr" })).await;
    p.ok("data.open", json!({ "topic": "score" })).await;
    let writes = || runner.written(&id).writes.load(std::sync::atomic::Ordering::Relaxed);
    let before = writes();
    p.ok("data.send", json!({ "topic": "hr", "samples": [sample(HR, 7, 120)] })).await;
    p.ok("data.send", json!({ "topic": "score", "samples": [sample(1, 1, 5)] })).await;
    for n in 0..5 {
        p.ok("chat.send", json!({ "text": "hi", "client_msg_id": format!("m{n}") })).await;
    }
    assert_eq!(writes(), before, "recording.json is written on changes, not on every room command");
    let lines = runner.written(&id).data.lock().unwrap().clone();
    let samples: Vec<Value> = lines.iter().map(|l| serde_json::from_str::<Value>(l).unwrap()).filter(|l| l["type"] == "sample").collect();
    assert_eq!(samples.len(), 1, "only record topics: {lines:?}");
    assert_eq!((samples[0]["topic"].clone(), samples[0]["user_id"].clone(), samples[0]["seq"].clone(), samples[0]["payload"].clone()), (json!("hr"), json!("p"), json!(7), json!({ "bpm": 120 })));

    // The microphone leaves before any media: its file ends at once, and
    // being empty it isn't listed.
    host.ok("media.unpublish", json!({ "track_id": mic })).await;
    until("mic process dropped", || runner.state(mic_job) == "dropped").await;
    assert!(file(&get(&engine, &id).await, &mic_file).is_some_and(|f| f["ended_at"].is_i64()), "listed while it's being saved");
    runner.saved(mic_job, 0);
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert!(file(&get(&engine, &id).await, &mic_file).is_none(), "nothing recorded: not listed");

    // The camera is republished: a new file for the new track.
    host.ok("media.unpublish", json!({ "track_id": camera })).await;
    let camera_again = produce(&mut host, "video", "camera").await;
    let new_cam_file = format!("camera-{camera_again}.webm");
    until("new file", || runner.names().contains(&new_cam_file)).await;
    let new_cam_job = runner.job(&new_cam_file);
    assert_eq!(runner.state(cam_job), "dropped");

    // Stop: the live file finishes on live input; complete once every file is saved.
    let stopped = serde_json::to_value(engine.egress_stop("r", &id).await.unwrap()).unwrap();
    assert_eq!(stopped["status"], "stopping");
    assert_eq!(runner.state(new_cam_job), "finished");
    runner.saved(cam_job, 300);
    assert_eq!(get(&engine, &id).await["status"], "stopping", "one file left");
    runner.saved(new_cam_job, 100);
    let done = until_status(&engine, &id, "complete").await;
    assert!(file(&done, &mic_file).is_none(), "the empty file isn't listed");
    let first = file(&done, &cam_file).unwrap();
    assert_eq!((first["bytes"].clone(), first["duration_ms"].clone(), first["user_id"].clone(), first["source"].clone(), first["kind"].clone()), (json!(300), json!(3000), json!("host"), json!("camera"), json!("track")));
    assert!(file(&done, &new_cam_file).is_some() && file(&done, "data.jsonl").is_some_and(|f| f["kind"] == "data"));
    assert!(first["url"].as_str().unwrap().starts_with(&format!("/v0/rooms/r/egress/{id}/files/")));
    let manifest: Value = serde_json::from_str(&runner.written(&id).manifest.lock().unwrap()).unwrap();
    assert_eq!(manifest, done, "recording.json is the API view");
    until("taps closed", || media.taps().iter().all(|t| t.closed)).await;
}

#[tokio::test]
async fn refuses_what_it_cant_do_and_records_only_whom_it_is_asked() {
    let (engine, _media, runner) = setup();
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let refused = [
        (json!({ "type": "track", "s3": { "storage": "main", "prefix": "r/" } }), "501"),
        (json!({ "type": "track", "layout": "grid" }), "400"),
        (json!({ "type": "rtmp", "rtmp_url": "rtmp://a/b", "include_data": true }), "400"),
        (json!({ "type": "hls", "tracks": ["host"] }), "400"),
        (json!({ "type": "track", "rtmp_url": "rtmp://x/y" }), "400"),
    ];
    for (body, code) in refused {
        let got = match engine.egress_start("r", request(body.clone())).await {
            Err(EngineError::NotImplemented(_)) => "501",
            Err(EngineError::BadRequest(_)) => "400",
            other => panic!("{body}: {other:?}"),
        };
        assert_eq!(got, code, "{body}");
    }

    let mut cohost = Client::connect(&engine);
    cohost.join("r", "cohost", "cohost").await;
    produce(&mut host, "video", "camera").await;
    let theirs = produce(&mut cohost, "video", "camera").await;
    engine.egress_start("r", request(json!({ "type": "track", "tracks": ["cohost"] }))).await.unwrap();
    until("a job", || runner.names().len() == 1).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(runner.names(), [format!("camera-{theirs}.webm")], "a user id follows the person");
}

#[tokio::test]
async fn nothing_is_recorded_that_has_nowhere_to_go() {
    let (engine, _media, runner) = setup();
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    produce(&mut host, "video", "camera").await;
    runner.homeless.store(true, std::sync::atomic::Ordering::Relaxed);
    for kind in ["track", "composite"] {
        let e = engine.egress_start("r", request(json!({ "type": kind }))).await.unwrap_err();
        assert_eq!((e.code(), e.reason(), e.to_string().as_str()), (allez_protocol::ErrorCode::Conflict, Some("no_storage"), "no bucket for default"));
    }
    // A stream isn't kept, composed or not.
    for body in [json!({ "type": "hls" }), json!({ "type": "rtmp", "rtmp_url": "rtmp://x/y" }), json!({ "type": "rtmp", "rtmp_url": "rtmp://x/y", "layout": "grid" })] {
        engine.egress_start("r", request(body)).await.unwrap();
    }
    runner.homeless.store(false, std::sync::atomic::Ordering::Relaxed);
    engine.egress_start("r", request(json!({ "type": "track" }))).await.unwrap();
}

#[tokio::test]
async fn a_crash_continues_in_a_new_file_until_the_track_is_given_up() {
    let (engine, _media, runner) = setup();
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let camera = produce(&mut host, "video", "camera").await;
    let e = engine.egress_start("r", request(json!({ "type": "track" }))).await.unwrap();
    for n in 0..=5 {
        until("running", || runner.names().len() == n + 1).await;
        runner.report(n, ProcessEvent::Exited { code: Some(1), detail: "boom".into() });
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    let names = runner.names();
    assert_eq!(names.len(), 6, "no seventh start");
    assert_eq!((names[0].clone(), names[1].clone()), (format!("camera-{camera}.webm"), format!("camera-{camera}-2.webm")));
    let now = get(&engine, &e.egress_id).await;
    assert_eq!(now["status"], "active", "the recording goes on without the track");
    assert!(now["error"].as_str().unwrap().contains("kept failing"));
}

#[tokio::test]
async fn an_ended_room_waits_for_its_files() {
    let (engine, _media, runner) = setup();
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    produce(&mut host, "video", "camera").await;
    let e = engine.egress_start("r", request(json!({ "type": "track" }))).await.unwrap();
    until("a job", || runner.names().len() == 1).await;
    runner.report(0, ProcessEvent::Started { at_ms: 5 });
    host.ok("room.end", json!({})).await;
    until("finishing", || runner.state(0) == "finished").await;
    // Saving takes a while, and by then nobody holds the room.
    drop(host);
    tokio::time::sleep(Duration::from_secs(1)).await;
    let written = runner.written(&e.egress_id);
    assert!(written.manifest.lock().unwrap().contains("\"stopping\""));
    runner.saved(0, 42);
    until("complete", || written.manifest.lock().unwrap().contains("\"complete\"")).await;
    let manifest: Value = serde_json::from_str(&written.manifest.lock().unwrap()).unwrap();
    assert!(manifest.get("error").is_none(), "{manifest}");
    assert_eq!(manifest["files"][0]["bytes"], 42);
}

#[tokio::test]
async fn hls_carries_record_topics_only_when_asked() {
    let (engine, _media, runner) = setup();
    let mut host = Client::connect(&engine);
    let (kind, reply) = host.join_with(token_caps("r", "host", "host", &["publish:video", "subscribe", "publish:data:hr", "publish:data:score"]), "d-h", None).await;
    assert_eq!(kind, "ok", "{reply}");
    produce(&mut host, "video", "camera").await;
    host.ok("data.open", json!({ "topic": "hr" })).await;
    host.ok("data.open", json!({ "topic": "score" })).await;
    let plain = engine.egress_start("r", request(json!({ "type": "hls" }))).await.unwrap().egress_id;
    host.ok("data.send", json!({ "topic": "hr", "samples": [sample(HR, 1, 100)] })).await;
    assert!(runner.hls.lock().unwrap().is_empty(), "{plain} didn't ask: its link is public");

    let asked = engine.egress_start("r", request(json!({ "type": "hls", "include_data": true }))).await.unwrap().egress_id;
    host.ok("data.send", json!({ "topic": "hr", "samples": [sample(HR, 2, 120)] })).await;
    host.ok("data.send", json!({ "topic": "score", "samples": [sample(1, 1, 5)] })).await;
    let got = runner.hls.lock().unwrap().clone();
    assert_eq!(got.len(), 1, "only record topics, only that output: {got:?}");
    let (id, ts, topic, user, json) = &got[0];
    assert_eq!((id, topic.as_str(), user.as_str()), (&asked, "hr", "host"));
    let line: Value = serde_json::from_str(json).unwrap();
    assert_eq!(line, json!({ "ts": ts, "topic": "hr", "user_id": "host", "seq": 2, "payload": { "bpm": 120 } }));

    engine.egress_stop("r", &asked).await.unwrap();
    host.ok("data.send", json!({ "topic": "hr", "samples": [sample(HR, 3, 121)] })).await;
    assert_eq!(runner.hls.lock().unwrap().len(), 1, "stopped");
}
