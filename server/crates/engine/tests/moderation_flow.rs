//! Moderation over real sessions.

mod support;

use serde_json::{json, Value};
use support::{engine_with_media, fast_config, token, Client, TestEngine};

async fn room() -> (TestEngine, allez_media::fake::FakeEngine, Client, Client, Client) {
    let (engine, media) = engine_with_media(fast_config());
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let mut co = Client::connect(&engine);
    co.join("r", "co", "cohost").await;
    let mut viewer = Client::connect(&engine);
    viewer.join("r", "viewer", "audience").await;
    host.event("participant.joined").await;
    host.event("participant.joined").await;
    (engine, media, host, co, viewer)
}

async fn error(c: &mut Client, t: &str, d: Value) -> (String, Option<String>) {
    let (kind, payload) = c.request(t, d).await;
    assert_eq!(kind, "error", "{t} unexpectedly succeeded: {payload}");
    (payload["code"].as_str().unwrap().to_owned(), payload["reason"].as_str().map(str::to_owned))
}

#[tokio::test]
async fn kick_with_ban_closes_4003_and_refuses_rejoin() {
    let (engine, _media, mut host, _co, mut viewer) = room().await;
    host.ok("participant.kick", json!({ "user_id": "viewer", "reason": "spam", "ban_ms": 60_000 })).await;

    assert_eq!(viewer.closed().await, 4003);
    let kicked = viewer.event("room.kicked").await;
    assert_eq!(kicked["reason"], "spam");
    assert!(kicked["ban_until"].as_i64().is_some(), "kicked arrives before the close: {kicked}");
    assert_eq!(host.event("participant.left").await["reason"], "kicked");

    let mut again = Client::connect(&engine);
    let (kind, reply) = again.join_with(token("r", "viewer", "audience"), "d-viewer", None).await;
    assert_eq!((kind.as_str(), reply["code"].as_str(), reply["reason"].as_str()), ("error", Some("forbidden"), Some("banned")));
}

#[tokio::test]
async fn kick_without_ban_allows_rejoin_and_needs_moderate() {
    let (engine, _media, mut host, mut co, mut viewer) = room().await;
    assert_eq!(error(&mut co, "participant.kick", json!({ "user_id": "viewer" })).await.0, "forbidden");
    assert_eq!(error(&mut host, "participant.kick", json!({ "user_id": "host" })).await.0, "forbidden");
    host.ok("participant.kick", json!({ "user_id": "viewer" })).await;
    assert_eq!(viewer.closed().await, 4003);
    Client::connect(&engine).join("r", "viewer", "audience").await;
}

#[tokio::test]
async fn mute_pauses_the_producer_and_holds_until_allowed() {
    let (_engine, media, mut host, mut co, mut viewer) = room().await;
    let track = co.publish_camera().await;
    host.event("track.published").await;

    host.ok("media.mute", json!({ "user_id": "co", "kind": "video" })).await;
    let updated = host.event("track.updated").await;
    assert_eq!((updated["track_id"].as_str(), updated["paused"].as_bool()), (Some(track.as_str()), Some(true)));
    let muted = co.event("media.muted").await;
    assert_eq!((muted["by"].as_str(), muted["allow_unmute"].as_bool()), (Some("host"), Some(false)));
    assert!(media.paused_producers().contains(&track), "server stops forwarding");
    assert!(!viewer.seen().await.contains(&"media.muted".to_owned()), "media.muted is for the target only");

    assert_eq!(error(&mut co, "media.resume", json!({ "track_id": track })).await, ("forbidden".into(), Some("muted_by_moderator".into())));
    host.ok("media.mute", json!({ "user_id": "co", "kind": "video", "allow_unmute": true })).await;
    assert_eq!(co.event("media.unmute_allowed").await["kind"], "video");
    assert!(media.paused_producers().contains(&track), "lifting the hold does not switch cameras on");

    co.ok("media.resume", json!({ "track_id": track })).await;
    assert_eq!(host.event("track.updated").await["paused"], false);
    assert!(!media.paused_producers().contains(&track));
}

#[tokio::test]
async fn asking_to_unmute_reaches_the_target_only() {
    let (_engine, media, mut host, mut co, mut viewer) = room().await;
    let track = co.publish_camera().await;
    host.ok("media.mute", json!({ "user_id": "co", "kind": "video" })).await;
    host.ok("media.ask_unmute", json!({ "kind": "video" })).await;
    let asked = co.event("media.unmute_asked").await;
    assert_eq!((asked["kind"].as_str(), asked["by"].as_str()), (Some("video"), Some("host")));
    assert!(!viewer.seen().await.contains(&"media.unmute_asked".to_owned()));
    assert!(media.paused_producers().contains(&track), "asking switches nothing on");
    co.ok("media.resume", json!({ "track_id": track })).await;
    assert_eq!(error(&mut co, "media.ask_unmute", json!({ "kind": "video" })).await.0, "forbidden");
}

#[tokio::test]
async fn owner_pause_and_paused_produce() {
    let (_engine, media, mut host, mut co, _viewer) = room().await;
    let track = co.publish_camera().await;
    co.ok("media.pause", json!({ "track_id": track })).await;
    assert_eq!(host.event("track.updated").await["paused"], true);
    assert!(media.paused_producers().contains(&track));
    assert_eq!(error(&mut host, "media.resume", json!({ "track_id": track })).await.0, "forbidden", "only the owner");

    // A republish of a switched-off camera stays off.
    let send = co.transport("send").await;
    let produced = co.ok("media.produce", json!({ "transport_id": send, "kind": "video", "source": "screen", "rtp_parameters": { "codecs": [] }, "paused": true })).await;
    let second = produced["track_id"].as_str().unwrap().to_owned();
    assert!(media.paused_producers().contains(&second));
}

