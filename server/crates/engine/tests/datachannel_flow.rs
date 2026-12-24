//! Data tracks over data channels, with the fake engine's
//! data producers and consumers.

mod support;

use std::time::Duration;

use base64::Engine as _;
use ciborium::Value as Cbor;
use allez_domain as dom;
use allez_media::fake::FakeEngine;
use serde_json::json;
use support::{engine_with_media, fast_config, token_caps, Client, TestEngine};

const HR: u16 = 0;

fn data_engine() -> (TestEngine, FakeEngine) {
    let mut config = fast_config();
    config.silence_timeout = Duration::from_secs(30);
    config.policy.data = dom::DataPolicy::new(vec![dom::DataTopic {
        name: "hr".into(),
        delivery: dom::Delivery::Latest,
        rate_in_millihz: 4000,
        rate_out_millihz: 5000,
        fanout: dom::Fanout::All,
        max_bytes: 32,
        aggregates: vec![],
        schema: None,
        record: false,
    }]);
    engine_with_media(config)
}

fn frame(seq: u32, bpm: u32) -> Vec<u8> {
    let v = Cbor::Array(vec![0.into(), HR.into(), seq.into(), 0u64.into(), Cbor::Map(vec![("bpm".into(), bpm.into())])]);
    let mut buf = Vec::new();
    ciborium::into_writer(&v, &mut buf).unwrap();
    buf
}

/// `(seq, bpm)` rows of a CBOR batch.
fn rows(bytes: &[u8]) -> Vec<(u64, u64)> {
    let Cbor::Array(items) = ciborium::from_reader::<Cbor, _>(bytes).unwrap() else { panic!() };
    let Cbor::Array(samples) = &items[4] else { panic!() };
    let int = |v: &Cbor| u64::try_from(v.as_integer().unwrap()).unwrap();
    samples
        .iter()
        .map(|s| {
            let Cbor::Array(f) = s else { panic!() };
            let Cbor::Map(p) = &f[3] else { panic!() };
            (int(&f[1]), int(&p[0].1))
        })
        .collect()
}

async fn transport(c: &mut Client, direction: &str) -> String {
    let t = c.ok("transport.create", json!({ "direction": direction, "sctp": true })).await;
    assert!(t["sctp_parameters"].is_object(), "SCTP enabled");
    t["transport_id"].as_str().unwrap().to_owned()
}

async fn publisher(engine: &TestEngine) -> (Client, String) {
    let mut c = Client::connect(engine);
    let (kind, reply) = c.join_with(token_caps("r", "pub", "audience", &["subscribe", "publish:data:hr"]), "d-pub", None).await;
    assert_eq!(kind, "ok", "{reply}");
    assert_eq!(reply["room"]["policy"]["data_tracks"]["hr"]["delivery"], "latest", "topics in the join result");
    let send = transport(&mut c, "send").await;
    (c, send)
}

#[tokio::test]
async fn a_channel_publisher_reaches_websocket_and_channel_subscribers() {
    let (engine, media) = data_engine();
    let (mut p, send) = publisher(&engine).await;
    // A WebSocket subscriber and a DataChannel subscriber.
    let mut ws = Client::connect(&engine);
    ws.join("r", "ws", "audience").await;
    ws.ok("data.subscribe", json!({ "topic": "hr" })).await;
    let mut ch = Client::connect(&engine);
    let joined = ch.join("r", "ch", "audience").await;
    let ch_idx = joined["self"]["idx"].as_u64().unwrap();
    let recv = transport(&mut ch, "recv").await;
    let sub = ch.ok("data.subscribe", json!({ "topic": "hr", "transport_id": recv })).await;
    let source = sub["data_producer_id"].as_str().unwrap().to_owned();
    assert!(sub["consumer_id"].is_string() && sub["sctp_stream_parameters"].is_object());
    assert_eq!(sub["label"], "hr");
    let consumers = media.data_consumers();
    assert_eq!(consumers.len(), 1);
    let (_, on, of, reliable, subchannel) = &consumers[0];
    assert_eq!((on, of, *reliable, u64::from(*subchannel)), (&recv, &source, false, ch_idx), "latest: unreliable, the subscriber's idx as subchannel");

    p.ok("data.open", json!({ "topic": "hr", "transport_id": send, "sctp_stream_parameters": { "streamId": 3 } })).await;
    let watched = media.watched_data_producers();
    assert_eq!(watched.len(), 1, "the room watches the publisher's channel");
    assert!(media.client_data(&watched[0], &frame(1, 100)));
    assert!(media.client_data(&watched[0], &frame(2, 101)));

    // WebSocket subscriber: a data.batch frame.
    let ev = ws.event("data.batch").await;
    let b = base64::engine::general_purpose::STANDARD.decode(ev["frame"].as_str().unwrap()).unwrap();
    assert_eq!(rows(&b), [(2, 101)]);
    // Channel subscriber: one send on the topic's source, to its subchannel only.
    let messages = media.data_sent(&source);
    assert_eq!(messages.len(), 1);
    assert_eq!(rows(&messages[0].0), [(2, 101)]);
    assert_eq!(messages[0].1.iter().map(|s| u64::from(*s)).collect::<Vec<_>>(), [ch_idx]);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!ch.seen().await.iter().any(|t| t == "data.batch"), "channel subscribers get no WebSocket batches");

    // Unsubscribing closes the consumer; later batches skip it.
    ch.ok("data.unsubscribe", json!({ "topic": "hr" })).await;
    assert_eq!(media.data_consumers(), []);
    assert!(media.client_data(&watched[0], &frame(3, 102)));
    ws.event("data.batch").await;
    assert_eq!(media.data_sent(&source).len(), 1, "no send with no channel subscriber");

    // Closing the topic stops the room's watch.
    p.ok("data.close", json!({ "topic": "hr" })).await;
    assert_eq!(media.watched_data_producers(), Vec::<String>::new());
}

#[tokio::test]
async fn bad_channel_requests() {
    let (engine, _media) = data_engine();
    let (mut p, send) = publisher(&engine).await;
    assert_eq!(p.error_code("data.open", json!({ "topic": "hr", "transport_id": send })).await, "bad_request", "no sctp_stream_parameters");
    let plain = p.ok("transport.create", json!({ "direction": "send" })).await["transport_id"].as_str().unwrap().to_owned();
    assert_ne!(p.error_code("data.open", json!({ "topic": "hr", "transport_id": plain, "sctp_stream_parameters": { "streamId": 1 } })).await, "ok", "no SCTP on that transport");
    assert_eq!(p.error_code("data.subscribe", json!({ "topic": "hr", "transport_id": "nope" })).await, "bad_request", "unknown transport");
}
