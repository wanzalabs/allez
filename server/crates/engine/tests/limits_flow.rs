//! What a customer may use at once: people, rooms and egress,
//! shared by the projects of one quota.

mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use allez_auth::{Claims, Hs256, KeyStore};
use allez_domain::{Policy, ProjectId, RecordingPolicy};
use allez_engine::limits::{Limit, Limits, ProjectQuotas, Quota, Usage};
use allez_engine::{Engine, EngineConfig};
use allez_media::fake::FakeEngine;
use allez_protocol as wire;
use serde_json::{json, Value};
use support::composite::{produce, Runner};
use support::{fast_config, now_secs, Client, SECRET};

type TestEngine = Engine<FakeEngine, KeyStore>;

/// `p_a` and `p_b` share one quota; `p_free` has none.
#[derive(Debug, Clone)]
struct Shared(Arc<Mutex<Quota>>);

impl ProjectQuotas for Shared {
    fn quota(&self, project: &ProjectId) -> Option<Quota> {
        (project.as_str() != "p_free").then(|| self.0.lock().unwrap().clone())
    }
}

struct Setup {
    engine: TestEngine,
    limits: Limits,
    quota: Shared,
    runner: Arc<Runner>,
}

fn secret(project: &str) -> String {
    format!("{project}-secret-{project}-secret-{project}-secret-")
}

fn setup(participants: Option<usize>, rooms: Option<usize>, egress: Option<usize>, policy: Policy) -> Setup {
    let quota = Shared(Arc::new(Mutex::new(Quota { id: "org".into(), participants, rooms, egress })));
    let limits = Limits::new(Arc::new(quota.clone()));
    let runner = Arc::new(Runner::default());
    let keys: Vec<Value> = ["p_a", "p_b", "p_free"].iter().map(|p| json!({ "project": p, "kid": format!("k{p}"), "secret": secret(p) })).collect();
    let keys = KeyStore::single(SECRET).unwrap().with_file(&Value::from(keys).to_string()).unwrap();
    let config = EngineConfig { limits: limits.clone(), egress: Some(runner.clone()), policy, ..fast_config() };
    Setup { engine: Engine::new(FakeEngine::default(), keys, config), limits, quota, runner }
}

fn signed(project: &str, room: &str, user: &str) -> String {
    let claims = Claims { iss: "app".into(), sub: user.into(), name: None, room: room.into(), role: "host".into(), caps: None, meta: None, iat: now_secs(), exp: now_secs() + 3600 };
    Hs256::key(ProjectId::new(project), Some(format!("k{project}")), secret(project).as_bytes()).unwrap().sign(&claims).unwrap()
}

async fn join(s: &Setup, project: &str, room: &str, user: &str) -> (Client, String, Value) {
    let mut c = Client::connect(&s.engine);
    let (kind, reply) = c.join_with(signed(project, room, user), &format!("d-{user}"), None).await;
    (c, kind, reply)
}

fn in_use(s: &Setup, limit: Limit) -> Usage {
    s.limits.read().into_iter().find(|(_, l, _)| *l == limit).map(|(_, _, u)| u).unwrap_or_default()
}

