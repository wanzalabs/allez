//! A rejoin takes the new token's role and capabilities: the
//! reconnecting client sees them in `self`, peers get `role.changed`.

mod support;

use std::time::Duration;

use allez_domain as dom;
use serde_json::{json, Value};
use support::{engine, fast_config, token, token_caps, Client, TestEngine};

fn topic(name: &str) -> dom::DataTopic {
    dom::DataTopic { name: name.into(), delivery: dom::Delivery::Event, rate_in_millihz: 10_000, rate_out_millihz: 0, fanout: dom::Fanout::All, max_bytes: 32, aggregates: vec![], schema: None, record: false }
}

fn data_engine() -> TestEngine {
    let mut config = fast_config();
    config.silence_timeout = Duration::from_secs(30);
    config.policy.data = dom::DataPolicy::new(vec![topic("hr"), topic("score")]);
    engine(config)
}

fn bot_token(label: &str) -> String {
    token_caps("r", "bot", "audience", &["subscribe", &format!("publish:data:{label}")])
}

/// A caps list, sorted (the server's order isn't part of the contract).
fn caps(v: &Value) -> Vec<&str> {
    let mut caps: Vec<&str> = v.as_array().unwrap().iter().filter_map(Value::as_str).collect();
    caps.sort_unstable();
    caps
}

fn self_caps(reply: &Value) -> Vec<&str> {
    caps(&reply["self"]["caps"])
}

async fn host(engine: &TestEngine) -> Client {
    let mut host = Client::connect(engine);
    host.join("r", "host", "host").await;
    host
}

#[tokio::test]
async fn a_second_run_with_other_data_caps_gets_them() {
    // Seen with allez-databot: a rerun kept the first run's caps.
    let engine = data_engine();
    let mut host = host(&engine).await;
    let mut first = Client::connect(&engine);
    first.join_with(bot_token("score"), "d-run-1", None).await;
    host.event("participant.joined").await;
    first.drop_socket();
    host.event("participant.reconnecting").await;

    let mut second = Client::connect(&engine);
    let (kind, reply) = second.join_with(bot_token("hr"), "d-run-2", None).await;
    assert_eq!(kind, "ok", "{reply}");
    assert_eq!(self_caps(&reply), ["publish:data:hr", "subscribe"]);
    second.ok("data.open", json!({ "topic": "hr" })).await;
    assert_eq!(second.error_code("data.open", json!({ "topic": "score" })).await, "forbidden");

    host.event("participant.reconnected").await;
    let changed = host.event("role.changed").await;
    assert_eq!((changed["user_id"].as_str(), changed["role"].as_str(), changed["by"].as_str()), (Some("bot"), Some("audience"), Some("server")));
    assert_eq!(caps(&changed["caps"]), ["publish:data:hr", "subscribe"]);
}

#[tokio::test]
async fn a_replacing_connection_gets_the_new_caps() {
    let engine = data_engine();
    let mut host = host(&engine).await;
    let mut first = Client::connect(&engine);
    first.join_with(bot_token("score"), "d-bot", None).await;
    host.event("participant.joined").await;

    let mut second = Client::connect(&engine);
    let (kind, reply) = second.join_with(bot_token("hr"), "d-bot", None).await;
    assert_eq!(kind, "ok", "{reply}");
    assert_eq!(first.closed().await, 4009);
    assert_eq!(self_caps(&reply), ["publish:data:hr", "subscribe"]);
    assert_eq!(caps(&host.event("role.changed").await["caps"]), ["publish:data:hr", "subscribe"]);
}

#[tokio::test]
async fn a_resume_carries_the_role_change_in_its_diff() {
    let engine = data_engine();
    let mut host = host(&engine).await;
    let mut viewer = Client::connect(&engine);
    viewer.join_with(token("r", "viewer", "audience"), "d-viewer", None).await;
    host.event("participant.joined").await;
    let (session, rev) = (viewer.session_id.clone(), viewer.rev);
    viewer.drop_socket();
    host.event("participant.reconnecting").await;

    let mut back = Client::connect(&engine);
    let (kind, reply) = back.join_with(token("r", "viewer", "cohost"), "d-viewer", Some((&session, rev))).await;
    assert_eq!(kind, "ok", "{reply}");
    assert_eq!(reply["resumed"], true);
    assert_eq!(reply["self"]["role"], "cohost");
    let diff: Vec<&str> = reply["diff"].as_array().unwrap().iter().filter_map(|e| e["t"].as_str()).collect();
    assert_eq!(diff.last(), Some(&"role.changed"));
    assert_eq!(host.event("role.changed").await["role"], "cohost");
}

#[tokio::test]
async fn a_promotion_survives_a_resume_with_the_original_token() {
    let engine = data_engine();
    let mut host = host(&engine).await;
    let mut viewer = Client::connect(&engine);
    viewer.join_with(token("r", "viewer", "audience"), "d-viewer", None).await;
    host.ok("role.set", json!({ "user_id": "viewer", "role": "cohost" })).await;
    viewer.event("role.changed").await;
    host.event("role.changed").await;
    let (session, rev) = (viewer.session_id.clone(), viewer.rev);
    viewer.drop_socket();
    host.event("participant.reconnecting").await;

    let mut back = Client::connect(&engine);
    let (kind, reply) = back.join_with(token("r", "viewer", "audience"), "d-viewer", Some((&session, rev))).await;
    assert_eq!(kind, "ok", "{reply}");
    assert_eq!(reply["self"]["role"], "cohost");
    host.event("participant.reconnected").await;
    let seen = host.seen().await;
    assert!(!seen.iter().any(|t| t == "role.changed"), "no role change: {seen:?}");
}
