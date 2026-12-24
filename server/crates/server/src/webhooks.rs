//! Webhook delivery: every server event is sent (`POST`) to the
//! customer's URL, signed, and retried until it's taken.
//! - **Signature:** `Allez-Signature: t=<unix s>,v1=<hex hmac_sha256(secret,
//!   t + "." + body)>`; `Allez-Event-Id` for deduplication (delivery is at
//!   least once).
//! - **Retries:** anything but a 2xx is retried, waiting twice as long each
//!   time (capped at an hour), for 24 h; then the event moves to `dead/`.
//! - **Spool:** each event is written to the spool directory before its
//!   first try and removed once delivered, so a restart sends what was
//!   still pending. An event is lost only if the server dies within moments
//!   of it, before the spool write.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use allez_protocol as wire;
use tokio::sync::{mpsc, Semaphore};

/// How long an event is retried.
const GIVE_UP_AFTER: Duration = Duration::from_secs(24 * 3600);

/// The longest wait between tries.
const MAX_WAIT: Duration = Duration::from_secs(3600);

/// Requests in flight at once.
const IN_FLIGHT: usize = 8;

/// One request's time limit.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// Where and how events are delivered.
#[derive(Clone)]
pub struct WebhookConfig {
    /// The customer's endpoint.
    pub url: reqwest::Url,
    /// The signing secret.
    pub secret: Vec<u8>,
    /// Pending events on disk.
    pub spool: PathBuf,
    /// The first retry's wait (doubles each time).
    pub first_wait: Duration,
}

/// The URL carries no secret by contract, but keep logs to its host.
impl std::fmt::Debug for WebhookConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebhookConfig").field("host", &self.url.host_str()).field("spool", &self.spool).finish_non_exhaustive()
    }
}

impl WebhookConfig {
    /// From `ALLEZ_WEBHOOK_URL`, `ALLEZ_WEBHOOK_SECRET` (at least 32
    /// bytes) and `ALLEZ_WEBHOOK_DIR` (else `default_spool`). `None`
    /// without a URL.
    pub fn from_env(default_spool: Option<PathBuf>) -> Result<Option<Self>> {
        let Ok(url) = std::env::var("ALLEZ_WEBHOOK_URL") else { return Ok(None) };
        let url = reqwest::Url::parse(&url).context("ALLEZ_WEBHOOK_URL")?;
        if !matches!(url.scheme(), "http" | "https") {
            bail!("ALLEZ_WEBHOOK_URL must be http(s)");
        }
        let secret = std::env::var("ALLEZ_WEBHOOK_SECRET").context("ALLEZ_WEBHOOK_SECRET is required with ALLEZ_WEBHOOK_URL")?;
        if secret.len() < 32 {
            bail!("ALLEZ_WEBHOOK_SECRET must be at least 32 bytes");
        }
        let spool = std::env::var_os("ALLEZ_WEBHOOK_DIR").map(PathBuf::from).or(default_spool).context("ALLEZ_WEBHOOK_DIR is required with ALLEZ_WEBHOOK_URL")?;
        Ok(Some(Self { url, secret: secret.into_bytes(), spool, first_wait: Duration::from_secs(1) }))
    }
}

/// `t=<unix s>,v1=<hex hmac>` for `body` at `t`, with a `v1` for each secret:
/// two while one replaces the other, and either will do for a receiver.
pub fn signature(secrets: &[&[u8]], t: u64, body: &[u8]) -> String {
    let mut out = format!("t={t}");
    for secret in secrets {
        let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, secret);
        let mut ctx = ring::hmac::Context::with_key(&key);
        ctx.update(t.to_string().as_bytes());
        ctx.update(b".");
        ctx.update(body);
        out.push_str(",v1=");
        for b in ctx.sign().as_ref() {
            let _ = write!(out, "{b:02x}");
        }
    }
    out
}

/// The delivery queue; the engine's event sink.
#[derive(Debug)]
pub struct Webhooks {
    tx: mpsc::UnboundedSender<(String, Vec<u8>)>,
}

