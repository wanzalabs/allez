//! Co-host invitations and role changes over real sessions.

mod support;

use std::time::Duration;

use serde_json::json;
use support::{engine, fast_config, token, Client};

fn now_ms() -> i64 {
    i64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis()).unwrap()
}

async fn room_of_three() -> (support::TestEngine, Client, Client, Client) {
    let engine = engine(fast_config());
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let mut viewer = Client::connect(&engine);
    viewer.join("r", "viewer", "audience").await;
    let mut bystander = Client::connect(&engine);
    bystander.join("r", "bystander", "audience").await;
    host.event("participant.joined").await;
    host.event("participant.joined").await;
    viewer.event("participant.joined").await;
    (engine, host, viewer, bystander)
}

fn has_invite_frames(seen: &[String]) -> bool {
    seen.iter().any(|t| t.starts_with("invite."))
}

async fn produce(c: &mut Client) -> String {
    let send = c.transport("send").await;
    let (_, reply) = c.request("media.produce", json!({ "transport_id": send, "kind": "video", "source": "camera", "rtp_parameters": { "codecs": [] } })).await;
    reply["code"].as_str().map_or_else(|| "ok".to_owned(), str::to_owned)
}

#[tokio::test]
async fn request_accept_promotes_and_bystanders_see_no_invites() {
    let (_engine, mut host, mut viewer, mut bystander) = room_of_three().await;
    assert_eq!(produce(&mut viewer).await, "forbidden", "audience can't publish");

    let created = viewer.ok("invite.create", json!({ "kind": "cohost_request", "message": "let me in" })).await;
    let invite_id = created["invite"]["invite_id"].as_str().unwrap().to_owned();
    assert_eq!(host.event("invite.created").await["invite"]["from"], "viewer");

    let answered = host.ok("invite.respond", json!({ "invite_id": invite_id, "accept": true })).await;
    assert_eq!((answered["invite"]["invite_id"].as_str(), answered["invite"]["status"].as_str()), (Some(invite_id.as_str()), Some("accepted")), "InviteResult");
    assert_eq!(viewer.event("invite.updated").await["status"], "accepted");
    let role = viewer.event("role.changed").await;
    assert_eq!((role["user_id"].as_str(), role["role"].as_str()), (Some("viewer"), Some("cohost")));
    assert!(role["caps"].as_array().unwrap().contains(&json!("publish:video")));
    assert_eq!(produce(&mut viewer).await, "ok", "co-host can publish");

    assert_eq!(bystander.event("role.changed").await["user_id"], "viewer", "role changes are public");
    let seen = bystander.seen().await;
    assert!(!has_invite_frames(&seen), "targeted delivery: {seen:?}");
}

#[tokio::test]
async fn demotion_stops_media_with_a_command_and_forbids_publishing() {
    let (_engine, mut host, mut viewer, _bystander) = room_of_three().await;
    host.ok("role.set", json!({ "user_id": "viewer", "role": "cohost" })).await;
    viewer.event("role.changed").await;
    assert_eq!(produce(&mut viewer).await, "ok");
    host.event("track.published").await;

    host.ok("role.set", json!({ "user_id": "viewer", "role": "audience" })).await;
    let unpublished = host.event("track.unpublished").await;
    assert_eq!(unpublished["reason"], "demoted");
    let stop = viewer.event("media.stop").await;
    assert_eq!(stop["reason"], "demoted");
    assert_eq!(stop["track_ids"].as_array().unwrap().len(), 1);
    assert_eq!(viewer.event("role.changed").await["role"], "audience");
    assert_eq!(produce(&mut viewer).await, "forbidden");

    assert_eq!(viewer.error_code("role.set", json!({ "user_id": "bystander", "role": "cohost" })).await, "forbidden", "needs moderate");
    assert_eq!(host.error_code("role.set", json!({ "user_id": "host", "role": "audience" })).await, "forbidden", "host is fixed");
}

#[tokio::test]
async fn resume_diffs_respect_invite_audiences() {
    let (engine, mut host, mut viewer, mut bystander) = room_of_three().await;
    let (b_session, b_rev) = (bystander.session_id.clone(), bystander.rev);
    let (v_session, v_rev) = (viewer.session_id.clone(), viewer.rev);
    bystander.drop_socket();
    viewer.drop_socket();
    host.event("participant.reconnecting").await;
    host.event("participant.reconnecting").await;

    host.ok("invite.create", json!({ "kind": "cohost_invite", "to": "viewer" })).await;

    let mut b = Client::connect(&engine);
    let (_, reply) = b.join_with(token("r", "bystander", "audience"), "d-bystander", Some((&b_session, b_rev))).await;
    let diff: Vec<String> = reply["diff"].as_array().unwrap().iter().map(|e| e["t"].as_str().unwrap().to_owned()).collect();
    assert_eq!(reply["resumed"], true);
    assert!(!has_invite_frames(&diff), "bystander's diff has no invitation: {diff:?}");

    let mut v = Client::connect(&engine);
    let (_, reply) = v.join_with(token("r", "viewer", "audience"), "d-viewer", Some((&v_session, v_rev))).await;
    let diff: Vec<String> = reply["diff"].as_array().unwrap().iter().map(|e| e["t"].as_str().unwrap().to_owned()).collect();
    assert!(diff.contains(&"invite.created".to_owned()), "the target's diff has it: {diff:?}");
}

