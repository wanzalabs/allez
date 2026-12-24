//! A hidden person sees the room; nobody in it sees them.

mod support;

use serde_json::{json, Value};
use support::{engine, fast_config, token, Client};

fn people(reply: &Value) -> Vec<&str> {
    let mut ids: Vec<&str> = reply["snapshot"]["participants"].as_array().unwrap().iter().filter_map(|p| p["user_id"].as_str()).collect();
    ids.sort_unstable();
    ids
}

#[tokio::test]
async fn nobody_hears_of_a_hidden_person() {
    let engine = engine(fast_config());
    let mut host = Client::connect(&engine);
    let first = host.join("r", "host", "host").await;

    let mut watcher = Client::connect(&engine);
    let (_, reply) = watcher.join_with(token("r", "watcher", "hidden"), "d-1", None).await;
    assert_eq!(people(&reply), ["host", "watcher"], "they see everyone, themself included");
    let mut other = Client::connect(&engine);
    assert_eq!(people(&other.join("r", "watcher-2", "hidden").await), ["host", "watcher-2"], "not each other");
    let mut ann = Client::connect(&engine);
    assert_eq!(people(&ann.join("r", "ann", "audience").await), ["ann", "host"]);

    assert_eq!(watcher.event("participant.joined").await["participant"]["user_id"], "ann");
    host.publish_camera().await;
    watcher.event("track.published").await;

    // Dropping, coming back, and leaving: all of it unseen.
    watcher.drop_socket();
    let mut back = Client::connect(&engine);
    assert_eq!(back.join_with(token("r", "watcher", "hidden"), "d-1", None).await.0, "ok");
    back.ok("room.leave", json!({})).await;
    other.ok("room.leave", json!({})).await;
    ann.ok("room.leave", json!({})).await;

    assert_eq!(host.event("participant.joined").await["participant"]["user_id"], "ann", "the first news of anyone");
    assert_eq!(host.event("participant.left").await["user_id"], "ann");
    let seen = host.seen().await;
    assert!(!seen.iter().any(|t| t.starts_with("participant.") || t.starts_with("role.")), "{seen:?}");

    // What a reconnecting client missed doesn't tell either.
    let session = first["session_id"].as_str().unwrap().to_owned();
    host.drop_socket();
    let mut again = Client::connect(&engine);
    let (_, reply) = again.join_with(token("r", "host", "host"), "d-host", Some((&session, first["snapshot"]["rev"].as_i64().unwrap()))).await;
    assert!(reply["diff"].is_array(), "{reply}");
    assert!(!reply.to_string().contains("watcher"), "{reply}");
}
