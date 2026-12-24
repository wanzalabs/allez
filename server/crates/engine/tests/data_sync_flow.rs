//! Capture times, aggregates and payload schemas.

mod support;

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use ciborium::Value as Cbor;
use allez_domain as dom;
use serde_json::json;
use support::{engine, fast_config, token_caps, Client, TestEngine};

// Topics by name: board 0, hr 1.
const BOARD: u16 = 0;
const HR: u16 = 1;

fn now_ms() -> u64 {
    u64::try_from(SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis()).unwrap()
}

fn data_engine() -> TestEngine {
    let mut config = fast_config();
    config.silence_timeout = Duration::from_secs(30);
    let rule = |min: i64, max: i64| dom::FieldRule { kind: dom::FieldType::Integer, minimum_milli: Some(min * 1000), maximum_milli: Some(max * 1000), max_length: None };
    let topic = |name: &str, fanout, aggregates, schema| dom::DataTopic { name: name.into(), delivery: dom::Delivery::Latest, rate_in_millihz: 10_000, rate_out_millihz: 5_000, fanout, max_bytes: 64, aggregates, schema, record: false };
    config.policy.data = dom::DataPolicy::new(vec![
        topic("hr", dom::Fanout::All, vec![], Some(dom::PayloadSchema { fields: vec![("bpm".into(), rule(20, 250))], required: vec!["bpm".into()], additional: false })),
        topic(
            "board",
            dom::Fanout::None,
            vec![dom::Aggregate::Max("bpm".into()), dom::Aggregate::Avg("bpm".into()), dom::Aggregate::TopN("bpm".into(), 2)],
            None,
        ),
    ]);
    engine(config)
}

async fn publisher(engine: &TestEngine, user: &str) -> Client {
    let mut c = Client::connect(engine);
    let (kind, reply) = c.join_with(token_caps("r", user, "audience", &["subscribe", "publish:data:hr", "publish:data:board"]), &format!("d-{user}"), None).await;
    assert_eq!(kind, "ok", "{reply}");
    c
}

fn sample(topic: u16, seq: u32, ts: u64, bpm: i64) -> String {
    let v = Cbor::Array(vec![0.into(), topic.into(), seq.into(), ts.into(), Cbor::Map(vec![("bpm".into(), bpm.into())])]);
    let mut buf = Vec::new();
    ciborium::into_writer(&v, &mut buf).unwrap();
    base64::engine::general_purpose::STANDARD.encode(buf)
}

fn frame(ev: &serde_json::Value) -> Vec<Cbor> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(ev["frame"].as_str().unwrap()).unwrap();
    let Cbor::Array(items) = ciborium::from_reader::<Cbor, _>(bytes.as_slice()).unwrap() else { panic!() };
    items
}

fn int(v: &Cbor) -> i128 {
    i128::from(v.as_integer().unwrap())
}

#[tokio::test]
async fn capture_times_are_kept_when_plausible() {
    let engine = data_engine();
    let mut a = publisher(&engine, "a").await;
    let mut v = Client::connect(&engine);
    v.join("r", "v", "audience").await;
    v.ok("data.subscribe", json!({ "topic": "hr" })).await;
    a.ok("data.open", json!({ "topic": "hr" })).await;
    let captured = now_ms() - 3_000;
    a.ok("data.send", json!({ "topic": "hr", "samples": [sample(HR, 1, captured, 100)] })).await;
    let items = frame(&v.event("data.batch").await);
    let Cbor::Array(rows) = &items[4] else { panic!() };
    let Cbor::Array(row) = &rows[0] else { panic!() };
    assert_eq!(int(&row[2]), i128::from(captured), "3 s old: kept");

    let before = now_ms();
    a.ok("data.send", json!({ "topic": "hr", "samples": [sample(HR, 2, before - 60_000, 101)] })).await;
    let items = frame(&v.event("data.batch").await);
    let Cbor::Array(rows) = &items[4] else { panic!() };
    let Cbor::Array(row) = &rows[0] else { panic!() };
    assert!(int(&row[2]) >= i128::from(before), "a minute old: replaced by the arrival time");
}

#[tokio::test]
async fn schemas_refuse_bad_payloads() {
    let engine = data_engine();
    let mut a = publisher(&engine, "a").await;
    a.ok("data.open", json!({ "topic": "hr" })).await;
    a.ok("data.send", json!({ "topic": "hr", "samples": [sample(HR, 1, 0, 120)] })).await;
    assert_eq!(a.error_code("data.send", json!({ "topic": "hr", "samples": [sample(HR, 2, 0, 400)] })).await, "bad_request", "over maximum");
}

#[tokio::test]
async fn fanout_none_shares_only_aggregates() {
    let engine = data_engine();
    let mut pubs = vec![];
    for (user, bpm) in [("a", 120), ("b", 150), ("c", 90)] {
        let mut p = publisher(&engine, user).await;
        p.ok("data.open", json!({ "topic": "board" })).await;
        pubs.push((p, bpm));
    }
    let mut v = Client::connect(&engine);
    let joined = v.join("r", "v", "audience").await;
    let b_idx = joined["snapshot"]["participants"].as_array().unwrap().iter().find(|p| p["user_id"] == "b").unwrap()["idx"].as_i64().unwrap();
    v.ok("data.subscribe", json!({ "topic": "board" })).await;
    for (p, bpm) in &mut pubs {
        p.ok("data.send", json!({ "topic": "board", "samples": [sample(BOARD, 1, 0, *bpm)] })).await;
    }
    let ev = v.event("data.batch").await;
    let items = frame(&ev);
    assert_eq!(items[1], Cbor::from("agg"), "no raw batch: fanout none");
    let Cbor::Map(agg) = &items[4] else { panic!() };
    let get = |k: &str| agg.iter().find(|(key, _)| key.as_text() == Some(k)).map(|(_, v)| v.clone()).unwrap();
    assert_eq!(int(&get("max:bpm")), 150);
    assert_eq!(get("avg:bpm"), Cbor::Float(120.0));
    let Cbor::Array(top) = get("topN:bpm:2") else { panic!() };
    let Cbor::Array(first) = &top[0] else { panic!() };
    assert_eq!((int(&first[0]), int(&first[1])), (i128::from(b_idx), 150), "b leads");
    assert_eq!(top.len(), 2);
    // The same values again: no new aggregate frame.
    pubs[0].0.ok("data.send", json!({ "topic": "board", "samples": [sample(BOARD, 2, 0, 120)] })).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(!v.seen().await.iter().any(|t| t == "data.batch"), "unchanged aggregates are not resent");
}
