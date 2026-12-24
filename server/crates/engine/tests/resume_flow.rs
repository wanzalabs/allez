//! Reconnect paths: resume with diff, takeover, replace, stale
//! connections, silence timeout.

mod support;

use std::time::Duration;

use support::{engine, fast_config, token, Client};

fn types(diff: &serde_json::Value) -> Vec<&str> {
    diff.as_array().unwrap().iter().filter_map(|e| e["t"].as_str()).collect()
}

#[tokio::test]
async fn resume_gets_a_diff_and_peers_see_reconnecting_not_left() {
    let engine = engine(fast_config());
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let mut viewer = Client::connect(&engine);
    viewer.join("r", "viewer", "audience").await;
    host.event("participant.joined").await; // setup, before the drop
    let (session, rev) = (viewer.session_id.clone(), viewer.rev);

    viewer.drop_socket();
    assert_eq!(host.event("participant.reconnecting").await["user_id"], "viewer");
    host.publish_camera().await; // happens while the viewer is away

    let mut back = Client::connect(&engine);
    let (kind, reply) = back.join_with(token("r", "viewer", "audience"), "d-viewer", Some((&session, rev))).await;
    assert_eq!(kind, "ok", "{reply}");
    assert_eq!(reply["resumed"], true);
    assert_eq!(reply["session_id"], session.as_str(), "session id survives resume");
    assert!(reply["snapshot"].is_null(), "diff instead of snapshot");
    assert_eq!(types(&reply["diff"]), ["participant.reconnecting", "track.published", "participant.reconnected"]);

    assert_eq!(host.event("participant.reconnected").await["user_id"], "viewer");
    let seen = host.seen().await;
    assert!(!seen.iter().any(|t| t == "participant.left" || t == "participant.joined"), "no left/joined: {seen:?}");
}

#[tokio::test]
async fn resume_from_a_rev_no_longer_buffered_gets_a_snapshot() {
    let config = support::EngineConfigExt::with_history(fast_config(), 1);
    let engine = engine(config);
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let mut viewer = Client::connect(&engine);
    viewer.join("r", "viewer", "audience").await;
    let (session, rev) = (viewer.session_id.clone(), viewer.rev);
    viewer.drop_socket();
    host.event("participant.reconnecting").await;
    host.publish_camera().await;

    let mut back = Client::connect(&engine);
    let (_, reply) = back.join_with(token("r", "viewer", "audience"), "d-viewer", Some((&session, rev))).await;
    assert_eq!(reply["resumed"], false);
    assert_eq!(reply["snapshot"]["tracks"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn same_device_replaces_a_live_connection() {
    let engine = engine(fast_config());
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let mut old = Client::connect(&engine);
    old.join("r", "viewer", "audience").await;
    host.event("participant.joined").await; // setup

    // e.g. wifi -> cellular: the server still thinks the old socket is open.
    let mut new = Client::connect(&engine);
    let (kind, _) = new.join_with(token("r", "viewer", "audience"), "d-viewer", None).await;
    assert_eq!(kind, "ok");
    assert_eq!(old.closed().await, 4009, "old connection told it was replaced");

    // The old socket closing late must not mark the participant reconnecting.
    old.drop_socket();
    tokio::time::sleep(Duration::from_millis(400)).await; // longer than the grace period
    let seen = host.seen().await;
    assert!(!seen.iter().any(|t| t.starts_with("participant.")), "host saw nothing: {seen:?}");
    new.ok("media.capabilities", serde_json::json!({})).await;
}

#[tokio::test]
async fn takeover_after_drop_without_session_id() {
    let engine = engine(fast_config());
    let mut viewer = Client::connect(&engine);
    viewer.join("r", "viewer", "audience").await;
    viewer.drop_socket();
    tokio::time::sleep(Duration::from_millis(50)).await;

    let mut other = Client::connect(&engine);
    let (kind, reply) = other.join_with(token("r", "viewer", "audience"), "another-device", None).await;
    assert_eq!(kind, "ok", "{reply}");
    assert_eq!(reply["resumed"], false);
    assert!(reply["snapshot"].is_object());
}

#[tokio::test]
async fn silent_connection_is_closed_and_treated_as_a_drop() {
    let config = support::EngineConfigExt::with_silence(fast_config(), Duration::from_millis(200));
    let engine = engine(config);
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let mut quiet = Client::connect(&engine);
    quiet.join("r", "quiet", "audience").await;

    // The host keeps pinging (as the SDK does), so only `quiet` goes silent.
    let mut host_saw_it = false;
    for _ in 0..20 {
        if host.seen().await.iter().any(|t| t == "participant.reconnecting") {
            host_saw_it = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(quiet.closed().await, 4008, "keepalive timeout");
    assert!(host_saw_it, "host saw quiet go reconnecting");
}
