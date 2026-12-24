//! Who is talking: speaker detection mapped to users and
//! broadcast as `room.speakers`.

mod support;

use std::time::Duration;

use allez_media::{fake::FakeEngine, SpeakerUpdate};
use serde_json::{json, Value};
use support::{engine_with_media, fast_config, Client, TestEngine};

async fn mic(c: &mut Client) -> String {
    let send = c.transport("send").await;
    let produced = c.ok("media.produce", json!({ "transport_id": send, "kind": "audio", "source": "microphone", "rtp_parameters": { "codecs": [] } })).await;
    produced["track_id"].as_str().unwrap().to_owned()
}

/// A host and a co-host, both with microphones, and a viewer.
async fn room() -> (
    TestEngine,
    FakeEngine,
    Client,
    Client,
    Client,
    String,
    String,
) {
    let (engine, media) = engine_with_media(fast_config());
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let mut co = Client::connect(&engine);
    co.join("r", "co", "cohost").await;
    let mut viewer = Client::connect(&engine);
    viewer.join("r", "viewer", "audience").await;
    let host_mic = mic(&mut host).await;
    let co_mic = mic(&mut co).await;
    viewer.event("track.published").await;
    viewer.event("track.published").await;
    (engine, media, host, co, viewer, host_mic, co_mic)
}

fn speakers(e: &Value) -> (Option<&str>, Vec<&str>) {
    (
        e["dominant"].as_str(),
        e["speaking"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect(),
    )
}

async fn play(media: &FakeEngine, update: SpeakerUpdate) {
    // The actor may still be setting up the watcher.
    for _ in 0..50 {
        if media.speakers(update.clone()) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("nobody watches speakers");
}

#[tokio::test]
async fn microphones_join_detection_and_changes_reach_everyone() {
    let (_engine, media, mut host, _co, mut viewer, host_mic, co_mic) = room().await;
    assert_eq!(
        media.observed_audio(),
        vec![host_mic.clone(), co_mic.clone()],
        "every microphone, cameras not"
    );

    play(
        &media,
        SpeakerUpdate::Speaking(vec![co_mic.clone(), host_mic.clone()]),
    )
    .await;
    assert_eq!(
        speakers(&viewer.event("room.speakers").await),
        (None, vec!["co", "host"])
    );
    play(&media, SpeakerUpdate::Dominant(co_mic.clone())).await;
    assert_eq!(
        speakers(&viewer.event("room.speakers").await),
        (Some("co"), vec!["co", "host"])
    );
    assert_eq!(
        speakers(&host.event("room.speakers").await).1,
        vec!["co", "host"]
    );

    // No change, no event; silence empties `speaking`, the floor stays.
    play(
        &media,
        SpeakerUpdate::Speaking(vec![host_mic.clone(), co_mic]),
    )
    .await;
    play(&media, SpeakerUpdate::Dominant("unknown-producer".into())).await;
    play(&media, SpeakerUpdate::Speaking(vec![])).await;
    assert_eq!(
        speakers(&viewer.event("room.speakers").await),
        (Some("co"), vec![])
    );
    assert!(
        !viewer.seen().await.contains(&"room.speakers".to_owned()),
        "only on change"
    );
}

#[tokio::test]
async fn leaving_clears_and_joiners_catch_up() {
    let (engine, media, _host, mut co, mut viewer, host_mic, co_mic) = room().await;
    play(
        &media,
        SpeakerUpdate::Speaking(vec![host_mic, co_mic.clone()]),
    )
    .await;
    play(&media, SpeakerUpdate::Dominant(co_mic)).await;
    viewer.event("room.speakers").await;
    viewer.event("room.speakers").await;

    let mut late = Client::connect(&engine);
    late.join("r", "late", "audience").await;
    assert_eq!(
        speakers(&late.event("room.speakers").await),
        (Some("co"), vec!["co", "host"]),
        "a joiner gets who is talking now"
    );

    co.ok("room.leave", json!({})).await;
    assert_eq!(
        speakers(&viewer.event("room.speakers").await),
        (None, vec!["host"])
    );
}