#[tokio::test]
async fn promoted_cohost_resumes_and_can_still_publish() {
    let (engine, mut host, mut viewer, _bystander) = room_of_three().await;
    host.ok("role.set", json!({ "user_id": "viewer", "role": "cohost" })).await;
    viewer.event("role.changed").await;
    let (session, rev) = (viewer.session_id.clone(), viewer.rev);
    viewer.drop_socket();
    host.event("participant.reconnecting").await;

    let mut back = Client::connect(&engine);
    let (kind, reply) = back.join_with(token("r", "viewer", "audience"), "d-viewer", Some((&session, rev))).await;
    assert_eq!(kind, "ok");
    assert_eq!(reply["self"]["role"], "cohost", "role survives a resume (token said audience)");
    assert_eq!(produce(&mut back).await, "ok");
}

#[tokio::test]
async fn demoted_while_reconnecting_rejoins_as_audience() {
    let (engine, mut host, mut viewer, _bystander) = room_of_three().await;
    host.ok("role.set", json!({ "user_id": "viewer", "role": "cohost" })).await;
    viewer.event("role.changed").await;
    let (session, rev) = (viewer.session_id.clone(), viewer.rev);
    viewer.drop_socket();
    host.event("participant.reconnecting").await;
    host.ok("role.set", json!({ "user_id": "viewer", "role": "audience" })).await;

    let mut back = Client::connect(&engine);
    let (_, reply) = back.join_with(token("r", "viewer", "audience"), "d-viewer", Some((&session, rev))).await;
    assert_eq!(reply["self"]["role"], "audience");
    assert!(!reply["self"]["caps"].as_array().unwrap().contains(&json!("publish:video")));
    assert_eq!(produce(&mut back).await, "forbidden");
}

#[tokio::test(start_paused = true)]
async fn unanswered_invitations_time_out() {
    let config = support::EngineConfigExt::with_silence(fast_config(), Duration::from_secs(24 * 3600));
    let engine = engine(config);
    let wait = Duration::from_secs(3600);
    let mut host = Client::connect_waiting(&engine, wait);
    host.join("r", "host", "host").await;
    let mut viewer = Client::connect_waiting(&engine, wait);
    viewer.join("r", "viewer", "audience").await;

    host.ok("invite.create", json!({ "kind": "cohost_invite", "to": "viewer" })).await;
    viewer.event("invite.created").await;
    assert_eq!(viewer.event("invite.updated").await["status"], "timeout", "after 60 s of virtual time");
    assert_eq!(host.event("invite.updated").await["status"], "timeout");
}

#[tokio::test]
async fn a_cohost_steps_down_without_moderate_and_their_media_stops() {
    let (_engine, mut host, mut viewer, _bystander) = room_of_three().await;
    host.ok("role.set", json!({ "user_id": "viewer", "role": "cohost" })).await;
    viewer.event("role.changed").await;
    assert_eq!(produce(&mut viewer).await, "ok");

    viewer.ok("role.set", json!({ "user_id": "viewer", "role": "audience" })).await;
    assert_eq!(host.event("role.changed").await["role"], "cohost");
    let down = host.event("role.changed").await;
    assert_eq!((down["user_id"].as_str(), down["role"].as_str(), down["by"].as_str()), (Some("viewer"), Some("audience"), Some("viewer")));
    assert_eq!(produce(&mut viewer).await, "forbidden", "watching again");
}

#[tokio::test]
async fn everyone_is_told_the_same_start_time() {
    let engine = engine(fast_config());
    let before = now_ms();
    let mut host = Client::connect(&engine);
    let first = host.join("r", "host", "host").await;
    tokio::time::sleep(Duration::from_millis(30)).await;
    let mut viewer = Client::connect(&engine);
    let second = viewer.join("r", "viewer", "audience").await;
    let started = first["room"]["started_at"].as_i64().expect("told when it started");
    assert!((before..=now_ms()).contains(&started));
    assert_eq!(second["room"]["started_at"], started, "not when they joined");
}