impl Webhooks {
    /// Queue one event for delivery.
    pub fn queue(&self, event: wire::WebhookEvent) {
        match serde_json::to_vec(&event) {
            Ok(body) => {
                let _ = self.tx.send((event.id, body));
            }
            Err(e) => tracing::warn!(error = %e, "webhook: event not serializable"),
        }
    }
}

/// Start delivering: events still in the spool first, then new ones.
pub fn start(config: WebhookConfig) -> Result<Arc<Webhooks>> {
    std::fs::create_dir_all(config.spool.join("dead")).with_context(|| format!("creating {}", config.spool.display()))?;
    let client = reqwest::Client::builder().timeout(REQUEST_TIMEOUT).user_agent("allez-webhooks/0").build().context("webhook client")?;
    let (tx, mut rx) = mpsc::unbounded_channel::<(String, Vec<u8>)>();
    let pending = spooled(&config.spool);
    tracing::info!(webhooks = ?config, pending = pending.len(), "webhooks on");
    let config = Arc::new(config);
    let slots = Arc::new(Semaphore::new(IN_FLIGHT));
    for (id, body) in pending {
        tokio::spawn(deliver(config.clone(), client.clone(), slots.clone(), id, body));
    }
    let (c, cl, sl) = (config.clone(), client, slots);
    tokio::spawn(async move {
        while let Some((id, body)) = rx.recv().await {
            if let Err(e) = tokio::fs::write(c.spool.join(format!("{id}.json")), &body).await {
                tracing::warn!(event = %id, error = %e, "webhook: spool write failed (delivering anyway)");
            }
            tokio::spawn(deliver(c.clone(), cl.clone(), sl.clone(), id, body));
        }
    });
    Ok(Arc::new(Webhooks { tx }))
}

/// Events left in the spool by an earlier run.
fn spooled(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let Ok(entries) = std::fs::read_dir(dir) else { return vec![] };
    let mut out: Vec<(String, Vec<u8>)> = entries
        .filter_map(Result::ok)
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let id = name.strip_suffix(".json")?.to_owned();
            Some((id, std::fs::read(e.path()).ok()?))
        })
        .collect();
    out.sort_by_key(|(_, body)| created_ms(body));
    out
}

