//! Projects: one server, many projects, each with its own keys
//! and rooms. A room name means a different room in each project.

mod support;

use allez_auth::{Claims, Hs256, KeyStore};
use allez_domain::ProjectId;
use allez_engine::Engine;
use allez_media::fake::FakeEngine;
use serde_json::json;
use support::{fast_config, now_secs, token, Client, SECRET};

const ALICE: &[u8] = b"alice-secret-alice-secret-alice-secret";
const BOB: &[u8] = b"bob-secret-bob-secret-bob-secret-bob!!";

fn keys() -> KeyStore {
    let file = json!([
        { "project": "p_alice", "kid": "k_alice", "secret": std::str::from_utf8(ALICE).unwrap() },
        { "project": "p_bob", "kid": "k_bob", "secret": std::str::from_utf8(BOB).unwrap() },
    ]);
    KeyStore::single(SECRET).unwrap().with_file(&file.to_string()).unwrap()
}

fn signed(project: &str, kid: &str, secret: &[u8], room: &str, user: &str) -> String {
    let claims = Claims { iss: "app".into(), sub: user.into(), name: None, room: room.into(), role: "host".into(), caps: None, meta: None, iat: now_secs(), exp: now_secs() + 3600 };
    Hs256::key(ProjectId::new(project), Some(kid.into()), secret).unwrap().sign(&claims).unwrap()
}

fn people(reply: &serde_json::Value) -> Vec<String> {
    reply["snapshot"]["participants"].as_array().unwrap().iter().map(|p| p["user_id"].as_str().unwrap().to_owned()).collect()
}

#[tokio::test]
async fn the_same_room_name_is_a_different_room_in_each_project() {
    let engine = Engine::new(FakeEngine::default(), keys(), fast_config());
    let mut alice = Client::connect(&engine);
    let (kind, a) = alice.join_with(signed("p_alice", "k_alice", ALICE, "lobby", "ann"), "d-ann", None).await;
    assert_eq!(kind, "ok", "{a}");
    let mut bob = Client::connect(&engine);
    let (kind, b) = bob.join_with(signed("p_bob", "k_bob", BOB, "lobby", "ben"), "d-ben", None).await;
    assert_eq!(kind, "ok", "{b}");
    // A single-secret token (no kid): the default project's lobby.
    let mut plain = Client::connect(&engine);
    let (kind, c) = plain.join_with(token("lobby", "cal", "host"), "d-cal", None).await;
    assert_eq!(kind, "ok", "{c}");

    // Three rooms called lobby, each with only its own people.
    assert_eq!((people(&a), people(&b), people(&c)), (vec!["ann".to_owned()], vec!["ben".to_owned()], vec!["cal".to_owned()]));
    assert_eq!(a["room"]["id"], "lobby", "the wire shows the developer's name, nothing more");
    let mut rooms: Vec<(String, String)> = engine.inspect_rooms().await.iter().map(|r| (r["project"].as_str().unwrap().to_owned(), r["room"].as_str().unwrap().to_owned())).collect();
    rooms.sort();
    assert_eq!(rooms, [("default".into(), "lobby".into()), ("p_alice".into(), "lobby".into()), ("p_bob".into(), "lobby".into())]);

    // Chat in one project's lobby doesn't reach another's.
    alice.ok("chat.send", json!({ "text": "hello alice's lobby", "client_msg_id": "m1" })).await;
    let heard = alice.event("chat.message").await;
    assert_eq!(heard["text"], "hello alice's lobby");
    assert!(!bob.seen().await.iter().any(|t| t == "chat.message"), "bob's lobby is another room");

    // A token renewed with another project's key, same user and room name, is refused.
    let (kind, err) = alice.request("auth.renew", json!({ "token": signed("p_bob", "k_bob", BOB, "lobby", "ann") })).await;
    assert_eq!((kind.as_str(), err["code"].as_str()), ("error", Some("forbidden")), "{err}");
}

#[tokio::test]
async fn unknown_keys_and_forged_tokens_are_refused() {
    let engine = Engine::new(FakeEngine::default(), keys(), fast_config());
    let mut c = Client::connect(&engine);
    // Bob's secret presented as Alice's key.
    let (kind, err) = c.join_with(signed("p_alice", "k_alice", BOB, "lobby", "eve"), "d-eve", None).await;
    assert_eq!((kind.as_str(), err["code"].as_str()), ("error", Some("unauthorized")), "{err}");
    let mut d = Client::connect(&engine);
    let (kind, err) = d.join_with(signed("p_alice", "k_revoked", ALICE, "lobby", "eve"), "d-eve", None).await;
    assert_eq!((kind.as_str(), err["code"].as_str()), ("error", Some("unauthorized")), "{err}");
    assert_eq!(engine.room_count().await, 0);
}
