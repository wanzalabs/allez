//! `participant.update`: changing your own name and metadata while live.

mod support;

use allez_auth::{Claims, Hs256};
use serde_json::{json, Value};
use support::{engine, fast_config, now_secs, Client, SECRET};

fn guest_token(caps: &[&str]) -> String {
    let claims = Claims {
        iss: "test".into(),
        sub: "ann".into(),
        name: Some("Guest".into()),
        room: "r".into(),
        role: "audience".into(),
        caps: Some(caps.iter().map(|c| (*c).to_owned()).collect()),
        meta: json!({ "avatar": "a.png" }).as_object().cloned(),
        iat: now_secs(),
        exp: now_secs() + 3600,
    };
    Hs256::new(SECRET).unwrap().sign(&claims).unwrap()
}

fn ann(snapshot: &Value) -> (&str, &Value) {
    let ann = snapshot["participants"].as_array().unwrap().iter().find(|p| p["user_id"] == "ann").unwrap();
    (ann["name"].as_str().unwrap(), &ann["meta"])
}

#[tokio::test]
async fn everyone_sees_the_new_name_and_picture() {
    let engine = engine(fast_config());
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let mut guest = Client::connect(&engine);
    guest.join_with(guest_token(&["subscribe", "self:update"]), "d", None).await;
    let joined = host.event("participant.joined").await;
    assert_eq!((&joined["participant"]["name"], &joined["participant"]["meta"]), (&json!("Guest"), &json!({ "avatar": "a.png" })), "the token's meta is shown");

    guest.ok("participant.update", json!({ "name": "Sara" })).await;
    let changes = host.event("participant.updated").await;
    assert_eq!((&changes["user_id"], &changes["changes"]), (&json!("ann"), &json!({ "name": "Sara" })));
    assert_eq!(guest.event("participant.updated").await["changes"]["name"], "Sara", "themself too");
    guest.ok("participant.update", json!({ "meta": { "avatar": "b.png" } })).await;
    assert_eq!(host.event("participant.updated").await["changes"], json!({ "meta": { "avatar": "b.png" } }));

    // Someone who comes later, and a connection that drops.
    let mut late = Client::connect(&engine);
    let reply = late.join("r", "late", "audience").await;
    assert_eq!(ann(&reply["snapshot"]), ("Sara", &json!({ "avatar": "b.png" })));
    guest.drop_socket();
    let mut back = Client::connect(&engine);
    let (_, reply) = back.join_with(guest_token(&["subscribe", "self:update"]), "d", None).await;
    assert_eq!(ann(&reply["snapshot"]).0, "Sara", "a network blip doesn't undo it");
}

#[tokio::test]
async fn refusals() {
    let engine = engine(fast_config());
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    assert_eq!(host.error_code("participant.update", json!({ "name": "x" })).await, "forbidden", "not even a host, without the capability");

    let mut guest = Client::connect(&engine);
    guest.join_with(guest_token(&["self:update"]), "d", None).await;
    assert_eq!(guest.error_code("participant.update", json!({ "name": " " })).await, "bad_request");
    assert_eq!(guest.error_code("participant.update", json!({ "meta": { "a": "x".repeat(2048) } })).await, "too_large");
    assert_eq!(guest.error_code("participant.update", json!({ "meta": "text" })).await, "bad_request");
    let mut limited = 0;
    for i in 0..10 {
        limited += usize::from(guest.request("participant.update", json!({ "name": format!("n{i}") })).await.0 == "error");
    }
    assert!(limited >= 4, "5 a second: {limited} of 10 refused");
}
