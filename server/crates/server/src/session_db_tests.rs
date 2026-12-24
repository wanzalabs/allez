//! What goes out, read from the spool: with no database to take them, the
//! files stay.

use super::*;
use crate::outbox::waiting;
use crate::pg;

fn event(id: &str, kind: wire::WebhookType, at: i64, data: wire::WebhookEventData) -> wire::WebhookEvent {
    wire::WebhookEvent { id: id.into(), r#type: kind, created_at: at.try_into().unwrap(), app: "p_ann".into(), data }
}

fn room(ended: Option<i64>) -> wire::WebhookEventData {
    wire::WebhookEventData::WhRoom(wire::WhRoom { room_id: "lobby".into(), started_at: 1_000, ended_at: ended.map(|t| t.try_into().unwrap()), reason: ended.map(|_| "api".into()) })
}

fn spooled(spool: &std::path::Path) -> Vec<SessionEvent> {
    waiting(spool).iter().flat_map(|f| serde_json::from_slice::<Vec<SessionEvent>>(&std::fs::read(f).unwrap()).unwrap()).collect()
}

#[tokio::test]
async fn a_session_is_told_from_start_to_end_and_says_its_alive() {
    let spool = std::env::temp_dir().join(format!("allez-sessions-spool-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&spool);
    // Port 1: nobody answers.
    let sink = start(pg::config("URL", "postgres://me@127.0.0.1:1/none").unwrap(), spool.clone(), Duration::from_millis(40)).unwrap();
    let ann = ProjectId::new("p_ann");
    sink.send(&ann, "rs_1", event("ev_1", wire::WebhookType::RoomStarted, 1_001, room(None)));
    let joined = wire::WhParticipant { room_id: "lobby".into(), user_id: "bo".into(), session_id: "s_1".into(), role: wire::Role::Host, at: 1_500, reason: None };
    sink.send(&ann, "rs_1", event("ev_2", wire::WebhookType::ParticipantJoined, 1_500, wire::WebhookEventData::WhParticipant(joined)));
    // The same room name in a session nobody announced.
    sink.send(&ann, "rs_unknown", event("ev_x", wire::WebhookType::RoomEnded, 1_600, room(Some(1_600))));
    let alive = |all: &[SessionEvent]| all.iter().filter(|e| e.r#type == "room.alive").count();
    for _ in 0..500 {
        if alive(&spooled(&spool)) >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    sink.send(&ann, "rs_1", event("ev_3", wire::WebhookType::RoomEnded, 2_000, room(Some(2_000))));
    tokio::time::sleep(Duration::from_millis(100)).await;
    let settled = alive(&spooled(&spool));
    tokio::time::sleep(Duration::from_millis(200)).await;
    let all = spooled(&spool);
    assert!(settled >= 2, "it said it was alive");
    assert_eq!(alive(&all), settled, "and stopped once it ended");
    assert!(all.iter().all(|e| e.project == "p_ann" && e.session == "rs_1" && e.room == "lobby" && e.started_ms == 1_000), "{all:?}");
    let told: Vec<_> = all.iter().filter(|e| e.r#type != "room.alive").map(|e| (e.id.as_str(), e.r#type.as_str(), e.at_ms, e.data.clone())).collect();
    assert_eq!(
        told,
        [
            ("ev_1", "room.started", 1_001, serde_json::json!({})),
            ("ev_2", "participant.joined", 1_500, serde_json::json!({ "user_id": "bo", "session_id": "s_1", "role": "host" })),
            ("ev_3", "room.ended", 2_000, serde_json::json!({ "reason": "api" })),
        ]
    );
    std::fs::remove_dir_all(&spool).unwrap();
}

#[tokio::test]
async fn connection_quality_is_part_of_the_session() {
    use allez_engine::events::{Grade, Reason, Way};
    let spool = std::env::temp_dir().join(format!("allez-quality-spool-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&spool);
    let sink = start(pg::config("URL", "postgres://me@127.0.0.1:1/none").unwrap(), spool.clone(), Duration::from_secs(60)).unwrap();
    let ann = ProjectId::new("p_ann");
    let sample = |from_ms| QualitySample { from_ms, to_ms: from_ms + 10_000, grade: Grade::Poor, reasons: vec![Reason::UploadLoss], rtt_ms: Some(80.0), up: Some(Way { bitrate_bps: 900_000, loss: Some(0.071), jitter_ms: None }), down: None };
    sink.quality(&ann, "rs_1", "bo", vec![sample(500)]);
    EventSink::send(&sink, &ann, "rs_1", event("ev_1", wire::WebhookType::RoomStarted, 1_001, room(None)));
    sink.quality(&ann, "rs_1", "bo", vec![sample(2_000), sample(12_000)]);
    for _ in 0..500 {
        if spooled(&spool).len() >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let all = spooled(&spool);
    assert_eq!(all.len(), 2, "none of a session nobody announced: {all:?}");
    assert_eq!((all[1].r#type.as_str(), all[1].at_ms, all[1].started_ms), ("connection.quality", 22_000, 1_000));
    assert_eq!(
        all[1].data["samples"][0],
        serde_json::json!({ "from_ms": 2_000, "to_ms": 12_000, "grade": "poor", "reasons": ["upload_loss"], "rtt_ms": 80.0, "up": { "bitrate_bps": 900_000, "loss": 0.071 } })
    );
    assert_eq!(all[1].data["user_id"], "bo");
    std::fs::remove_dir_all(&spool).unwrap();
}
