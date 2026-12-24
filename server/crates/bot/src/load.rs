//! `allez-load`: how many people a server holds.
//!
//! ```text
//! ALLEZ_TOKEN_SECRET=… allez-load --hosts 1 --steps 50,100,200 \
//!   --server-pid $(pgrep Allez)
//! ```
//! Hosts send made-up camera and microphone streams; viewers join over real
//! WebRTC and measure delay, loss, freezes and how long joining takes. Each
//! step adds viewers, lets the room settle, and measures. A line of JSON per
//! step goes to stdout. It stops at the first step that misses the marks,
//! and then exits non-zero.

#[path = "load/cpu.rs"]
mod cpu;
#[path = "load/host.rs"]
mod host;
#[path = "load/measure.rs"]
mod measure;
#[path = "load/media.rs"]
mod media;
#[path = "load/peer.rs"]
mod peer;
#[path = "load/viewer.rs"]
mod viewer;
mod sdp;
mod signal;
mod vp8;

use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Context, Result};
use clap::Parser;
use allez_auth::{Claims, Hs256};
use serde_json::{json, Value};
use tokio::sync::mpsc;

/// Hosts and viewers over real WebRTC, in steps, until the server can't.
#[derive(Parser, Debug)]
#[command(version)]
struct Cli {
    /// Signalling URL.
    #[arg(long, default_value = "ws://127.0.0.1:7880/v0/ws")]
    url: String,
    /// Rooms, all alike; named `<name>-0`, `<name>-1`, …
    #[arg(long, default_value_t = 1)]
    rooms: usize,
    #[arg(long, default_value = "load")]
    name: String,
    /// Hosts per room, each with a camera and a microphone.
    #[arg(long, default_value_t = 1)]
    hosts: u32,
    /// Viewers per room at each step.
    #[arg(long, value_delimiter = ',', default_value = "10,50,100")]
    steps: Vec<usize>,
    /// Viewers joining per second, over all rooms.
    #[arg(long, default_value_t = 20.0)]
    ramp: f64,
    /// Seconds to settle after a step's last join.
    #[arg(long, default_value_t = 5)]
    settle: u64,
    /// Seconds to measure.
    #[arg(long, default_value_t = 15)]
    measure: u64,
    /// How large viewers show each video (`WxH`; default: they don't say,
    /// which counts as full size).
    #[arg(long, value_parser = tile)]
    tile: Option<(u32, u32)>,
    /// Chat messages per second in each room.
    #[arg(long, default_value_t = 1.0)]
    chat: f64,
    /// The server's process, if it's on this machine, to see how busy it is.
    #[arg(long)]
    server_pid: Option<u32>,
    /// Go on after a step misses the marks.
    #[arg(long)]
    keep_going: bool,
    /// Address for media (rewrites the server's announced candidates).
    /// Defaults to the signalling URL's host.
    #[arg(long)]
    media_host: Option<IpAddr>,
}

fn tile(text: &str) -> Result<(u32, u32), String> {
    let parsed = text.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
    parsed.ok_or_else(|| format!("{text}: write it as 320x180"))
}

/// Microseconds since 1970, by this machine's clock.
fn now_us() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_micros()).unwrap_or(u64::MAX))
}

fn media_host(cli: &Cli) -> Option<IpAddr> {
    let host = cli.url.split("://").nth(1).and_then(|r| r.split(['/', ':']).next()).unwrap_or_default();
    cli.media_host.or_else(|| if host == "localhost" { Some(IpAddr::from([127, 0, 0, 1])) } else { host.parse().ok() })
}

/// The marks a step has to meet.
const MAX_DELAY_MS: u64 = 100;
const MAX_LOSS_PERCENT: f64 = 1.0;
const MAX_FIRST_PICTURE_MS: u64 = 3000;
/// Freezes per 100 video streams in the measured time.
const MAX_FREEZES_PER_100: u64 = 1;

