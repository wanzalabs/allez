//! Data tracks over the WebSocket.

mod support;

use std::time::Duration;

use base64::Engine as _;
use ciborium::Value as Cbor;
use allez_domain as dom;
use serde_json::{json, Value};
use support::{engine, fast_config, token_caps, Client, TestEngine};

const HR: u16 = 1; // topics sorted by name: goal 0, hr 1, score 2

fn topic(name: &str, delivery: dom::Delivery, rate_in: u32, rate_out: u32, fanout: dom::Fanout) -> dom::DataTopic {
    dom::DataTopic { name: name.into(), delivery, rate_in_millihz: rate_in * 1000, rate_out_millihz: rate_out * 1000, fanout, max_bytes: 32, aggregates: vec![], schema: None, record: false }
}

fn data_engine() -> TestEngine {
    let mut config = fast_config();
    config.silence_timeout = Duration::from_secs(30);
    config.policy.data = dom::DataPolicy::new(vec![
        topic("hr", dom::Delivery::Latest, 4, 5, dom::Fanout::All),
        topic("score", dom::Delivery::Every, 10, 0, dom::Fanout::Host),
        topic("goal", dom::Delivery::Event, 2, 0, dom::Fanout::All),
    ]);
    engine(config)
}

/// An audience member allowed to publish every topic.
async fn publisher(engine: &TestEngine, user: &str) -> Client {
    let mut c = Client::connect(engine);
    let caps = ["subscribe", "chat:send", "publish:data:hr", "publish:data:score", "publish:data:goal"];
    let (kind, reply) = c.join_with(token_caps("r", user, "audience", &caps), &format!("d-{user}"), None).await;
    assert_eq!(kind, "ok", "{reply}");
    c
}

fn sample(topic_id: u16, seq: u32, bpm: u32) -> String {
    let v = Cbor::Array(vec![0.into(), topic_id.into(), seq.into(), 0u64.into(), Cbor::Map(vec![("bpm".into(), bpm.into())])]);
    let mut buf = Vec::new();
    ciborium::into_writer(&v, &mut buf).unwrap();
    base64::engine::general_purpose::STANDARD.encode(buf)
}

/// `(seq, bpm)` of each sample in a base64 batch frame.
fn rows(frame: &str) -> Vec<(u64, u64)> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(frame).unwrap();
    let v: Cbor = ciborium::from_reader(bytes.as_slice()).unwrap();
    let Cbor::Array(items) = v else { panic!("batch is an array") };
    assert_eq!(items[1], Cbor::from("batch"));
    let Cbor::Array(samples) = &items[4] else { panic!("samples") };
    samples
        .iter()
        .map(|s| {
            let Cbor::Array(f) = s else { panic!("sample") };
            let Cbor::Map(p) = &f[3] else { panic!("payload") };
            let int = |v: &Cbor| u64::try_from(v.as_integer().unwrap()).unwrap();
            (int(&f[1]), int(&p[0].1))
        })
        .collect()
}

async fn batch(c: &mut Client, topic: &str) -> Vec<(u64, u64)> {
    let ev = c.event("data.batch").await;
    assert_eq!(ev["topic"], topic);
    rows(ev["frame"].as_str().unwrap())
}

#[tokio::test]
async fn latest_batches_the_newest_sample_per_publisher() {
    let engine = data_engine();
    let mut a = publisher(&engine, "a").await;
    let mut b = publisher(&engine, "b").await;
    let mut v = Client::connect(&engine);
    v.join("r", "v", "audience").await;
    assert_eq!(v.ok("data.subscribe", json!({ "topic": "hr" })).await["topic_id"], HR);
    assert_eq!(a.ok("data.open", json!({ "topic": "hr" })).await["topic_id"], HR);
    b.ok("data.open", json!({ "topic": "hr" })).await;
    a.ok("data.send", json!({ "topic": "hr", "samples": [sample(HR, 1, 100), sample(HR, 2, 101)] })).await;
    b.ok("data.send", json!({ "topic": "hr", "samples": [sample(HR, 1, 90)] })).await;
    let mut got = batch(&mut v, "hr").await;
    got.sort_unstable();
    assert_eq!(got, [(1, 90), (2, 101)], "one batch, each publisher's newest");
    // Nothing new: no batch.
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(!v.seen().await.iter().any(|t| t == "data.batch"), "no batch without new samples");
}

#[tokio::test]
async fn rate_in_drops_the_excess() {
    let engine = data_engine();
    let mut a = publisher(&engine, "a").await;
    let mut v = Client::connect(&engine);
    v.join("r", "v", "audience").await;
    v.ok("data.subscribe", json!({ "topic": "hr" })).await;
    a.ok("data.open", json!({ "topic": "hr" })).await;
    let samples: Vec<String> = (1..=10).map(|s| sample(HR, s, 100 + s)).collect();
    a.ok("data.send", json!({ "topic": "hr", "samples": samples })).await;
    assert_eq!(batch(&mut v, "hr").await, [(4, 104)], "4 Hz: a burst of 4, the rest dropped");
}