#[tokio::test]
async fn mute_survives_reconnect_and_reproduce() {
    let (engine, media, mut host, mut co, _viewer) = room().await;
    co.publish_camera().await;
    host.ok("media.mute", json!({ "user_id": "co", "kind": "video" })).await;
    co.event("media.muted").await;

    // Fresh connection (no resume): a snapshot can't carry the mute, so a
    // reminder follows the join reply.
    co.drop_socket();
    let mut back = Client::connect(&engine);
    back.join("r", "co", "cohost").await;
    assert_eq!(back.event("media.muted").await["allow_unmute"], false);

    let track = back.publish_camera().await;
    assert!(media.paused_producers().contains(&track), "re-produced track starts paused");
    let (code, reason) = error(&mut back, "media.resume", json!({ "track_id": track })).await;
    assert_eq!((code.as_str(), reason.as_deref()), ("forbidden", Some("muted_by_moderator")));
}

#[tokio::test]
async fn mute_all_reaches_every_target() {
    let (_engine, _media, mut host, mut co, mut viewer) = room().await;
    host.ok("media.mute_all", json!({ "kind": "audio", "roles": ["cohost", "audience"] })).await;
    assert_eq!(co.event("media.muted").await["kind"], "audio");
    assert_eq!(viewer.event("media.muted").await["kind"], "audio");
    assert!(!host.seen().await.contains(&"media.muted".to_owned()));
}

#[tokio::test]
async fn end_room_closes_everyone_and_refuses_joins() {
    let (engine, _media, mut host, mut co, mut viewer) = room().await;
    assert_eq!(error(&mut co, "room.end", json!({})).await.0, "forbidden");
    host.ok("room.end", json!({})).await;
    for c in [&mut host, &mut co, &mut viewer] {
        assert_eq!(c.closed().await, 4010);
        assert_eq!(c.event("room.ended").await["reason"], "host_ended");
    }
    let mut late = Client::connect(&engine);
    let (kind, reply) = late.join_with(token("r", "late", "audience"), "d-late", None).await;
    assert_eq!((kind.as_str(), reply["code"].as_str()), ("error", Some("room_closed")));
}

#[tokio::test]
async fn resumed_muted_participant_gets_no_duplicate_mute() {
    let (engine, _media, mut host, mut co, _viewer) = room().await;
    host.ok("media.mute", json!({ "user_id": "co", "kind": "video" })).await;
    assert!(co.event("media.muted").await["rev"].as_i64().is_some(), "media.muted carries rev");
    let (session, rev) = (co.session_id.clone(), co.rev);

    co.drop_socket();
    let mut back = Client::connect(&engine);
    let (kind, reply) = back.join_with(token("r", "co", "cohost"), "d-co", Some((&session, rev))).await;
    assert_eq!((kind.as_str(), reply["resumed"].as_bool()), ("ok", Some(true)), "{reply}");
    let replayed: Vec<_> = reply["diff"].as_array().unwrap().iter().filter(|e| e["t"] == "media.muted").collect();
    assert!(replayed.is_empty(), "already seen: {replayed:?}");
    assert!(!back.seen().await.contains(&"media.muted".to_owned()), "no reminder on a diff resume");
}

#[tokio::test]
async fn unpublish_closes_the_producer_and_tells_everyone() {
    let (_engine, media, mut host, mut co, _viewer) = room().await;
    let track = co.publish_camera().await;
    host.event("track.published").await;
    assert_eq!(error(&mut host, "media.unpublish", json!({ "track_id": track })).await.0, "forbidden", "only the owner");

    co.ok("media.unpublish", json!({ "track_id": track })).await;
    let gone = host.event("track.unpublished").await;
    assert_eq!((gone["track_id"].as_str(), gone["reason"].as_str()), (Some(track.as_str()), Some("unpublished")));
    assert!(media.closed_producers().contains(&track), "the server closed the producer");
    assert_eq!(error(&mut co, "media.unpublish", json!({ "track_id": track })).await.0, "not_found", "already gone");
}

#[tokio::test]
async fn owner_sets_a_video_track_orientation() {
    let (engine, _media, mut host, mut co, _viewer) = room().await;
    let track = co.publish_camera().await;
    host.event("track.published").await;
    co.ok("media.set_orientation", json!({ "track_id": track, "orientation": "portrait" })).await;
    let updated = host.event("track.updated").await;
    assert_eq!((updated["track_id"].as_str(), updated["orientation"].as_str()), (Some(track.as_str()), Some("portrait")));
    assert!(updated.get("paused").is_none(), "only what changed");
    // The same again: nothing to tell.
    co.ok("media.set_orientation", json!({ "track_id": track, "orientation": "portrait" })).await;
    assert!(!host.seen().await.contains(&"track.updated".to_owned()), "unchanged: no event");
    assert_eq!(error(&mut host, "media.set_orientation", json!({ "track_id": track, "orientation": "landscape" })).await.0, "forbidden", "only the owner");
    // A late joiner's snapshot has it.
    let snap = Client::connect(&engine).join("r", "late", "audience").await;
    let t = snap["snapshot"]["tracks"].as_array().unwrap().iter().find(|t| t["track_id"] == track.as_str()).unwrap().clone();
    assert_eq!(t["orientation"], "portrait");
}