struct Test {
    cli: Cli,
    signer: Hs256,
    media_host: Option<IpAddr>,
    viewers: Vec<viewer::Shared>,
    /// Per room, its viewers' chat switches.
    chat: Vec<Vec<mpsc::Sender<()>>>,
    keyframes: Arc<AtomicU64>,
    server: Option<cpu::Watch>,
    own: cpu::Watch,
}

impl Test {
    fn token(&self, room: &str, user: &str, role: &str) -> Result<String> {
        let now = now_us() / 1_000_000;
        let claims = Claims { iss: "allez-load".into(), sub: user.into(), name: Some(user.into()), room: room.into(), role: role.into(), caps: None, meta: None, iat: now, exp: now + 12 * 3600 };
        self.signer.sign(&claims).map_err(|e| anyhow!("{e}"))
    }

    fn room(&self, room: usize) -> String {
        format!("{}-{room}", self.cli.name)
    }

    async fn start_hosts(&self) -> Result<()> {
        for room in 0..self.cli.rooms {
            for index in 0..self.cli.hosts {
                let user = format!("host-{index}");
                let role = if index == 0 { "host" } else { "cohost" };
                let token = self.token(&self.room(room), &user, role)?;
                let (ready, mut started) = mpsc::channel(1);
                tokio::spawn(host::run(self.cli.url.clone(), token, user, index, self.media_host, ready, self.keyframes.clone()));
                started.recv().await.context("a host ended")??;
            }
        }
        Ok(())
    }

    /// Bring every room to `count` viewers, `ramp` a second.
    async fn join_up_to(&mut self, count: usize) -> Result<()> {
        let mut every = tokio::time::interval(Duration::from_secs_f64(1.0 / self.cli.ramp.max(0.1)));
        for n in self.chat.first().map_or(0, Vec::len)..count {
            for room in 0..self.cli.rooms {
                every.tick().await;
                let name = self.room(room);
                let user = format!("viewer-{n}");
                let viewer = viewer::Viewer { url: self.cli.url.clone(), token: self.token(&name, &user, "audience")?, user, media_host: self.media_host, tracks: self.cli.hosts as usize * 2, tile: self.cli.tile };
                let state = viewer::Shared::default();
                let (chat, chats) = mpsc::channel(4);
                tokio::spawn(viewer::run(viewer, state.clone(), chats));
                self.viewers.push(state);
                self.chat[room].push(chat);
            }
        }
        Ok(())
    }

    /// Viewers take turns to say something.
    async fn wait(&self, secs: u64, turn: &mut usize) {
        let until = Instant::now() + Duration::from_secs(secs);
        if self.cli.chat <= 0.0 {
            return tokio::time::sleep(Duration::from_secs(secs)).await;
        }
        let mut every = tokio::time::interval(Duration::from_secs_f64(1.0 / self.cli.chat));
        while Instant::now() < until {
            every.tick().await;
            *turn += 1;
            for room in &self.chat {
                if let Some(viewer) = room.get(*turn % room.len().max(1)) {
                    let _ = viewer.try_send(());
                }
            }
        }
    }

    /// What everyone got since the last call.
    fn take(&self) -> (measure::Totals, measure::Histogram, usize) {
        let mut all = (measure::Totals::default(), measure::Histogram::default(), 0);
        for v in &self.viewers {
            let mut v = v.lock().unwrap_or_else(PoisonError::into_inner);
            let (mut totals, chat) = v.take(self.cli.hosts as usize * 2);
            // Not silence but the ladder's lowest step, counted apart.
            if v.sound_only {
                all.2 += 1;
                totals.silent = totals.silent.saturating_sub(u64::from(self.cli.hosts));
            }
            all.0.merge(&totals);
            all.1.merge(&chat);
        }
        all
    }

