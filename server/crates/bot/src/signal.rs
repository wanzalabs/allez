//! One bot's signalling connection (`/v0/ws`, subprotocol `allez.v0`):
//! requests with replies, server events, answers to server commands, and
//! keepalive pings.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, Context, Result};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;

/// How long a request waits for its reply.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// What the server sends that isn't a reply.
#[derive(Debug)]
pub enum Incoming {
    /// A server event (`t`, `d`).
    Event(String, Value),
    /// The connection closed (code, if the server sent one).
    Closed(Option<u16>),
}

type Pending = Arc<Mutex<HashMap<String, oneshot::Sender<Result<Value>>>>>;

/// A connected signalling client.
pub struct Signal {
    out: mpsc::UnboundedSender<Message>,
    pending: Pending,
    next: AtomicU64,
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

impl Signal {
    /// Connect; returns the client and its stream of events.
    pub async fn connect(url: &str) -> Result<(Arc<Self>, mpsc::UnboundedReceiver<Incoming>)> {
        let mut request = url.into_client_request().context("signalling url")?;
        request.headers_mut().insert("Sec-WebSocket-Protocol", HeaderValue::from_static("allez.v0"));
        let (ws, _) = tokio_tungstenite::connect_async(request).await.with_context(|| format!("connecting to {url}"))?;
        let (mut sink, mut stream) = ws.split();
        let (out, mut out_rx) = mpsc::unbounded_channel::<Message>();
        let (events, events_rx) = mpsc::unbounded_channel();
        let pending: Pending = Arc::default();
        let signal = Arc::new(Self { out, pending: pending.clone(), next: AtomicU64::new(1) });

        tokio::spawn(async move {
            while let Some(msg) = out_rx.recv().await {
                if sink.send(msg).await.is_err() {
                    break;
                }
            }
        });

        let answer = signal.out.clone();
        tokio::spawn(async move {
            let mut code = None;
            while let Some(Ok(msg)) = stream.next().await {
                match msg {
                    Message::Text(text) => dispatch(text.as_str(), &pending, &answer, &events),
                    Message::Close(frame) => {
                        code = frame.map(|f| u16::from(f.code));
                        break;
                    }
                    _ => {}
                }
            }
            // Fail whatever still waits, then report the close.
            for (_, waiter) in pending.lock().unwrap_or_else(PoisonError::into_inner).drain() {
                let _ = waiter.send(Err(anyhow!("connection closed")));
            }
            let _ = events.send(Incoming::Closed(code));
        });

        let pinger = Arc::downgrade(&signal);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(5)).await;
                let Some(signal) = pinger.upgrade() else { break };
                if signal.request("ping", json!({ "t0": now_ms() })).await.is_err() {
                    break;
                }
            }
        });
        Ok((signal, events_rx))
    }

    /// Send a request and wait for its reply's payload (`error` replies
    /// become errors carrying the code and reason).
    pub async fn request(&self, t: &str, d: Value) -> Result<Value> {
        let id = format!("b-{}", self.next.fetch_add(1, Ordering::Relaxed));
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap_or_else(PoisonError::into_inner).insert(id.clone(), tx);
        let env = json!({ "v": 0, "t": t, "id": id, "ts": now_ms(), "d": d });
        self.out.send(Message::text(env.to_string())).map_err(|_| anyhow!("connection closed"))?;
        tokio::time::timeout(REQUEST_TIMEOUT, rx).await.map_err(|_| anyhow!("{t}: no reply"))?.map_err(|_| anyhow!("connection closed"))?
    }

    /// Close the connection.
    pub fn close(&self) {
        let _ = self.out.send(Message::Close(None));
    }
}

fn dispatch(text: &str, pending: &Pending, answer: &mpsc::UnboundedSender<Message>, events: &mpsc::UnboundedSender<Incoming>) {
    let Ok(env) = serde_json::from_str::<Value>(text) else { return };
    let t = env["t"].as_str().unwrap_or_default().to_owned();
    let d = env["d"].clone();
    if let Some(re) = env["re"].as_str() {
        let waiter = pending.lock().unwrap_or_else(PoisonError::into_inner).remove(re);
        if let Some(waiter) = waiter {
            let result = if t == "error" {
                Err(anyhow!("{} ({}){}", d["code"].as_str().unwrap_or("error"), d["message"].as_str().unwrap_or_default(), d["reason"].as_str().map(|r| format!(" reason={r}")).unwrap_or_default()))
            } else {
                Ok(d)
            };
            let _ = waiter.send(result);
        }
    } else if let Some(id) = env["id"].as_str() {
        // A server command (e.g. media.stop): bots hold no capture; just confirm.
        let reply = json!({ "v": 0, "t": "ok", "re": id, "ts": now_ms(), "d": {} });
        let _ = answer.send(Message::text(reply.to_string()));
    } else {
        let _ = events.send(Incoming::Event(t, d));
    }
}