#[tokio::test]
async fn checks_and_permissions() {
    let engine = data_engine();
    let mut a = publisher(&engine, "a").await;
    let mut plain = Client::connect(&engine);
    plain.join("r", "p", "audience").await;
    assert_eq!(plain.error_code("data.open", json!({ "topic": "hr" })).await, "forbidden", "no publish:data:hr");
    assert_eq!(a.error_code("data.open", json!({ "topic": "nope" })).await, "bad_request");
    assert_eq!(a.error_code("data.open", json!({ "topic": "hr", "transport_id": "t", "sctp_stream_parameters": { "streamId": 1 } })).await, "bad_request", "unknown transport");
    assert_eq!(a.error_code("data.send", json!({ "topic": "hr", "samples": [sample(HR, 1, 1)] })).await, "bad_request", "not open");
    a.ok("data.open", json!({ "topic": "hr" })).await;
    assert_eq!(a.error_code("data.send", json!({ "topic": "hr", "samples": [sample(0, 1, 1)] })).await, "bad_request", "wrong topic id");
    let big = {
        let v = Cbor::Array(vec![0.into(), HR.into(), 1u32.into(), 0u64.into(), Cbor::Map(vec![("x".into(), "y".repeat(40).into())])]);
        let mut buf = Vec::new();
        ciborium::into_writer(&v, &mut buf).unwrap();
        base64::engine::general_purpose::STANDARD.encode(buf)
    };
    assert_eq!(a.error_code("data.send", json!({ "topic": "hr", "samples": [big] })).await, "bad_request", "over max_bytes");
    assert_eq!(plain.error_code("data.subscribe", json!({ "topic": "score" })).await, "forbidden", "fanout host");
}

#[tokio::test]
async fn every_goes_to_hosts_in_order_at_once() {
    let engine = data_engine();
    let mut a = publisher(&engine, "a").await;
    let mut h = Client::connect(&engine);
    h.join("r", "h", "host").await;
    h.ok("data.subscribe", json!({ "topic": "score" })).await;
    a.ok("data.open", json!({ "topic": "score" })).await;
    a.ok("data.send", json!({ "topic": "score", "samples": [sample(2, 1, 10), sample(2, 2, 20), sample(2, 3, 30)] })).await;
    assert_eq!(batch(&mut h, "score").await, [(1, 10), (2, 20), (3, 30)]);
}

#[tokio::test]
async fn late_joiners_get_latest_values_and_recent_events() {
    let engine = data_engine();
    let mut a = publisher(&engine, "a").await;
    let mut b = publisher(&engine, "b").await;
    a.ok("data.open", json!({ "topic": "hr" })).await;
    b.ok("data.open", json!({ "topic": "hr" })).await;
    a.ok("data.open", json!({ "topic": "goal" })).await;
    a.ok("data.send", json!({ "topic": "hr", "samples": [sample(HR, 1, 120)] })).await;
    b.ok("data.send", json!({ "topic": "hr", "samples": [sample(HR, 5, 130)] })).await;
    a.ok("data.send", json!({ "topic": "goal", "samples": [sample(0, 1, 1), sample(0, 2, 2)] })).await;
    let mut late = Client::connect(&engine);
    let snap = late.join("r", "late", "audience").await;
    let data = &snap["snapshot"]["data"];
    let mut hr = rows(data["hr"].as_str().unwrap());
    hr.sort_unstable();
    assert_eq!(hr, [(1, 120), (5, 130)]);
    assert_eq!(rows(data["goal"].as_str().unwrap()), [(1, 1), (2, 2)]);
    assert!(data.get("score").is_none(), "every topics have no snapshot");

    // A publisher who leaves takes their value along.
    b.ok("room.leave", json!({})).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    let mut later = Client::connect(&engine);
    let snap = later.join("r", "later", "audience").await;
    assert_eq!(rows(snap["snapshot"]["data"]["hr"].as_str().unwrap()), [(1, 120)]);
    let _: Value = snap;
}

#[tokio::test]
async fn latest_without_a_batch_rate_goes_out_at_once() {
    // `rate_out_hz: 0` is "immediate" (room schema). It used to keep the
    // samples and never send them.
    let mut config = fast_config();
    config.silence_timeout = Duration::from_secs(30);
    config.policy.data = dom::DataPolicy::new(vec![topic("hr", dom::Delivery::Latest, 10, 0, dom::Fanout::All)]);
    let engine = engine(config);
    let mut a = publisher(&engine, "a").await;
    let mut v = Client::connect(&engine);
    v.join("r", "v", "audience").await;
    v.ok("data.subscribe", json!({ "topic": "hr" })).await;
    a.ok("data.open", json!({ "topic": "hr" })).await;
    // Two in one send: only the newest goes out, at once.
    a.ok("data.send", json!({ "topic": "hr", "samples": [sample(0, 1, 100), sample(0, 2, 101)] })).await;
    assert_eq!(batch(&mut v, "hr").await, [(2, 101)]);
    a.ok("data.send", json!({ "topic": "hr", "samples": [sample(0, 3, 102)] })).await;
    assert_eq!(batch(&mut v, "hr").await, [(3, 102)]);
    // Nothing is held back for a flush later.
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(!v.seen().await.iter().any(|t| t == "data.batch"), "no second copy from the flush");
}
