//! Data-track load bots: N publishers send a topic at a
//! rate over the WebSocket; viewers measure what arrives; a late joiner
//! counts the values in its snapshot.
//!
//! ```text
//! ALLEZ_TOKEN_SECRET=... allez-databot --topic hr --publishers 50 --rate 1 --secs 30
//! ```
//! Prints one JSON line per viewer and one for the late joiner.

mod signal;

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Context, Result};
use base64::Engine as _;
use ciborium::Value as Cbor;
use clap::Parser;
use allez_auth::{Claims, Hs256};
use serde_json::{json, Value};
use signal::{Incoming, Signal};

#[derive(Parser, Debug)]
#[command(about = "Data-track publishers and viewers for load checks")]
struct Cli {
    /// Signalling URL.
    #[arg(long, default_value = "ws://127.0.0.1:7880/v0/ws")]
    url: String,
    /// Room to join.
    #[arg(long, default_value = "dev")]
    room: String,
    /// Topic (declared in the server's `ALLEZ_POLICY`).
    #[arg(long, default_value = "hr")]
    topic: String,
    /// Publishing bots.
    #[arg(long, default_value_t = 50)]
    publishers: u32,
    /// Samples per second per publisher.
    #[arg(long, default_value_t = 1.0)]
    rate: f64,
    /// Viewing bots.
    #[arg(long, default_value_t = 1)]
    viewers: u32,
    /// Measure for this many seconds (after everyone joined).
    #[arg(long, default_value_t = 30)]
    secs: u64,
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn token(cli: &Cli, user: &str, caps: Option<Vec<String>>) -> Result<String> {
    let secret = std::env::var("ALLEZ_TOKEN_SECRET").context("set ALLEZ_TOKEN_SECRET")?;
    let signer = Hs256::new(secret.as_bytes()).map_err(|e| anyhow!("{e}"))?;
    let now = now_ms() / 1000;
    let claims = Claims { iss: "allez-databot".into(), sub: user.into(), name: Some(user.into()), room: cli.room.clone(), role: "audience".into(), caps, meta: None, iat: now, exp: now + 3600 };
    signer.sign(&claims).map_err(|e| anyhow!("{e}"))
}

async fn join(cli: &Cli, user: &str, caps: Option<Vec<String>>) -> Result<(std::sync::Arc<Signal>, tokio::sync::mpsc::UnboundedReceiver<Incoming>, Value)> {
    let (signal, events) = Signal::connect(&cli.url).await?;
    let joined = signal
        .request("room.join", json!({ "token": token(cli, user, caps)?, "device_id": format!("{user}-device"), "client": { "sdk": "bot", "sdk_version": env!("CARGO_PKG_VERSION"), "platform": "headless" } }))
        .await
        .with_context(|| format!("{user}: room.join"))?;
    Ok((signal, events, joined))
}

/// One publisher: open the topic, then send at `rate`, starting at a
/// random point of the first period (publishers aren't in lockstep).
async fn publish(cli: std::sync::Arc<Cli>, i: u32) -> Result<()> {
    let user = format!("pub-{i}");
    let caps = Some(vec!["subscribe".into(), "chat:send".into(), format!("publish:data:{}", cli.topic)]);
    let (signal, mut events, _) = join(&cli, &user, caps).await?;
    tokio::spawn(async move { while events.recv().await.is_some() {} });
    let topic_id = signal.request("data.open", json!({ "topic": cli.topic })).await?["topic_id"].as_u64().unwrap_or(0);
    let period = Duration::from_secs_f64(1.0 / cli.rate);
    tokio::time::sleep(period.mul_f64(f64::from(i % 97) / 97.0)).await;
    let mut tick = tokio::time::interval(period);
    for seq in 1u32.. {
        tick.tick().await;
        let payload = Cbor::Map(vec![("bpm".into(), (60 + (i + seq) % 120).into())]);
        let frame = Cbor::Array(vec![0.into(), topic_id.into(), seq.into(), now_ms().into(), payload]);
        let mut buf = Vec::new();
        ciborium::into_writer(&frame, &mut buf)?;
        signal.request("data.send", json!({ "topic": cli.topic, "samples": [base64::engine::general_purpose::STANDARD.encode(buf)] })).await?;
    }
    Ok(())
}

/// Rows `(owner, ts)` of a base64 batch frame.
fn rows(frame: &str) -> Result<Vec<(u64, u64)>> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(frame)?;
    let Cbor::Array(items) = ciborium::from_reader::<Cbor, _>(bytes.as_slice())? else { bail!("batch not an array") };
    let Some(Cbor::Array(samples)) = items.get(4) else { bail!("no samples") };
    let int = |v: &Cbor| v.as_integer().and_then(|i| u64::try_from(i).ok()).unwrap_or(0);
    Ok(samples.iter().filter_map(|s| if let Cbor::Array(f) = s { Some((int(&f[0]), int(&f[2]))) } else { None }).collect())
}

