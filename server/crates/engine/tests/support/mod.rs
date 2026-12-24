//! Test harness: drive real engine sessions over channels with fake media.
#![allow(dead_code)]

use std::collections::VecDeque;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use allez_auth::{Claims, Hs256};
use allez_engine::{Engine, EngineConfig, Outbound};
use allez_media::fake::FakeEngine;
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio::time::timeout;

pub mod composite;

pub const SECRET: &[u8] = b"test-secret-test-secret-test-secret!";
pub type TestEngine = Engine<FakeEngine, Hs256>;

/// Short timings so lifecycle tests run in well under a second.
pub fn fast_config() -> EngineConfig {
    EngineConfig {
        empty_timeout: Duration::from_millis(200),
        resume_grace: Duration::from_millis(300),
        silence_timeout: Duration::from_secs(5),
        ..EngineConfig::default()
    }
}

pub fn engine(config: EngineConfig) -> TestEngine {
    Engine::new(FakeEngine::default(), Hs256::new(SECRET).unwrap(), config)
}

/// An engine plus a handle on its fake media (to inspect producers).
pub fn engine_with_media(config: EngineConfig) -> (TestEngine, FakeEngine) {
    let media = FakeEngine::default();
    (Engine::new(media.clone(), Hs256::new(SECRET).unwrap(), config), media)
}

pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

pub fn token_exp(room: &str, user: &str, role: &str, exp: u64) -> String {
    let claims = Claims { iss: "test".into(), sub: user.into(), name: None, room: room.into(), role: role.into(), caps: None, meta: None, iat: now_secs(), exp };
    Hs256::new(SECRET).unwrap().sign(&claims).unwrap()
}

pub fn token(room: &str, user: &str, role: &str) -> String {
    token_exp(room, user, role, now_secs() + 3600)
}

/// A token whose `caps` narrow the role (and may add data / state caps).
pub fn token_caps(room: &str, user: &str, role: &str, caps: &[&str]) -> String {
    let caps = Some(caps.iter().map(|c| (*c).to_owned()).collect());
    let claims = Claims { iss: "test".into(), sub: user.into(), name: None, room: room.into(), role: role.into(), caps, meta: None, iat: now_secs(), exp: now_secs() + 3600 };
    Hs256::new(SECRET).unwrap().sign(&claims).unwrap()
}

pub struct Client {
    tx: Option<mpsc::Sender<String>>,
    rx: mpsc::Receiver<Outbound>,
    pending: VecDeque<Value>,
    next_id: u32,
    wait: Duration,
    /// Last room revision seen (join snapshot / diff / events).
    pub rev: i64,
    pub session_id: String,
}

impl Client {
    pub fn connect<V: allez_auth::TokenVerifier + std::fmt::Debug>(engine: &Engine<FakeEngine, V>) -> Self {
        Self::connect_waiting(engine, Duration::from_secs(2))
    }

    /// `wait` bounds every receive. Use a long one under paused time.
    pub fn connect_waiting<V: allez_auth::TokenVerifier + std::fmt::Debug>(engine: &Engine<FakeEngine, V>, wait: Duration) -> Self {
        let (tx, inbound) = mpsc::channel(64);
        let (outbound, rx) = mpsc::channel(64);
        let engine = engine.clone();
        tokio::spawn(async move { engine.serve(inbound, outbound).await });
        Self { tx: Some(tx), rx, pending: VecDeque::new(), next_id: 0, wait, rev: 0, session_id: String::new() }
    }

    /// Simulate the socket dropping (no `room.leave`).
    pub fn drop_socket(&mut self) {
        self.tx = None;
    }

    async fn recv(&mut self) -> Outbound {
        timeout(self.wait, self.rx.recv()).await.expect("timed out").expect("closed without a close frame")
    }

    async fn recv_frame(&mut self) -> Value {
        match self.recv().await {
            Outbound::Frame(text) => {
                let v: Value = serde_json::from_str(&text).unwrap();
                if let Some(rev) = v["d"]["rev"].as_i64() {
                    self.rev = self.rev.max(rev);
                }
                v
            }
            Outbound::Close(code, reason) => panic!("unexpected close {code} {reason}"),
        }
    }

    /// Wait for the close frame; returns its code. Frames before it are kept.
    pub async fn closed(&mut self) -> u16 {
        loop {
            match self.recv().await {
                Outbound::Close(code, _) => return code,
                Outbound::Frame(text) => self.pending.push_back(serde_json::from_str(&text).unwrap()),
            }
        }
    }

