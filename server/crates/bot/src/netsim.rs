//! `allez-netsim`: a shaping UDP relay in front of the server's media
//! ports, so real clients (emulators, phones on the LAN) can be given a bad
//! downlink. The server announces the relay's address; the relay
//! forwards each client's packets to the server and shapes what comes back.
//!
//! ```text
//! # server: media on loopback, relay address announced
//! ALLEZ_RTC_IP=127.0.0.1 ALLEZ_ANNOUNCED_ADDRESS=192.168.1.2 ALLEZ_RTC_PORTS=40000-40019 allez
//! # relay: same ports on the LAN address
//! allez-netsim --listen 192.168.1.2 --ports 40000-40019 --net "off@0,200@20,off@40"
//! # a publisher's upload instead (Studio stream health): --up "off@0,300/3@15,off@45"
//! ```

// Shared with allez-bot; parts of them are used only there.
#[allow(dead_code)]
#[path = "shaper.rs"]
mod shaper;
#[allow(dead_code)]
#[path = "view.rs"]
mod view;

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use clap::Parser;
use tokio::net::UdpSocket;

use crate::shaper::Link;

/// A shaping UDP relay for Allez media.
#[derive(Parser, Debug)]
#[command(version)]
struct Cli {
    /// Address to listen on (the one the server announces).
    #[arg(long)]
    listen: IpAddr,
    /// Where the server's media ports are.
    #[arg(long, default_value = "127.0.0.1")]
    target: IpAddr,
    /// Port range, the same on both sides: `LO-HI`.
    #[arg(long, default_value = "40000-40019")]
    ports: String,
    /// Downlink timeline, applied to every client: `<shape>@<s>,…` (shape:
    /// `off` or `<kbps>[/<loss%>][+<delay ms>]`).
    #[arg(long, default_value = "off@0")]
    net: String,
    /// Uplink timeline (client → server), same syntax: a publisher's bad
    /// upload.
    #[arg(long, default_value = "off@0")]
    up: String,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let (lo, hi) = cli.ports.split_once('-').context("--ports LO-HI")?;
    let (lo, hi): (u16, u16) = (lo.parse()?, hi.parse()?);
    if lo > hi {
        bail!("--ports: low above high");
    }
    let (_, down_steps) = view::parse_net(&format!("0:{}", cli.net))?;
    let (_, up_steps) = view::parse_net(&format!("0:{}", cli.up))?;
    let (down, up) = (Links::default(), Links::default());
    for port in lo..=hi {
        let socket = Arc::new(UdpSocket::bind((cli.listen, port)).await.with_context(|| format!("binding {}:{port}", cli.listen))?);
        tokio::spawn(relay_port(socket, SocketAddr::new(cli.target, port), down.clone(), up.clone()));
    }
    println!("{}", serde_json::json!({ "event": "listening", "listen": cli.listen.to_string(), "ports": cli.ports }));
    let started = Instant::now();
    tokio::spawn(timeline(started, up_steps, up.clone(), "up"));
    tokio::spawn(timeline(started, down_steps, down.clone(), "net"));
    let mut tick = tokio::time::interval(Duration::from_secs(5));
    loop {
        tick.tick().await;
        println!("{}", serde_json::json!({ "event": "stats", "dropped": down.dropped(), "dropped_up": up.dropped(), "t_s": started.elapsed().as_secs() }));
    }
}

/// Apply a timeline's shapes to a set of links as their times come.
async fn timeline(started: Instant, steps: Vec<view::NetStep>, links: Links, name: &'static str) {
    for step in steps {
        tokio::time::sleep(step.at.saturating_sub(started.elapsed())).await;
        links.set(step.shape);
        println!("{}", serde_json::json!({ "event": name, "net": step.shape.to_string(), "t_s": started.elapsed().as_secs() }));
    }
}

/// One link per flow, all following the same timeline: a flow's queue never
/// delays another's (the publisher's feedback must not wait behind a viewer's
/// video, as a shared link made it).
#[derive(Clone, Default)]
struct Links(Arc<std::sync::Mutex<LinkSet>>);

/// The current shape (once set) and every flow's link.
type LinkSet = (Option<crate::shaper::Shape>, Vec<Arc<Link>>);

impl Links {
    fn add(&self) -> Arc<Link> {
        let link = Link::new();
        let mut all = self.0.lock().unwrap();
        if let Some(shape) = all.0 {
            link.set(shape);
        }
        all.1.push(link.clone());
        link
    }

    fn set(&self, shape: crate::shaper::Shape) {
        let mut all = self.0.lock().unwrap();
        all.0 = Some(shape);
        for link in &all.1 {
            link.set(shape);
        }
    }

    fn dropped(&self) -> u64 {
        use std::sync::atomic::Ordering::Relaxed;
        self.0.lock().unwrap().1.iter().map(|l| l.dropped_queue.load(Relaxed) + l.dropped_loss.load(Relaxed)).sum()
    }
}

/// One port: each client address gets its own upstream socket (so the
/// server sees a distinct 5-tuple per client); each direction of a flow
/// goes through its own shaped link.
async fn relay_port(listen: Arc<UdpSocket>, target: SocketAddr, down: Links, up: Links) {
    let mut flows: HashMap<SocketAddr, (Arc<Link>, Delayed)> = HashMap::new();
    let mut buf = vec![0u8; 2048];
    while let Ok((n, client)) = listen.recv_from(&mut buf).await {
        let (link, out) = if let Some(f) = flows.get(&client) {
            f.clone()
        } else {
            let Ok(u) = UdpSocket::bind((target.ip(), 0)).await.map(Arc::new) else { continue };
            tokio::spawn(downlink(u.clone(), listen.clone(), client, down.add()));
            let flow = (up.add(), delayed(u, target));
            flows.insert(client, flow.clone());
            flow
        };
        if let Some(at) = link.admit_packet(n) {
            let _ = out.send((at, buf[..n].to_vec()));
        }
    }
}

/// Packets to send, each at its time, in order.
type Delayed = tokio::sync::mpsc::UnboundedSender<(tokio::time::Instant, Vec<u8>)>;

fn delayed(socket: Arc<UdpSocket>, to: SocketAddr) -> Delayed {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(tokio::time::Instant, Vec<u8>)>();
    tokio::spawn(async move {
        while let Some((at, packet)) = rx.recv().await {
            tokio::time::sleep_until(at).await;
            let _ = socket.send_to(&packet, to).await;
        }
    });
    tx
}

/// Server → client for one flow, through the link: packets leave in order,
/// each when the link would have delivered it.
async fn downlink(upstream: Arc<UdpSocket>, listen: Arc<UdpSocket>, client: SocketAddr, link: Arc<Link>) {
    let tx = delayed(listen, client);
    let mut buf = vec![0u8; 2048];
    while let Ok((n, _)) = upstream.recv_from(&mut buf).await {
        if let Some(at) = link.admit_packet(n) {
            if tx.send((at, buf[..n].to_vec())).is_err() {
                break;
            }
        }
    }
}