fn created_ms(body: &[u8]) -> u64 {
    serde_json::from_slice::<serde_json::Value>(body).ok().and_then(|v| v["created_at"].as_u64()).unwrap_or(0)
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Try one event until it's taken or too old.
async fn deliver(config: Arc<WebhookConfig>, client: reqwest::Client, slots: Arc<Semaphore>, id: String, body: Vec<u8>) {
    let file = config.spool.join(format!("{id}.json"));
    let created = created_ms(&body);
    let mut wait = config.first_wait;
    for attempt in 1u32.. {
        let outcome = {
            let _slot = slots.acquire().await;
            let t = now_ms() / 1000;
            client
                .post(config.url.clone())
                .header("content-type", "application/json")
                .header("Allez-Event-Id", &id)
                .header("Allez-Signature", signature(&[&config.secret], t, &body))
                .body(body.clone())
                .send()
                .await
        };
        match outcome {
            Ok(r) if r.status().is_success() => {
                let _ = tokio::fs::remove_file(&file).await;
                tracing::debug!(event = %id, attempt, "webhook delivered");
                return;
            }
            Ok(r) => tracing::warn!(event = %id, attempt, status = r.status().as_u16(), "webhook refused; will retry"),
            Err(e) => tracing::warn!(event = %id, attempt, error = %e.without_url(), "webhook failed; will retry"),
        }
        let age = Duration::from_millis(now_ms().saturating_sub(created));
        if age + wait > GIVE_UP_AFTER {
            tracing::warn!(event = %id, attempt, "webhook given up after 24 h; kept in dead/");
            let _ = tokio::fs::rename(&file, config.spool.join("dead").join(format!("{id}.json"))).await;
            return;
        }
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(MAX_WAIT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::Mutex;

    use axum::http::{HeaderMap, StatusCode};
    use axum::routing::post;

    #[test]
    fn signs_t_dot_body() {
        // HMAC-SHA256("secret", "1700000000.{}"), computed with Python's hmac.
        let s = signature(&[b"secret"], 1_700_000_000, b"{}");
        assert_eq!(s, "t=1700000000,v1=b8569b78799ff9e3cbff0fc2d63a33a2b57f3282abd07c37ae5e8e7d79a5f163");
        // Two secrets: both, after one time.
        assert_eq!(signature(&[b"secret", b"other"], 1_700_000_000, b"{}"), format!("{s},{}", signature(&[b"other"], 1_700_000_000, b"{}").split_once(',').unwrap().1));
        assert_ne!(s, signature(&[b"other"], 1_700_000_000, b"{}"));
        assert_ne!(s, signature(&[b"secret"], 1_700_000_001, b"{}"));
    }

    fn event(id: &str) -> wire::WebhookEvent {
        let data = wire::WhRoom { room_id: "r".into(), started_at: 1, ended_at: None, reason: None };
        wire::WebhookEvent { id: id.into(), r#type: wire::WebhookType::RoomStarted, created_at: i64::try_from(now_ms()).unwrap(), app: "a".into(), data: wire::WebhookEventData::WhRoom(data) }
    }

    /// What a receiver saw: headers, body, the status it answered.
    type Seen = Arc<Mutex<Vec<(HeaderMap, Vec<u8>, u16)>>>;

    /// A receiver that refuses the first `refuse` requests.
    async fn receiver(refuse: usize) -> (String, Seen) {
        let seen: Seen = Arc::default();
        let log = seen.clone();
        let app = axum::Router::new().route(
            "/hook",
            post(move |headers: HeaderMap, body: axum::body::Bytes| {
                let log = log.clone();
                async move {
                    let mut log = log.lock().unwrap();
                    let status = if log.len() < refuse { StatusCode::INTERNAL_SERVER_ERROR } else { StatusCode::OK };
                    log.push((headers, body.to_vec(), status.as_u16()));
                    status
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}/hook"), seen)
    }

    fn config(url: &str, spool: &Path) -> WebhookConfig {
        WebhookConfig { url: reqwest::Url::parse(url).unwrap(), secret: b"0123456789abcdef0123456789abcdef".to_vec(), spool: spool.to_owned(), first_wait: Duration::from_millis(20) }
    }

    async fn until(f: impl Fn() -> bool) {
        for _ in 0..300 {
            if f() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("timed out");
    }

    #[tokio::test]
    async fn retries_until_taken_signed_and_spooled_meanwhile() {
        let dir = std::env::temp_dir().join(format!("allez-hooks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (url, seen) = receiver(2).await;
        let hooks = start(config(&url, &dir)).unwrap();
        hooks.queue(event("ev_1"));
        until(|| seen.lock().unwrap().len() == 1).await;
        assert!(dir.join("ev_1.json").exists(), "spooled while undelivered");
        until(|| seen.lock().unwrap().iter().any(|(_, _, s)| *s == 200)).await;
        let seen = seen.lock().unwrap().clone();
        assert_eq!(seen.iter().map(|(_, _, s)| *s).collect::<Vec<_>>(), [500, 500, 200]);
        for (headers, body, _) in &seen {
            assert_eq!(headers["allez-event-id"], "ev_1", "the same id every try");
            let sig = headers["allez-signature"].to_str().unwrap();
            let t: u64 = sig.strip_prefix("t=").unwrap().split(',').next().unwrap().parse().unwrap();
            assert_eq!(sig, signature(&[b"0123456789abcdef0123456789abcdef"], t, body), "verifiable");
            assert!(now_ms() / 1000 - t < 300, "fresh timestamp");
        }
        until(|| !dir.join("ev_1.json").exists()).await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_restart_sends_what_the_spool_kept() {
        let dir = std::env::temp_dir().join(format!("allez-spool-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ev_old.json"), serde_json::to_vec(&event("ev_old")).unwrap()).unwrap();
        let (url, seen) = receiver(0).await;
        let _hooks = start(config(&url, &dir)).unwrap();
        until(|| seen.lock().unwrap().len() == 1).await;
        assert_eq!(seen.lock().unwrap()[0].0["allez-event-id"], "ev_old");
        until(|| !dir.join("ev_old.json").exists()).await;
        let _ = std::fs::remove_dir_all(&dir);
    }
}
