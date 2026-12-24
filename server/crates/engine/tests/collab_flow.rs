//! Shared state and chat over real sessions.

mod support;

use serde_json::json;
use support::{engine, fast_config, token, Client};

async fn room_of_two() -> (support::TestEngine, Client, Client) {
    let engine = engine(fast_config());
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let mut viewer = Client::connect(&engine);
    viewer.join("r", "viewer", "audience").await;
    host.event("participant.joined").await;
    (engine, host, viewer)
}

#[tokio::test]
async fn state_round_trip_and_cas_conflict_between_clients() {
    let (engine, mut host, mut viewer) = room_of_two().await;

    let created = host.ok("state.set", json!({ "key": "agenda", "value": { "step": 1 } })).await;
    let rev = created["rev"].as_i64().unwrap();
    let changed = viewer.event("state.changed").await;
    assert_eq!((changed["key"].as_str(), changed["value"]["step"].as_i64()), (Some("agenda"), Some(1)));
    assert_eq!(changed["room_rev"], rev);

    assert_eq!(viewer.error_code("state.set", json!({ "key": "agenda", "value": 2 })).await, "forbidden", "audience may not write");
    assert_eq!(host.error_code("state.set", json!({ "key": "agenda", "value": 2 })).await, "conflict", "update needs if_rev");
    assert_eq!(host.error_code("state.set", json!({ "key": "agenda", "value": 2, "if_rev": rev - 1 })).await, "conflict");
    host.ok("state.set", json!({ "key": "agenda", "value": 2, "if_rev": rev })).await;
    assert_eq!(host.error_code("state.set", json!({ "key": "agenda", "value": null, "if_rev": rev })).await, "bad_request", "null is a delete");

    host.ok("state.delete", json!({ "key": "agenda" })).await;
    viewer.event("state.changed").await; // the update
    assert!(viewer.event("state.changed").await["value"].is_null(), "the delete");

    let mut late = Client::connect(&engine);
    host.ok("state.set", json!({ "key": "pinned", "value": "hello" })).await;
    let joined = late.join("r", "late", "audience").await;
    assert_eq!(joined["snapshot"]["state"]["pinned"]["value"], "hello", "late joiner gets state");
    assert_eq!(joined["room"]["policy"]["chat_history"], 50, "effective policy is sent");
}

#[tokio::test]
async fn chat_fans_out_and_is_idempotent() {
    let (_engine, mut host, mut viewer) = room_of_two().await;

    let sent = viewer.ok("chat.send", json!({ "text": "hi host", "client_msg_id": "c1", "mentions": ["host", "ghost"] })).await;
    let id = sent["message_id"].as_str().unwrap().to_owned();
    let msg = host.event("chat.message").await;
    assert_eq!((msg["message_id"].as_str(), msg["text"].as_str()), (Some(id.as_str()), Some("hi host")));
    assert_eq!(msg["mentions"], json!(["host"]));
    assert!(msg["rev"].as_i64().is_some(), "chat carries the room rev");

    let again = viewer.ok("chat.send", json!({ "text": "hi host", "client_msg_id": "c1" })).await;
    assert_eq!(again["message_id"], id.as_str(), "retry returns the original");
    let seen = host.seen().await;
    assert!(!seen.contains(&"chat.message".to_owned()), "no second broadcast: {seen:?}");

    assert_eq!(viewer.error_code("chat.delete", json!({ "message_id": id })).await, "forbidden");
    host.ok("chat.delete", json!({ "message_id": id })).await;
    assert_eq!(viewer.event("chat.deleted").await["message_id"], id.as_str());
}

#[tokio::test]
async fn chat_history_pages_and_late_joiners_get_the_tail() {
    let (engine, _host, mut viewer) = room_of_two().await;
    for i in 0..4 {
        viewer.ok("chat.send", json!({ "text": format!("m{i}"), "client_msg_id": format!("c{i}") })).await;
    }
    let page = viewer.ok("chat.history", json!({ "limit": 3 })).await;
    let texts: Vec<_> = page["messages"].as_array().unwrap().iter().map(|m| m["text"].as_str().unwrap().to_owned()).collect();
    assert_eq!(texts, ["m1", "m2", "m3"]);
    assert_eq!(page["has_more"], true);

    let mut late = Client::connect(&engine);
    let joined = late.join("r", "late", "audience").await;
    assert_eq!(joined["snapshot"]["chat_tail"].as_array().unwrap().len(), 4);
}

#[tokio::test]
async fn chat_is_rate_limited() {
    let (_engine, _host, mut viewer) = room_of_two().await;
    for i in 0..5 {
        viewer.ok("chat.send", json!({ "text": "x", "client_msg_id": format!("burst{i}") })).await;
    }
    let (kind, err) = viewer.request("chat.send", json!({ "text": "x", "client_msg_id": "over" })).await;
    assert_eq!((kind.as_str(), err["code"].as_str()), ("error", Some("rate_limited")));
    assert!(err["retry_after_ms"].as_i64().unwrap() > 0);
}

#[tokio::test]
async fn chat_sent_while_away_arrives_in_the_resume_diff() {
    let (engine, mut host, mut viewer) = room_of_two().await;
    let (session, rev) = (viewer.session_id.clone(), viewer.rev);
    viewer.drop_socket();
    host.event("participant.reconnecting").await;
    host.ok("chat.send", json!({ "text": "you missed this", "client_msg_id": "h1" })).await;
    host.ok("state.set", json!({ "key": "agenda", "value": 7 })).await;

    let mut back = Client::connect(&engine);
    let (kind, reply) = back.join_with(token("r", "viewer", "audience"), "d-viewer", Some((&session, rev))).await;
    assert_eq!(kind, "ok");
    assert_eq!(reply["resumed"], true);
    let diff: Vec<_> = reply["diff"].as_array().unwrap().iter().map(|e| e["t"].as_str().unwrap().to_owned()).collect();
    assert!(diff.contains(&"chat.message".to_owned()) && diff.contains(&"state.changed".to_owned()), "{diff:?}");
    assert_eq!(diff.iter().filter(|t| *t == "chat.message").count(), 1, "exactly once");
}
