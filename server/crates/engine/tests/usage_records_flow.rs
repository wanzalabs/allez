//! Usage records: a room reports what it used every
//! `usage_every` and once more as it ends; the records add up to its
//! `usage.room`, and carry its project.

mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use allez_engine::events::{EventSink, Events, UsageRecord, UsageSink};
use allez_engine::EngineConfig;
use allez_protocol as wire;
use support::{engine_with_media, fast_config, Client};

#[derive(Debug, Default)]
struct Records(Mutex<Vec<UsageRecord>>);

impl UsageSink for Records {
    fn record(&self, record: UsageRecord) {
        self.0.lock().unwrap().push(record);
    }
}

#[derive(Debug, Default)]
struct Events_(Mutex<Vec<wire::WebhookEvent>>);

impl EventSink for Events_ {
    fn send(&self, _project: &allez_domain::ProjectId, _session: &str, event: wire::WebhookEvent) {
        self.0.lock().unwrap().push(event);
    }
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
async fn records_every_window_add_up_to_the_rooms_usage() {
    let records = Arc::new(Records::default());
    let events = Arc::new(Events_::default());
    let config = EngineConfig { events: Events { sink: Some(events.clone()), app: "a".into(), usage: Some(records.clone()), quality: None }, usage_every: Duration::from_millis(100), ..fast_config() };
    let (engine, media) = engine_with_media(config);
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    host.publish_camera().await;
    let mut viewer = Client::connect(&engine);
    viewer.join("r", "viewer", "audience").await;
    let recv = viewer.transport("recv").await;
    tokio::time::sleep(Duration::from_millis(450)).await;
    media.set_bytes_sent(&recv, 4_242);
    engine.room_end("r").await.unwrap();
    until("the last record", || records.0.lock().unwrap().last().is_some_and(|r| r.last)).await;

    let all = records.0.lock().unwrap().clone();
    assert!(all.len() >= 4, "a record every 100 ms, then the last: {}", all.len());
    assert!(all.iter().all(|r| r.project == "default" && r.room == "r"));
    assert_eq!(all.iter().filter(|r| r.last).count(), 1, "one last record");
    assert!(all[0].session.starts_with("rs_") && all.iter().all(|r| r.session == all[0].session), "one session");
    let ids: std::collections::HashSet<_> = all.iter().map(|r| &r.id).collect();
    assert_eq!(ids.len(), all.len(), "each has its own id");
    // Windows follow each other with no gap or overlap.
    for pair in all.windows(2) {
        assert_eq!(pair[1].from_ms, pair[0].to_ms);
    }
    // They add up to what usage.room says.
    let usage = {
        let events = events.0.lock().unwrap();
        let e = events.iter().find(|e| e.r#type == wire::WebhookType::UsageRoom).expect("usage.room");
        let wire::WebhookEventData::WhUsage(u) = &e.data else { panic!("usage data") };
        u.clone()
    };
    let sum = |f: fn(&UsageRecord) -> f64| all.iter().map(f).sum::<f64>();
    assert!((sum(|r| r.video_minutes) - usage.participant_minutes.video).abs() < 1e-9, "video");
    assert!((sum(|r| r.data_minutes) - usage.participant_minutes.data).abs() < 1e-9, "data");
    assert!(usage.participant_minutes.video > 0.0);
    assert_eq!(all.iter().map(|r| r.bytes_out).sum::<u64>(), 4_242, "bytes, in the last record");
    assert_eq!(i64::try_from(all.iter().map(|r| r.bytes_out).sum::<u64>()).unwrap(), usage.bytes_out);
}

#[tokio::test]
async fn a_quiet_room_sends_no_empty_records() {
    let records = Arc::new(Records::default());
    let config = EngineConfig { events: Events { usage: Some(records.clone()), ..Events::default() }, usage_every: Duration::from_millis(50), empty_timeout: Duration::from_secs(5), ..fast_config() };
    let (engine, _media) = engine_with_media(config);
    engine.room_create("quiet", allez_domain::Policy::default()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(records.0.lock().unwrap().is_empty(), "nobody in it: nothing to bill");
    engine.room_end("quiet").await.unwrap();
    until("the last record", || records.0.lock().unwrap().iter().any(|r| r.last)).await;
    let all = records.0.lock().unwrap().clone();
    assert_eq!(all.len(), 1, "only the closing record");
    assert!(all[0].video_minutes == 0.0 && all[0].bytes_out == 0);
}