    /// Send a frame as is; its reply comes with [`Self::next_frame`].
    pub async fn send_raw(&mut self, frame: &Value) {
        self.tx.as_ref().expect("socket dropped").send(frame.to_string()).await.unwrap();
    }

    pub async fn next_frame(&mut self) -> Value {
        self.recv_frame().await
    }

    pub async fn request(&mut self, t: &str, d: Value) -> (String, Value) {
        self.next_id += 1;
        let id = format!("c-{}", self.next_id);
        let env = json!({ "v": 0, "t": t, "id": id, "ts": 1, "d": d });
        self.tx.as_ref().expect("socket dropped").send(env.to_string()).await.unwrap();
        loop {
            let msg = self.recv_frame().await;
            if msg["re"] == id.as_str() {
                return (msg["t"].as_str().unwrap().to_owned(), msg["d"].clone());
            }
            self.pending.push_back(msg);
        }
    }

    pub async fn ok(&mut self, t: &str, d: Value) -> Value {
        let (kind, payload) = self.request(t, d).await;
        assert_eq!(kind, "ok", "{t} failed: {payload}");
        payload
    }

    pub async fn error_code(&mut self, t: &str, d: Value) -> String {
        let (kind, payload) = self.request(t, d).await;
        assert_eq!(kind, "error", "{t} unexpectedly succeeded: {payload}");
        payload["code"].as_str().unwrap().to_owned()
    }

    pub async fn event(&mut self, t: &str) -> Value {
        if let Some(pos) = self.pending.iter().position(|m| m["t"] == t) {
            return self.pending.remove(pos).unwrap()["d"].clone();
        }
        loop {
            let msg = self.recv_frame().await;
            if msg["t"] == t {
                return msg["d"].clone();
            }
            self.pending.push_back(msg);
        }
    }

    /// Types of all buffered events (after a round-trip `ping` to flush).
    pub async fn seen(&mut self) -> Vec<String> {
        self.request("ping", json!({ "t0": 1 })).await;
        self.pending.iter().filter_map(|m| m["t"].as_str().map(str::to_owned)).collect()
    }

    pub async fn join_with(&mut self, token: String, device: &str, resume: Option<(&str, i64)>) -> (String, Value) {
        let client = json!({ "sdk": "flutter", "sdk_version": "0.1.0", "platform": "android" });
        let mut d = json!({ "token": token, "device_id": device, "client": client });
        if let Some((session_id, rev)) = resume {
            d["resume"] = json!({ "session_id": session_id, "rev": rev });
        }
        let (kind, reply) = self.request("room.join", d).await;
        if kind == "ok" {
            reply["session_id"].as_str().unwrap().clone_into(&mut self.session_id);
            if let Some(rev) = reply["snapshot"]["rev"].as_i64() {
                self.rev = rev;
            }
            for env in reply["diff"].as_array().into_iter().flatten() {
                if let Some(rev) = env["d"]["rev"].as_i64() {
                    self.rev = self.rev.max(rev);
                }
            }
        }
        (kind, reply)
    }

    pub async fn join(&mut self, room: &str, user: &str, role: &str) -> Value {
        let (kind, reply) = self.join_with(token(room, user, role), &format!("d-{user}"), None).await;
        assert_eq!(kind, "ok", "join failed: {reply}");
        reply
    }

    pub async fn transport(&mut self, direction: &str) -> String {
        let t = self.ok("transport.create", json!({ "direction": direction })).await;
        let id = t["transport_id"].as_str().unwrap().to_owned();
        self.ok("transport.connect", json!({ "transport_id": id, "dtls_parameters": { "role": "client", "fingerprints": [] } })).await;
        id
    }

    pub async fn publish_camera(&mut self) -> String {
        let send = self.transport("send").await;
        let produced = self.ok("media.produce", json!({ "transport_id": send, "kind": "video", "source": "camera", "rtp_parameters": { "codecs": [] } })).await;
        produced["track_id"].as_str().unwrap().to_owned()
    }
}

/// Config tweaks for individual tests.
pub trait EngineConfigExt {
    fn with_history(self, len: usize) -> Self;
    fn with_silence(self, timeout: Duration) -> Self;
}

impl EngineConfigExt for EngineConfig {
    fn with_history(mut self, len: usize) -> Self {
        self.history_len = len;
        self
    }

    fn with_silence(mut self, timeout: Duration) -> Self {
        self.silence_timeout = timeout;
        self
    }
}