fn pct(sorted: &[u64], p: f64) -> u64 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
    let i = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted.get(i).copied().unwrap_or(0)
}

/// One viewer: subscribe, measure for `secs`.
async fn view(cli: std::sync::Arc<Cli>, i: u32) -> Result<Value> {
    let (signal, mut events, _) = join(&cli, &format!("view-{i}"), None).await?;
    signal.request("data.subscribe", json!({ "topic": cli.topic })).await?;
    let (mut batches, mut samples, mut latencies, mut owners) = (0u64, 0u64, vec![], std::collections::HashSet::new());
    let end = tokio::time::Instant::now() + Duration::from_secs(cli.secs);
    loop {
        let ev = tokio::select! { ev = events.recv() => ev, () = tokio::time::sleep_until(end) => break };
        match ev {
            Some(Incoming::Event(t, d)) if t == "data.batch" => {
                let arrived = now_ms();
                batches += 1;
                for (owner, ts) in rows(d["frame"].as_str().unwrap_or_default())? {
                    samples += 1;
                    owners.insert(owner);
                    latencies.push(arrived.saturating_sub(ts));
                }
            }
            Some(Incoming::Closed(code)) => bail!("view-{i} closed ({code:?})"),
            None => bail!("view-{i}: connection gone"),
            Some(_) => {}
        }
    }
    signal.close();
    latencies.sort_unstable();
    #[allow(clippy::cast_precision_loss)]
    let per_sec = batches as f64 / cli.secs as f64;
    #[allow(clippy::cast_precision_loss)]
    let per_batch = if batches == 0 { 0.0 } else { samples as f64 / batches as f64 };
    Ok(json!({ "event": "viewer", "viewer": i, "secs": cli.secs, "batches": batches, "batches_per_sec": per_sec, "samples": samples, "samples_per_batch": per_batch, "publishers_seen": owners.len(), "latency_ms": { "p50": pct(&latencies, 0.5), "p95": pct(&latencies, 0.95), "max": latencies.last().copied().unwrap_or(0) } }))
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = std::sync::Arc::new(Cli::parse());
    if cli.rate <= 0.0 {
        bail!("--rate must be positive");
    }
    for i in 0..cli.publishers {
        let cli = cli.clone();
        tokio::spawn(async move {
            if let Err(e) = publish(cli, i).await {
                eprintln!("pub-{i}: {e:#}");
            }
        });
    }
    // Let every publisher join and send at least once.
    tokio::time::sleep(Duration::from_secs_f64(2.0 + 1.0 / cli.rate)).await;
    let viewers: Vec<_> = (0..cli.viewers).map(|i| tokio::spawn(view(cli.clone(), i))).collect();
    // A late joiner halfway through: how many current values does it get?
    tokio::time::sleep(Duration::from_secs(cli.secs / 2)).await;
    let (late, _, joined) = join(&cli, "late", None).await?;
    let values = match joined["snapshot"]["data"][&cli.topic].as_str() {
        Some(frame) => rows(frame)?.len(),
        None => 0,
    };
    println!("{}", json!({ "event": "late_joiner", "values": values, "publishers": cli.publishers }));
    late.close();
    for v in viewers {
        match v.await? {
            Ok(report) => println!("{report}"),
            Err(e) => eprintln!("{e:#}"),
        }
    }
    Ok(())
}