/// Until `limit` has `n` in use.
async fn settles(s: &Setup, limit: Limit, n: usize) {
    for _ in 0..200 {
        if in_use(s, limit).now == n {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("{limit:?}: {:?}, not {n}", in_use(s, limit));
}

#[tokio::test]
async fn people_are_counted_over_every_project_of_the_quota() {
    let s = setup(Some(2), None, None, Policy::default());
    let (mut ann, kind, _) = join(&s, "p_a", "one", "ann").await;
    assert_eq!(kind, "ok");
    let (_ben, kind, _) = join(&s, "p_b", "one", "ben").await;
    assert_eq!(kind, "ok");

    let (_, kind, refused) = join(&s, "p_a", "two", "cal").await;
    assert_eq!((kind.as_str(), &refused["code"], &refused["reason"]), ("error", &json!("quota_exceeded"), &json!("participants")));
    assert_eq!(s.engine.room_count().await, 2, "no empty room is left behind");
    assert_eq!(in_use(&s, Limit::Participants), Usage { now: 2, peak: 2, refused: 1 });
    let (_free, kind, _) = join(&s, "p_free", "two", "cal").await;
    assert_eq!(kind, "ok", "another customer's");

    // Coming back isn't new, even at the limit: a dropped connection, then
    // a second one on the same device.
    let session = ann.session_id.clone();
    ann.drop_socket();
    let mut back = Client::connect(&s.engine);
    let (kind, _) = back.join_with(signed("p_a", "one", "ann"), "d-ann", Some((&session, 0))).await;
    assert_eq!(kind, "ok");
    let mut again = Client::connect(&s.engine);
    let (kind, _) = again.join_with(signed("p_a", "one", "ann"), "d-ann", None).await;
    assert_eq!(kind, "ok");
    assert_eq!(in_use(&s, Limit::Participants).now, 2);

    // A place comes free when someone leaves, not when they drop.
    again.ok("room.leave", json!({})).await;
    settles(&s, Limit::Participants, 1).await;
    let (cal, kind, _) = join(&s, "p_a", "two", "cal").await;
    assert_eq!(kind, "ok");
    drop(cal);
    settles(&s, Limit::Participants, 1).await;
}

#[tokio::test]
async fn a_lowered_limit_refuses_and_removes_nobody() {
    let s = setup(Some(3), None, None, Policy::default());
    let (mut ann, ..) = join(&s, "p_a", "one", "ann").await;
    let (_ben, ..) = join(&s, "p_a", "one", "ben").await;
    s.quota.0.lock().unwrap().participants = Some(1);
    let (_, kind, _) = join(&s, "p_a", "one", "cal").await;
    assert_eq!(kind, "error");
    ann.request("ping", json!({ "t0": 1 })).await;
    assert_eq!(in_use(&s, Limit::Participants).now, 2);
    s.quota.0.lock().unwrap().participants = None;
    let (_cal, kind, _) = join(&s, "p_a", "one", "cal").await;
    assert_eq!(kind, "ok");
}

#[tokio::test]
async fn a_full_room_says_so_and_isnt_the_quotas_doing() {
    let mut policy = Policy::default();
    policy.limits.max_participants = 1;
    let s = setup(Some(1), None, None, policy);
    let (_ann, ..) = join(&s, "p_a", "one", "ann").await;
    let (_, _, refused) = join(&s, "p_a", "one", "ben").await;
    assert_eq!((&refused["code"], in_use(&s, Limit::Participants).refused), (&json!("room_full"), 0));
}

#[tokio::test]
async fn rooms_count_until_they_close() {
    let s = setup(None, Some(1), None, Policy::default());
    let (a, b) = (s.engine.in_project(ProjectId::new("p_a")), s.engine.in_project(ProjectId::new("p_b")));
    a.room_create("one", Policy::default()).await.unwrap();
    let refused = b.room_create("two", Policy::default()).await.unwrap_err();
    assert_eq!((refused.code(), refused.reason()), (wire::ErrorCode::QuotaExceeded, Some("rooms")));
    let (_, _, refused) = join(&s, "p_b", "two", "ben").await;
    assert_eq!(refused["reason"], "rooms");
    assert_eq!(in_use(&s, Limit::Participants).peak, 0, "ben was never in");
    let (mut ann, kind, _) = join(&s, "p_a", "one", "ann").await;
    assert_eq!(kind, "ok", "it's live already");

    a.room_end("one").await.unwrap();
    ann.closed().await;
    settles(&s, Limit::Rooms, 0).await;
    settles(&s, Limit::Participants, 0).await;
    // Emptied, it closes by itself.
    let (ben, kind, _) = join(&s, "p_b", "two", "ben").await;
    assert_eq!(kind, "ok");
    drop(ben);
    settles(&s, Limit::Rooms, 0).await;
}

#[tokio::test]
async fn egress_counts_until_it_ends() {
    let s = setup(None, None, Some(1), Policy::default());
    let project = s.engine.in_project(ProjectId::new("p_a"));
    let (mut host, ..) = join(&s, "p_a", "one", "host").await;
    produce(&mut host, "video", "camera").await;
    let start = |v: Value| serde_json::from_value::<wire::EgressStartRequest>(v).unwrap();
    let hls = project.egress_start("one", start(json!({ "type": "hls" }))).await.unwrap();
    let refused = project.egress_start("one", start(json!({ "type": "composite" }))).await.unwrap_err();
    assert_eq!((refused.code(), refused.reason()), (wire::ErrorCode::QuotaExceeded, Some("egress")));
    assert_eq!(project.egress_list("one").await.unwrap().len(), 1);

    project.egress_stop("one", &hls.egress_id).await.unwrap();
    settles(&s, Limit::Egress, 0).await;
    // One that can't start takes nothing.
    project.egress_start("one", start(json!({ "type": "rtmp" }))).await.unwrap_err();
    assert_eq!(in_use(&s, Limit::Egress), Usage::default());
    project.egress_start("one", start(json!({ "type": "composite" }))).await.unwrap();
    assert_eq!(in_use(&s, Limit::Egress).now, 1);
}

#[tokio::test]
async fn a_room_that_records_itself_goes_on_without() {
    let s = setup(None, None, Some(0), Policy { recording: Some(RecordingPolicy::default()), ..Policy::default() });
    let (mut host, ..) = join(&s, "p_a", "one", "host").await;
    produce(&mut host, "video", "camera").await;
    host.request("ping", json!({ "t0": 1 })).await;
    let project = s.engine.in_project(ProjectId::new("p_a"));
    let list = project.egress_list("one").await.unwrap();
    assert_eq!((list.len(), list[0].status), (1, wire::EgressStatus::Failed));
    assert!(list[0].error.as_deref().unwrap().contains("limit is reached"), "{:?}", list[0].error);
    assert!(s.runner.jobs().is_empty());
    assert_eq!(in_use(&s, Limit::Egress), Usage { now: 0, peak: 0, refused: 1 });
}
