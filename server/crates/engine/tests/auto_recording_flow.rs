//! Room defaults per project and rooms that record
//! themselves, with a fake runner.

mod support;

use std::sync::Arc;
use std::time::Duration;

use allez_domain::{Orientation, Policy, ProjectId, Recorded, RecordingPolicy};
use allez_engine::egress::{EgressHook, EgressJob, EgressProcess, EgressRunner, EgressTarget};
use allez_engine::{EngineConfig, ProjectPolicies};
use serde_json::{json, Value};
use support::composite::{drawn, media_lines, produce, until, Engine, Runner};
use support::{fast_config, Client, SECRET};

fn records(recording: RecordingPolicy) -> Policy {
    Policy { recording: Some(recording), ..Policy::default() }
}

fn setup(policy: Policy, egress: Option<Arc<dyn EgressRunner>>) -> (Engine, allez_media::fake::FakeEngine) {
    let media = allez_media::fake::FakeEngine::default();
    let config = EngineConfig { egress, policy, silence_timeout: Duration::from_secs(30), ..fast_config() };
    (allez_engine::Engine::new(media.clone(), allez_auth::Hs256::new(SECRET).unwrap(), config), media)
}

async fn list(engine: &Engine) -> Vec<Value> {
    engine.egress_list("r").await.unwrap().iter().map(|e| serde_json::to_value(e).unwrap()).collect()
}

fn canvas(job: &EgressJob) -> (u16, u16) {
    match job.target {
        EgressTarget::Composite { width, height, .. } => (width, height),
        _ => panic!("not a composite"),
    }
}

async fn camera(c: &mut Client, orientation: &str) -> String {
    let send = c.transport("send").await;
    c.ok("media.produce", json!({ "transport_id": send, "kind": "video", "source": "camera", "orientation": orientation, "rtp_parameters": { "codecs": [], "encodings": [{ "rid": "r0" }, { "rid": "r1" }, { "rid": "r2" }] } })).await["track_id"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn records_once_from_the_first_camera_in_its_shape() {
    let runner = Arc::new(Runner::default());
    let (engine, _media) = setup(records(RecordingPolicy::default()), Some(runner.clone()));
    let mut host = Client::connect(&engine);
    let joined = host.join("r", "host", "host").await;
    assert_eq!(joined["room"]["policy"]["recording"], json!({ "auto": true, "who": "everyone", "layout": "scene", "include_data": false }), "an app can say so");
    assert!(list(&engine).await.is_empty(), "nothing to record yet");

    // The microphone alone waits for the camera, whose shape it takes.
    produce(&mut host, "audio", "microphone").await;
    assert!(list(&engine).await.is_empty());
    camera(&mut host, "portrait").await;
    until("a part", || runner.jobs().len() == 1).await;
    assert_eq!((canvas(&runner.jobs()[0]), media_lines(&runner.jobs()[0].sdp)), ((720, 1280), (1, 1)));

    // Stopped by whoever may: it doesn't start again.
    let id = list(&engine).await[0]["egress_id"].as_str().unwrap().to_owned();
    engine.egress_stop("r", &id).await.unwrap();
    produce(&mut host, "video", "screen").await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!((list(&engine).await.len(), runner.jobs().len()), (1, 1));
}

#[tokio::test]
async fn hosts_only_leaves_co_hosts_out_and_sound_alone_is_recorded_too() {
    let runner = Arc::new(Runner::default());
    let (engine, media) = setup(records(RecordingPolicy { who: Recorded::Hosts, orientation: Some(Orientation::Portrait), ..RecordingPolicy::default() }), Some(runner.clone()));
    let mut cohost = Client::connect(&engine);
    cohost.join("r", "cohost", "cohost").await;
    camera(&mut cohost, "landscape").await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(list(&engine).await.is_empty(), "no host yet");
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    produce(&mut host, "audio", "microphone").await;
    until("sound without a camera, after a while", || runner.jobs().len() == 1).await;
    assert_eq!((canvas(&runner.jobs()[0]), media_lines(&runner.jobs()[0].sdp)), ((720, 1280), (0, 1)));
    let cam = camera(&mut host, "landscape").await;
    until("the camera", || runner.jobs().len() == 2).await;
    assert_eq!(drawn(&runner.jobs()[1].sdp, &media.taps()), [cam], "not the co-host's");
}

/// A project without a bucket.
#[derive(Debug)]
struct NoBucket;

impl EgressRunner for NoBucket {
    fn start(&self, _: &EgressJob, _: EgressHook) -> Result<Box<dyn EgressProcess>, String> {
        panic!("nothing may be recorded")
    }
    fn playback_url(&self, _: &str) -> Option<String> {
        None
    }
    fn may_record(&self, _: &str) -> Result<(), String> {
        Err("no bucket".into())
    }
}

#[tokio::test]
async fn with_nowhere_to_keep_it_the_room_goes_on_and_the_failure_is_seen() {
    for runner in [Some(Arc::new(NoBucket) as Arc<dyn EgressRunner>), None] {
        let (engine, _media) = setup(records(RecordingPolicy { include_data: true, ..RecordingPolicy::default() }), runner);
        let mut host = Client::connect(&engine);
        host.join("r", "host", "host").await;
        camera(&mut host, "portrait").await;
        let event = loop {
            let e = host.event("egress.updated").await;
            if e["status"] == "failed" {
                break e;
            }
        };
        let all = list(&engine).await;
        assert_eq!((all.len(), &all[0]["status"], &all[0]["error"], &all[0]["files"]), (1, &json!("failed"), &event["error"], &json!([])));
        assert!(all[0]["ended_at"].is_i64() && event["error"].is_string());
        produce(&mut host, "audio", "microphone").await;
        assert_eq!(list(&engine).await.len(), 1, "tried once");
    }
}

#[derive(Debug)]
struct Small(&'static str);

impl ProjectPolicies for Small {
    fn policy(&self, project: &ProjectId) -> Option<Policy> {
        let mut policy = Policy::default();
        policy.limits.max_participants = 1;
        (project.as_str() == self.0).then_some(policy)
    }
}

#[tokio::test]
async fn a_projects_rooms_start_with_its_own_defaults() {
    for (project, second) in [("default", "error"), ("p_other", "ok")] {
        let config = EngineConfig { project_policies: Some(Arc::new(Small(project))), ..fast_config() };
        let engine = support::engine(config);
        Client::connect(&engine).join("r", "one", "host").await;
        let (kind, reply) = Client::connect(&engine).join_with(support::token("r", "two", "audience"), "d", None).await;
        assert_eq!(kind == "error", second == "error", "{project}: {reply}");
        if second == "error" {
            assert_eq!(reply["code"], "room_full");
        }
        assert_eq!(engine.default_policy(&ProjectId::new(project)).limits.max_participants, 1, "what POST /v0/rooms starts from");
    }
}
