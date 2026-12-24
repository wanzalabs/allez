//! A room on several real mediasoup workers.

use std::time::Duration;

use serde_json::json;

use super::*;
use crate::mediasoup::{MediasoupEngine, MsRoom, MsTransport};
use crate::{DataSource as _, Direction, Kind, MediaEngine as _, Producer as _, RoomMedia as _, Transport as _};

/// Two workers that take two streams each, before a room spreads.
async fn room() -> MsRoom {
    let network = RtcNetwork { listen_ip: "127.0.0.1".parse().unwrap(), announced_address: None, ports: 42_000..=42_999 };
    MediasoupEngine(Arc::new(Pool::start(2, &network, 2).await.unwrap())).create_room().await.unwrap()
}

fn object(value: serde_json::Value) -> crate::JsonObject {
    let serde_json::Value::Object(o) = value else { panic!("not an object") };
    o
}

async fn publish(room: &MsRoom, ssrc: u32) -> (MsTransport, crate::mediasoup::MsProducer) {
    let transport = room.create_transport(Direction::Send, false).await.unwrap();
    let codec = json!({ "mimeType": "audio/opus", "payloadType": 111, "clockRate": 48000, "channels": 2, "parameters": {}, "rtcpFeedback": [] });
    let parameters = json!({ "mid": ssrc.to_string(), "codecs": [codec], "headerExtensions": [], "encodings": [{ "ssrc": ssrc }], "rtcp": { "cname": "host", "reducedSize": true } });
    let producer = transport.produce(Kind::Audio, &object(parameters)).await.unwrap();
    (transport, producer)
}

/// Wait for what another worker does in its own time.
async fn soon(what: &str, done: impl Fn() -> bool) {
    for _ in 0..200 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never: {what}");
}

fn port(t: &MsTransport) -> u64 {
    t.info().ice_candidates[0]["port"].as_u64().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn viewers_past_a_full_worker_watch_from_another() {
    let room = room().await;
    let caps = room.parse_device_caps(&room.capabilities()).unwrap();
    let (host, track) = publish(&room, 1).await;
    let mut viewers = Vec::new();
    for _ in 0..4 {
        let viewer = room.create_transport(Direction::Recv, false).await.unwrap();
        let watching = viewer.consume(&track.id(), &caps).await.unwrap();
        viewers.push((viewer, watching));
    }
    let home = room.spread.home.slot;
    assert_eq!(viewers.iter().map(|(v, _)| v.place.slot == home).collect::<Vec<_>>(), [true, true, false, false]);
    assert_eq!((port(&viewers[0].0), port(&viewers[1].0)), (port(&host), port(&host)), "one port per worker");
    assert_ne!(port(&viewers[2].0), port(&host));
    assert_eq!(room.spread.pool.loads(), [2, 2]);

    // The copy is made once, and follows the track.
    let away = room.spread.elsewhere();
    let copy = lock(&away[0].tracks).values().next().cloned().unwrap();
    assert_eq!((away.len(), lock(&away[0].tracks).len()), (1, 1));
    track.pause().await.unwrap();
    soon("the copy pauses", || copy.paused()).await;
    track.resume().await.unwrap();
    soon("the copy resumes", || !copy.paused()).await;
    drop(track);
    soon("the copy ends", || copy.closed()).await;

    // A new track goes there too, and the ended one is forgotten.
    let (_host, next) = publish(&room, 2).await;
    viewers[3].0.consume(&next.id(), &caps).await.unwrap();
    assert_eq!(lock(&away[0].tracks).keys().map(ToString::to_string).collect::<Vec<_>>(), [next.id()]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_worker_nobody_watches_from_is_given_back() {
    let room = room().await;
    let caps = room.parse_device_caps(&room.capabilities()).unwrap();
    let (_host, track) = publish(&room, 1).await;
    let mut viewers = Vec::new();
    for _ in 0..3 {
        let viewer = room.create_transport(Direction::Recv, false).await.unwrap();
        let watching = viewer.consume(&track.id(), &caps).await.unwrap();
        viewers.push((viewer, watching));
    }
    let copy = lock(&room.spread.elsewhere()[0].tracks).values().next().unwrap().downgrade();
    viewers.pop();
    soon("the copy goes", || copy.upgrade().is_none()).await;
    assert_eq!(room.spread.elsewhere().len(), 0);
    assert_eq!(room.spread.pool.loads().iter().sum::<usize>(), 2);
    drop(viewers);
    assert_eq!(room.spread.pool.loads(), [0, 0]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_track_that_ended_cannot_be_watched_from_afar() {
    let room = room().await;
    let caps = room.parse_device_caps(&room.capabilities()).unwrap();
    let (_host, track) = publish(&room, 1).await;
    let mut viewers = Vec::new();
    for _ in 0..3 {
        viewers.push(room.create_transport(Direction::Recv, false).await.unwrap());
    }
    let id = track.id();
    drop(track);
    assert!(viewers[2].consume(&id, &caps).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn data_reaches_viewers_on_every_worker() {
    let room = room().await;
    let topic = room.create_data_source("t").await.unwrap();
    let id: DataProducerId = topic.id().parse().unwrap();
    let (home, _a) = room.spread.viewer().await.unwrap();
    let (_, _b) = room.spread.viewer().await.unwrap();
    let (away, _c) = room.spread.viewer().await.unwrap();
    assert_ne!(home.slot, away.slot);
    let got = Arc::new(Mutex::new(Vec::new()));
    let mut listening = Vec::new();
    for (name, place) in [("home", &home), ("away", &away)] {
        let there = room.spread.bring_topic(place, id).await.unwrap();
        assert_eq!(there, room.spread.bring_topic(place, id).await.unwrap(), "made once");
        let got = got.clone();
        let watcher: crate::DataWatcher = Box::new(move |m| lock(&got).push((name, m)));
        listening.push(crate::mediasoup::data::watch(&place.direct, &there.to_string(), watcher).await.unwrap());
    }
    topic.send(vec![7], vec![]).unwrap();
    soon("both hear it", || lock(&got).len() == 2).await;
    let mut got = lock(&got).clone();
    got.sort_unstable();
    assert_eq!(got, [("away", vec![7]), ("home", vec![7])]);
}
