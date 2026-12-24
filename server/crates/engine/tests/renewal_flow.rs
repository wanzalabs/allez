//! Token renewal and expiry, on paused (virtual) tokio time: no real waiting.

mod support;

use std::time::Duration;

use serde_json::json;
use support::{engine, fast_config, now_secs, token, token_exp, Client, EngineConfigExt};

/// Long silence timeout so only token timers fire; long receive bound because
/// paused time auto-advances to the next timer.
fn setup() -> support::TestEngine {
    engine(fast_config().with_silence(Duration::from_secs(24 * 3600)))
}

const WAIT: Duration = Duration::from_secs(3600);

#[tokio::test(start_paused = true)]
async fn warns_before_expiry_and_renewal_keeps_the_connection() {
    let engine = setup();
    let mut c = Client::connect_waiting(&engine, WAIT);
    let (kind, _) = c.join_with(token_exp("r", "u", "host", now_secs() + 90), "d-u", None).await;
    assert_eq!(kind, "ok");

    let warning = c.event("auth.expiring").await; // time jumps to exp - 60 s
    assert!(warning["in_ms"].as_i64().unwrap() <= 60_000);

    let renewed = c.ok("auth.renew", json!({ "token": token("r", "u", "host") })).await;
    assert!(renewed["exp"].as_u64().unwrap() > now_secs() + 3000);

    tokio::time::sleep(Duration::from_secs(120)).await; // well past the old expiry
    c.ok("media.capabilities", json!({})).await; // still connected
}

#[tokio::test(start_paused = true)]
async fn renewal_for_another_user_is_forbidden() {
    let engine = setup();
    let mut c = Client::connect_waiting(&engine, WAIT);
    c.join("r", "u", "host").await;
    assert_eq!(c.error_code("auth.renew", json!({ "token": token("r", "someone-else", "host") })).await, "forbidden");
    assert_eq!(c.error_code("auth.renew", json!({ "token": token("other-room", "u", "host") })).await, "forbidden");
}

#[tokio::test(start_paused = true)]
async fn expiry_closes_4001_and_the_participant_leaves() {
    let engine = setup();
    let mut peer = Client::connect_waiting(&engine, WAIT);
    peer.join("r", "peer", "audience").await;
    let mut c = Client::connect_waiting(&engine, WAIT);
    let (kind, _) = c.join_with(token_exp("r", "u", "host", now_secs() + 90), "d-u", None).await;
    assert_eq!(kind, "ok");

    assert_eq!(c.closed().await, 4001);
    let left = peer.event("participant.left").await;
    assert_eq!((left["user_id"].as_str(), left["reason"].as_str()), (Some("u"), Some("timeout")), "no grace for an expired grant");
}
