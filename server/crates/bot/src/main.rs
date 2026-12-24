//! `allez-bot`: headless bot viewers.
//!
//! ```text
//! ALLEZ_TOKEN_SECRET=… allez-bot --room dev --count 2 \
//!   --view "0:full@0,hidden@20" --view "1:640x360@0"
//! ```
//! Logs JSON lines (subscribed, tile, layer, stats) on stdout. Exits
//! non-zero if any bot is closed by the server, fails, or receives no media.

mod bot;
mod sdp;
mod shaper;
mod signal;
mod view;
mod vp8;

use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Context, Result};
use clap::Parser;
use allez_auth::{Claims, Hs256};

/// Headless Allez viewers that receive real media and log what they get.
#[derive(Parser, Debug)]
#[command(version)]
struct Cli {
    /// Signalling URL.
    #[arg(long, default_value = "ws://127.0.0.1:7880/v0/ws")]
    url: String,
    /// Room to join (when minting tokens).
    #[arg(long, default_value = "dev")]
    room: String,
    /// How many bots.
    #[arg(long, default_value_t = 1)]
    count: usize,
    /// User id prefix: bots are `<name>-0`, `<name>-1`, …
    #[arg(long, default_value = "bot")]
    name: String,
    /// Use this token (one bot only) instead of minting with
    /// `ALLEZ_TOKEN_SECRET`.
    #[arg(long)]
    token: Option<String>,
    /// Tile timeline for one bot: `<bot>:<state>@<s>,…` (state: `full`,
    /// `WxH`, `hidden`). Repeatable.
    #[arg(long = "view")]
    views: Vec<String>,
    /// Downlink timeline for one bot: `<bot>:<shape>@<s>,…` (shape: `off`
    /// or `<kbps>[/<loss%>][+<delay ms>]`, e.g. `400/3+150`). Repeatable.
    #[arg(long = "net")]
    nets: Vec<String>,
    /// Address for media (rewrites the server's announced candidates).
    /// Defaults to the signalling URL's host.
    #[arg(long)]
    media_host: Option<IpAddr>,
    /// Stop after this many seconds (default: until Ctrl-C).
    #[arg(long)]
    duration: Option<u64>,
}

fn media_host(cli: &Cli) -> Option<IpAddr> {
    if cli.media_host.is_some() {
        return cli.media_host;
    }
    let host = cli.url.split("://").nth(1).and_then(|r| r.split(['/', ':']).next()).unwrap_or_default();
    match host {
        "localhost" => Some(IpAddr::from([127, 0, 0, 1])),
        h => h.parse().ok(),
    }
}

fn tokens(cli: &Cli) -> Result<Vec<String>> {
    if let Some(token) = &cli.token {
        if cli.count != 1 {
            bail!("--token works with one bot only");
        }
        return Ok(vec![token.clone()]);
    }
    let secret = std::env::var("ALLEZ_TOKEN_SECRET").context("set ALLEZ_TOKEN_SECRET or pass --token")?;
    let signer = Hs256::new(secret.as_bytes()).map_err(|e| anyhow!("{e}"))?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    (0..cli.count)
        .map(|i| {
            let claims = Claims {
                iss: "allez-bot".into(),
                sub: format!("{}-{i}", cli.name),
                name: Some(format!("Bot {i}")),
                room: cli.room.clone(),
                role: "audience".into(),
                caps: None,
                meta: None,
                iat: now,
                exp: now + 12 * 3600,
            };
            signer.sign(&claims).map_err(|e| anyhow!("{e}"))
        })
        .collect()
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let mut steps: HashMap<usize, Vec<view::Step>> = HashMap::new();
    for spec in &cli.views {
        let (bot, s) = view::parse(spec)?;
        if bot >= cli.count {
            bail!("--view for bot {bot}, but --count is {}", cli.count);
        }
        steps.insert(bot, s);
    }
    let mut nets: HashMap<usize, Vec<view::NetStep>> = HashMap::new();
    for spec in &cli.nets {
        let (bot, s) = view::parse_net(spec)?;
        if bot >= cli.count {
            bail!("--net for bot {bot}, but --count is {}", cli.count);
        }
        nets.insert(bot, s);
    }
    let media_host = media_host(&cli);
    let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
    let mut bots = tokio::task::JoinSet::new();
    for (index, token) in tokens(&cli)?.into_iter().enumerate() {
        let cfg = bot::BotConfig { user: format!("{}-{index}", cli.name), url: cli.url.clone(), token, media_host, steps: steps.remove(&index).unwrap_or_default(), net: nets.remove(&index).unwrap_or_default() };
        bots.spawn(bot::run(cfg, stop_rx.clone()));
    }
    let duration = cli.duration;
    tokio::spawn(async move {
        match duration {
            Some(s) => tokio::time::sleep(Duration::from_secs(s)).await,
            None => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
        let _ = stop_tx.send(true);
    });
    let mut ok = true;
    while let Some(done) = bots.join_next().await {
        let outcome = done?;
        let good = outcome.error.is_none() && outcome.received_media;
        ok &= good;
        println!("{}", serde_json::json!({ "bot": outcome.user, "event": "done", "ok": good, "received_media": outcome.received_media, "error": outcome.error }));
    }
    if !ok {
        std::process::exit(1);
    }
    Ok(())
}