    async fn step(&mut self, count: usize, turn: &mut usize) -> Result<bool> {
        let before = self.viewers.len();
        self.join_up_to(count).await?;
        self.wait(self.cli.settle, turn).await;
        self.take();
        self.own.take();
        let keyframes = self.keyframes.load(Ordering::Relaxed);
        if let Some(server) = &mut self.server {
            server.take();
        }
        let started = Instant::now();
        self.wait(self.cli.measure, turn).await;
        let secs = started.elapsed().as_secs_f64();
        let (got, chat, sound_only) = self.take();
        let server = self.server.as_mut().map(cpu::Watch::take);
        let own = self.own.take();

        let mut first = measure::Histogram::default();
        let (mut failed, mut no_picture, mut why) = (0usize, 0usize, None);
        for (i, v) in self.viewers.iter().enumerate() {
            let v = v.lock().unwrap_or_else(PoisonError::into_inner);
            failed += usize::from(v.failed.is_some());
            why = why.or_else(|| v.failed.clone());
            // Joins of this step only.
            if i >= before {
                match v.first_picture {
                    Some(d) => first.add(u64::try_from(d.as_millis()).unwrap_or(u64::MAX)),
                    None => no_picture += 1,
                }
            }
        }
        let videos = (self.viewers.len() * self.cli.hosts as usize) as u64;
        let (delay, picture) = (got.delay.percentile(95), first.percentile(95));
        let missed: Vec<&str> = [
            ("failed", failed > 0),
            ("no picture", no_picture > 0),
            ("silent streams", got.silent > 0),
            ("sound only", sound_only > 0),
            ("delay", delay.is_none_or(|ms| ms > MAX_DELAY_MS)),
            ("loss", got.loss_percent() > MAX_LOSS_PERCENT),
            ("freezes", got.freezes * 100 > videos * MAX_FREEZES_PER_100),
            ("first picture", picture.is_some_and(|ms| ms > MAX_FIRST_PICTURE_MS)),
        ]
        .into_iter()
        .filter_map(|(what, bad)| bad.then_some(what))
        .collect();
        #[allow(clippy::cast_precision_loss)]
        let per_sec = |n: u64| (n as f64 / secs).round();
        let busy = |b: cpu::Busy| json!({ "percent": b.total.round(), "busiest_thread": b.busiest_thread.round() });
        let ms = |h: &measure::Histogram| -> Value { json!({ "p50": h.percentile(50), "p95": h.percentile(95), "p99": h.percentile(99) }) };
        println!(
            "{}",
            json!({
                "ok": missed.is_empty(), "missed": missed,
                "rooms": self.cli.rooms, "hosts": self.cli.hosts, "viewers": self.viewers.len(),
                "failed": failed, "why": why, "no_picture": no_picture, "silent": got.silent, "sound_only": sound_only,
                "delay_ms": ms(&got.delay), "first_picture_ms": ms(&first), "chat_ms": ms(&chat),
                "loss_percent": (got.loss_percent() * 1000.0).round() / 1000.0, "freezes": got.freezes,
                "packets_per_sec": per_sec(got.received), "mbps": per_sec(got.bytes * 8) / 1e6, "sizes": got.sizes,
                "keyframes_per_sec": per_sec(self.keyframes.load(Ordering::Relaxed) - keyframes),
                "server": server.map(busy), "load": busy(own),
            })
        );
        Ok(missed.is_empty())
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    if cli.rooms == 0 || cli.hosts == 0 || !cli.steps.is_sorted() || cli.steps.first() == Some(&0) {
        bail!("at least one room, host and viewer, and steps that grow");
    }
    let secret = std::env::var("ALLEZ_TOKEN_SECRET").context("set ALLEZ_TOKEN_SECRET")?;
    let signer = Hs256::new(secret.as_bytes()).map_err(|e| anyhow!("{e}"))?;
    let steps = cli.steps.clone();
    let mut test = Test {
        media_host: media_host(&cli),
        signer,
        viewers: Vec::new(),
        chat: vec![Vec::new(); cli.rooms],
        keyframes: Arc::default(),
        server: cli.server_pid.map(cpu::Watch::new),
        own: cpu::Watch::new(std::process::id()),
        cli,
    };
    test.start_hosts().await?;
    let (mut good, mut turn) = (true, 0);
    for count in steps {
        good &= test.step(count, &mut turn).await?;
        if !good && !test.cli.keep_going {
            break;
        }
    }
    if !good {
        std::process::exit(1);
    }
    Ok(())
}
