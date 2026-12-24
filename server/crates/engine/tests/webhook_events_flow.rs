//! Server events from rooms, into a fake sink: lifecycle and
//! end reasons, joins and leaves (a resume is neither), role changes,
//! tracks, egress.

mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use allez_engine::egress::{EgressHook, EgressJob, EgressProcess, EgressRunner};
use allez_engine::events::{EventSink, Events};
use allez_engine::EngineConfig;
use allez_protocol as wire;
use serde_json::{json, Value};
use support::{engine, fast_config, token, Client, TestEngine};

#[derive(Debug, Default)]
struct Sink(Mutex<Vec<wire::WebhookEvent>>);

impl EventSink for Sink {
    fn send(&self, _project: &allez_domain::ProjectId, _session: &str, event: wire::WebhookEvent) {
        self.0.lock().unwrap().push(event);
    }
}

impl Sink {
    /// `(type, data)` of every event so far.
    fn all(&self) -> Vec<(String, Value)> {
        self.0.lock().unwrap().iter().map(|e| (serde_json::to_value(e.r#type).unwrap().as_str().unwrap().to_owned(), serde_json::to_value(&e.data).unwrap())).collect()
    }

    fn types(&self) -> Vec<String> {
        self.all().into_iter().map(|(t, _)| t).collect()
    }

    fn last(&self, kind: &str) -> Value {
        self.all().into_iter().rev().find(|(t, _)| t == kind).unwrap_or_else(|| panic!("no {kind}: {:?}", self.types())).1
    }
}

fn setup(config: EngineConfig) -> (TestEngine, Arc<Sink>) {
    let sink = Arc::new(Sink::default());
    let config = EngineConfig { events: Events { sink: Some(sink.clone()), app: "app_1".into(), usage: None, quality: None }, ..config };
    (engine(config), sink)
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

#[tokio::test]
async fn a_room_reports_who_came_what_they_did_and_how_it_ended() {
    let (engine, sink) = setup(fast_config());
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let camera = host.publish_camera().await;
    let mut viewer = Client::connect(&engine);
    viewer.join("r", "viewer", "audience").await;
    host.ok("role.set", json!({ "user_id": "viewer", "role": "cohost" })).await;
    host.ok("media.unpublish", json!({ "track_id": camera })).await;
    viewer.ok("room.leave", json!({})).await;
    host.ok("room.end", json!({})).await;
    until("room.ended", || sink.types().contains(&"room.ended".to_owned())).await;

    assert_eq!(
        sink.types(),
        ["room.started", "participant.joined", "track.published", "participant.joined", "role.changed", "track.unpublished", "participant.left", "usage.room", "room.ended"]
    );
    let first = sink.0.lock().unwrap()[0].clone();
    assert!(first.id.starts_with("ev_") && first.app == "app_1" && first.created_at > 0);
    let joined = sink.last("participant.joined");
    assert_eq!((joined["user_id"].clone(), joined["role"].clone()), (json!("viewer"), json!("audience")));
    assert!(joined["session_id"].as_str().is_some_and(|s| !s.is_empty()));
    assert_eq!(sink.last("role.changed"), json!({ "room_id": "r", "user_id": "viewer", "from": "audience", "to": "cohost", "by": "host" }));
    assert_eq!(sink.last("track.unpublished"), json!({ "room_id": "r", "user_id": "host", "track_id": camera, "kind": "video", "source": "camera" }));
    let left = sink.last("participant.left");
    assert_eq!((left["user_id"].clone(), left["role"].clone(), left["reason"].clone(), left["session_id"].clone()), (json!("viewer"), json!("cohost"), json!("leave"), joined["session_id"].clone()));
    let ended = sink.last("room.ended");
    assert_eq!(ended["reason"], "host_ended");
    assert!(ended["ended_at"].as_i64() >= ended["started_at"].as_i64());
}

#[tokio::test]
async fn a_resume_is_quiet_and_a_lost_connection_leaves_on_timeout() {
    let (engine, sink) = setup(fast_config());
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let mut viewer = Client::connect(&engine);
    viewer.join("r", "viewer", "audience").await;
    let (session, rev) = (viewer.session_id.clone(), viewer.rev);
    viewer.drop_socket();
    host.event("participant.reconnecting").await;
    let mut back = Client::connect(&engine);
    let (kind, _) = back.join_with(token("r", "viewer", "audience"), "d-viewer", Some((&session, rev))).await;
    assert_eq!(kind, "ok");
    host.event("participant.reconnected").await;
    assert_eq!(sink.types(), ["room.started", "participant.joined", "participant.joined"], "no leave and join for a resume");

    back.drop_socket();
    until("left on timeout", || sink.types().contains(&"participant.left".to_owned())).await;
    assert_eq!(sink.last("participant.left")["reason"], "timeout");
}

#[tokio::test]
async fn an_api_end_and_an_empty_room_say_why() {
    let (engine, sink) = setup(fast_config());
    Client::connect(&engine).join("a", "host", "host").await;
    engine.room_end("a").await.unwrap();
    until("ended", || sink.types().contains(&"room.ended".to_owned())).await;
    assert_eq!(sink.last("room.ended")["reason"], "api");

    let mut quiet = Client::connect(&engine);
    quiet.join("b", "host", "host").await;
    quiet.ok("room.leave", json!({})).await;
    until("reaped", || sink.all().iter().filter(|(t, _)| t == "room.ended").count() == 2).await;
    assert_eq!(sink.last("room.ended")["room_id"], "b");
    assert_eq!(sink.last("room.ended")["reason"], "empty_timeout");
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

    fn playback_url(&self, id: &str) -> Option<String> {
        Some(format!("/hls/{id}/index.m3u8"))
    }
}

#[tokio::test]
async fn egress_outputs_report_started_and_ended() {
    let (engine, sink) = setup(EngineConfig { egress: Some(Arc::new(Runner)), ..fast_config() });
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let e = engine.egress_start("r", serde_json::from_value(json!({ "type": "hls" })).unwrap()).await.unwrap();
    host.publish_camera().await;
    until("started", || sink.types().contains(&"egress.started".to_owned())).await;
    engine.egress_stop("r", &e.egress_id).await.unwrap();
    until("ended", || sink.types().contains(&"egress.ended".to_owned())).await;
    let started = sink.last("egress.started");
    assert_eq!((started["egress_id"].clone(), started["status"].clone()), (json!(e.egress_id), json!("active")));
    assert_eq!(sink.last("egress.ended")["status"], "complete");
    assert_eq!(sink.types().iter().filter(|t| t.starts_with("egress.")).count(), 2, "one start, one end");
}

/// `(session, type)` of every event.
#[derive(Debug, Default)]
struct Sessions(Mutex<Vec<(String, wire::WebhookType)>>);

impl EventSink for Sessions {
    fn send(&self, _project: &allez_domain::ProjectId, session: &str, event: wire::WebhookEvent) {
        self.0.lock().unwrap().push((session.to_owned(), event.r#type));
    }
}

#[tokio::test]
async fn a_room_that_starts_again_is_another_session() {
    let sink = Arc::new(Sessions::default());
    let engine = engine(EngineConfig { events: Events { sink: Some(sink.clone()), app: "app_1".into(), usage: None, quality: None }, ..fast_config() });
    let ended = |n: usize| sink.0.lock().unwrap().iter().filter(|(_, t)| *t == wire::WebhookType::RoomEnded).count() == n;
    for n in 1..=2 {
        let mut host = Client::connect(&engine);
        host.join("r", "host", "host").await;
        // Emptied, not ended: a name ended on purpose stays closed a while.
        host.ok("room.leave", json!({})).await;
        until("room.ended", || ended(n)).await;
        // Told, then cleared away: until then the name is taken.
        while engine.room_count().await > 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
    let all = sink.0.lock().unwrap().clone();
    let starts: Vec<_> = all.iter().filter(|(_, t)| *t == wire::WebhookType::RoomStarted).map(|(s, _)| s.clone()).collect();
    assert_eq!(starts.len(), 2);
    assert_ne!(starts[0], starts[1]);
    // Every event names the run it happened in.
    let second = all.iter().rposition(|(_, t)| *t == wire::WebhookType::RoomStarted).unwrap();
    assert!(all[..second].iter().all(|(s, _)| *s == starts[0]) && all[second..].iter().all(|(s, _)| *s == starts[1]), "{all:?}");
}
