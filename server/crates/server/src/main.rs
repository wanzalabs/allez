//! Allez server: WebSocket edge in front of the engine.
//!
//! `allez` serves with `ALLEZ_*` configuration; `allez dev` serves
//! locally with no configuration.
//!
//! Routes: `GET /v0/ws` (protocol v0, subprotocol `allez.v0`),
//! `GET /healthz`, `GET /metrics` (Prometheus text).

mod buckets;
mod config;
mod dev;
mod egress;
mod egress_api;
mod follow;
mod inspect;
mod keys_db;
mod limits;
mod leftovers;
mod outbound;
mod outbox;
mod pg;
mod api;
mod api_log;
#[cfg(test)]
mod api_tests;
mod compositor;
mod gapfill;
mod hls;
mod policy_file;
mod project_webhooks;
mod session_db;
mod settings;
mod usage_db;
mod usage_log;
mod push;
mod vp8_repeat;
mod recorder;
mod recordings;
mod relay;
mod room_defaults;
mod rooms_api;
mod s3;
mod salvage;
mod webhook_db;
mod webhooks;

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::Router;
use clap::{Parser, Subcommand};
use futures_util::{SinkExt, StreamExt};
use allez_auth::KeyStore;
use allez_engine::events::{EventSink, UsageSink};
use allez_engine::{Engine, EngineConfig, Outbound};
use allez_media::mediasoup::{MediasoupEngine, RtcNetwork};
use tokio::sync::mpsc;
use tracing_subscriber::EnvFilter;

use crate::config::Config;

type AppEngine = Engine<MediasoupEngine, KeyStore>;
const SUBPROTOCOL: &str = "allez.v0";

#[derive(Debug, Parser)]
#[command(name = "allez", version, about = "Allez server")]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// A local server with no configuration, and tokens to join it.
    Dev(dev::DevArgs),
}

#[tokio::main]
async fn main() -> Result<()> {
    match Cli::parse().command {
        None => {
            let access = Access { inspect: inspect::Access::from_env()?, api: inspect::Access::from_var("ALLEZ_API_SECRET")? };
            let egress_dir = std::env::var_os("ALLEZ_EGRESS_DIR").map(std::path::PathBuf::from);
            serve(Config::from_env()?, access, egress_dir, None).await
        }
        Some(Command::Dev(args)) => match dev::prepare(args)? {
            dev::DevRun::Serve(config, banner, egress_dir) => serve(config, Access { inspect: inspect::Access::Open, api: inspect::Access::Open }, Some(egress_dir), Some(banner)).await,
            dev::DevRun::Done => Ok(()),
        },
    }
}

/// Who may use the inspector and the Server API.
struct Access {
    inspect: inspect::Access,
    api: inspect::Access,
}

/// Run the server until a shutdown signal; print `banner` once listening.
/// With `egress_dir` (and ffmpeg found), egress runs.
async fn serve(config: Config, access: Access, egress_dir: Option<std::path::PathBuf>, banner: Option<dev::Banner>) -> Result<()> {
    init_tracing(config.log_json);
    tracing::info!(?config, "starting");

    let network = RtcNetwork { listen_ip: config.rtc_ip, announced_address: config.announced_address.clone(), ports: config.rtc_ports.clone() };
    let media = MediasoupEngine::start(config.workers, network).await.context("start mediasoup")?;
    let keys_file = match std::env::var("ALLEZ_KEYS_FILE") {
        Ok(path) => Some(std::fs::read_to_string(&path).with_context(|| format!("ALLEZ_KEYS_FILE {path}"))?),
        Err(_) => None,
    };
    let verifier = keys(&config.token_secret, keys_file.as_deref())?;
    if let Some(database) = keys_db::Config::from_env()? {
        keys_db::follow(database, verifier.live()).await?;
    }
    let mut engine_config = EngineConfig::default();
    // `ALLEZ_LADDER=off` keeps every viewer at L0 (for comparisons).
    engine_config.ladder.enabled = !matches!(std::env::var("ALLEZ_LADDER").as_deref(), Ok("off" | "0" | "false"));
    tracing::info!(ladder = engine_config.ladder.enabled, "bandwidth ladder");
    engine_config.turn = turn_config()?;
    // Under `allez dev` the webhook spool sits next to the egress files.
    let default_spool = banner.as_ref().and(egress_dir.as_ref()).and_then(|d| d.parent()).map(|d| d.join("webhooks"));
    // Other projects' spools: `projects/<id>` beside the default's.
    let spool_root = std::env::var("ALLEZ_WEBHOOK_DIR").map(std::path::PathBuf::from).ok().or_else(|| default_spool.clone()).unwrap_or_else(|| "webhooks".into()).join("projects");
    let hooks = project_webhooks::start(webhooks::WebhookConfig::from_env(default_spool)?, keys_file.as_deref(), &spool_root)?;
    if !hooks.is_empty() {
        tracing::info!(projects = hooks.len(), "webhooks per project");
    }
    // Under `allez dev`, usage and sessions go beside the egress files too.
    let dev_dir = banner.as_ref().and(egress_dir.as_ref()).and_then(|d| d.parent());
    engine_config.events.app = std::env::var("ALLEZ_APP_ID").unwrap_or_else(|_| "default".into());
    engine_config.events.usage = usage_sink(dev_dir)?;
    let mut runner = egress_dir.clone().and_then(egress::FfmpegRunner::find);
    let mut sinks = event_sinks(hooks, dev_dir, &mut engine_config.events)?;
    sinks.extend(recordings_out(runner.as_mut(), dev_dir).await?);
    engine_config.events.sink = if sinks.is_empty() { None } else { Some(Arc::new(session_db::Every(sinks))) };
    engine_config.egress = runner.clone().map(|r| Arc::new(r) as Arc<dyn allez_engine::egress::EgressRunner>);
    if let Ok(path) = std::env::var("ALLEZ_POLICY") {
        let file = policy_file::read(&path)?;
        engine_config.policy = policy_file::room_policy(&file, &engine_config.policy).with_context(|| format!("policy {path}"))?;
        engine_config.auto_create = file.auto_create.unwrap_or(true);
        let topics: Vec<&str> = engine_config.policy.data.topics().iter().map(|t| t.name.as_str()).collect();
        tracing::info!(?topics, auto_create = engine_config.auto_create, "room policy");
    }
    if let Ok(url) = std::env::var("ALLEZ_ROOM_DEFAULTS_DATABASE_URL") {
        let defaults = room_defaults::follow(pg::config("ALLEZ_ROOM_DEFAULTS_DATABASE_URL", &url)?, engine_config.policy.clone()).await?;
        engine_config.project_policies = Some(Arc::new(defaults));
    }
    if let Ok(url) = std::env::var("ALLEZ_LIMITS_DATABASE_URL") {
        engine_config.limits = limits::start(pg::config("ALLEZ_LIMITS_DATABASE_URL", &url)?, limits::REPORT_EVERY).await?;
    }
    let engine = Arc::new(Engine::new(media, verifier, engine_config));

    tracing::info!(inspect = ?access.inspect, api = ?access.api, "session inspector and Server API");
    let inspector = inspect::routes(engine.clone(), access.inspect);
    let server_api = api::routes(engine.clone(), access.api, runner, api_log(dev_dir)?);
    let app = Router::new().route("/v0/ws", get(ws)).route("/healthz", get(|| async { "ok" })).route("/metrics", get(metrics)).with_state(engine).merge(inspector).merge(server_api);
    let listener = tokio::net::TcpListener::bind(config.listen).await.with_context(|| format!("bind {}", config.listen))?;
    tracing::info!(listen = %config.listen, "listening");
    if let Some(banner) = banner {
        banner.print();
    }
    axum::serve(listener, app).with_graceful_shutdown(shutdown_signal()).await?;
    tracing::info!("stopped");
    Ok(())
}

/// Who hears what happens in rooms: the webhooks set here, a console's
/// webhooks (`ALLEZ_WEBHOOKS_DATABASE_URL`) and its session
/// history (`ALLEZ_SESSIONS_DATABASE_URL`), which connection
/// quality is part of.
fn event_sinks(hooks: project_webhooks::ProjectWebhooks, dev_dir: Option<&std::path::Path>, events: &mut allez_engine::events::Events) -> Result<Vec<Arc<dyn EventSink>>> {
    let spool = |var: &str, name: &str| spool(var, name, dev_dir);
    let mut sinks: Vec<Arc<dyn EventSink>> = Vec::new();
    if !hooks.is_empty() {
        sinks.push(Arc::new(hooks));
    }
    if let Ok(url) = std::env::var("ALLEZ_WEBHOOKS_DATABASE_URL") {
        let secret = std::env::var("ALLEZ_KEYS_SECRET").context("ALLEZ_WEBHOOKS_DATABASE_URL needs ALLEZ_KEYS_SECRET, to open the endpoints' secrets")?;
        // Customers choose these addresses: never this network, except in development.
        let private = dev_dir.is_some() || matches!(std::env::var("ALLEZ_WEBHOOKS_ALLOW_PRIVATE").as_deref(), Ok("1" | "true"));
        let config = webhook_db::Config {
            database: pg::config("ALLEZ_WEBHOOKS_DATABASE_URL", &url)?,
            secrets: allez_auth::SecretsKey::from_base64(&secret).context("ALLEZ_KEYS_SECRET")?,
            outbound: outbound::Outbound::new(private)?,
        };
        tracing::info!(private_addresses = private, "webhooks from a console");
        sinks.push(Arc::new(webhook_db::start(config, &spool("ALLEZ_WEBHOOKS_SPOOL_DIR", "webhooks-spool"))?));
    }
    if let Ok(url) = std::env::var("ALLEZ_SESSIONS_DATABASE_URL") {
        let history = Arc::new(session_db::start(pg::config("ALLEZ_SESSIONS_DATABASE_URL", &url)?, spool("ALLEZ_SESSIONS_SPOOL_DIR", "sessions-spool"), session_db::ALIVE_EVERY)?);
        events.quality = Some(history.clone());
        sinks.push(history);
    }
    Ok(sinks)
}

/// The directory `var` names; under `allez dev`, `name` beside the egress files.
fn spool(var: &str, name: &str, dev_dir: Option<&std::path::Path>) -> std::path::PathBuf {
    std::env::var_os(var).map(std::path::PathBuf::from).or_else(|| dev_dir.map(|d| d.join(name))).unwrap_or_else(|| name.into())
}

/// Finished recordings to their project's bucket: the operator's
/// (`ALLEZ_STORAGE_URL`) for its own, and for a console's
/// what each connected there (`ALLEZ_BUCKETS_DATABASE_URL`).
/// And how outputs are going to a console (`ALLEZ_RECORDINGS_DATABASE_URL`).
async fn recordings_out(runner: Option<&mut egress::FfmpegRunner>, dev_dir: Option<&std::path::Path>) -> Result<Option<Arc<dyn EventSink>>> {
    let Some(runner) = runner else { return Ok(None) };
    runner.buckets = buckets::Buckets::new(s3::Bucket::from_env()?);
    if let Ok(url) = std::env::var("ALLEZ_BUCKETS_DATABASE_URL") {
        let secret = std::env::var("ALLEZ_KEYS_SECRET").context("ALLEZ_BUCKETS_DATABASE_URL needs ALLEZ_KEYS_SECRET, to open the buckets' secrets")?;
        let secrets = allez_auth::SecretsKey::from_base64(&secret).context("ALLEZ_KEYS_SECRET")?;
        // Customers choose these addresses: never this network, except in development.
        let private = dev_dir.is_some() || matches!(std::env::var("ALLEZ_BUCKETS_ALLOW_PRIVATE").as_deref(), Ok("1" | "true"));
        runner.buckets.follow(pg::config("ALLEZ_BUCKETS_DATABASE_URL", &url)?, secrets, private).await?;
    }
    let reports = match std::env::var("ALLEZ_RECORDINGS_DATABASE_URL") {
        Ok(url) => Some(Arc::new(outbox::start(outbox::Destination {
            database: pg::config("ALLEZ_RECORDINGS_DATABASE_URL", &url)?,
            function: "allez_record_recordings",
            spool: spool("ALLEZ_RECORDINGS_SPOOL_DIR", "recordings-spool", dev_dir),
            what: "recordings",
        })?)),
        Err(_) => None,
    };
    if runner.buckets.any() {
        recordings::start(recordings::Store { runner: runner.clone(), reports: reports.clone() });
    }
    Ok(reports.map(|out| Arc::new(recordings::Reports { out, buckets: runner.buckets.clone() }) as Arc<dyn EventSink>))
}

/// Projects' Server API requests to a console
/// (`ALLEZ_API_LOG_DATABASE_URL`).
fn api_log(dev_dir: Option<&std::path::Path>) -> Result<Option<Arc<api_log::ApiLog>>> {
    let Ok(url) = std::env::var("ALLEZ_API_LOG_DATABASE_URL") else { return Ok(None) };
    let log = api_log::start(pg::config("ALLEZ_API_LOG_DATABASE_URL", &url)?, spool("ALLEZ_API_LOG_SPOOL_DIR", "api-log-spool", dev_dir))?;
    Ok(Some(Arc::new(log)))
}

/// Where usage records go: a console's database
/// (`ALLEZ_USAGE_DATABASE_URL`), a log on disk (`ALLEZ_USAGE_DIR`),
/// or both. Under `allez dev`, the log unless told otherwise.
fn usage_sink(dev_dir: Option<&std::path::Path>) -> Result<Option<Arc<dyn UsageSink>>> {
    let dir = |var: &str| std::env::var_os(var).map(std::path::PathBuf::from);
    let database = match std::env::var("ALLEZ_USAGE_DATABASE_URL") {
        Ok(url) => {
            let spool = dir("ALLEZ_USAGE_SPOOL_DIR").or_else(|| dev_dir.map(|d| d.join("usage-spool"))).unwrap_or_else(|| "usage-spool".into());
            Some(usage_db::start(pg::config("ALLEZ_USAGE_DATABASE_URL", &url)?, spool)?)
        }
        Err(_) => None,
    };
    let log_dir = dir("ALLEZ_USAGE_DIR").or_else(|| dev_dir.filter(|_| database.is_none()).map(|d| d.join("usage")));
    let log = log_dir.map(usage_log::start).transpose().context("ALLEZ_USAGE_DIR")?;
    Ok(match (database, log) {
        (Some(database), Some(log)) => Some(Arc::new(usage_db::Both(database, log))),
        (Some(database), None) => Some(Arc::new(database)),
        (None, Some(log)) => Some(Arc::new(log)),
        (None, None) => None,
    })
}

fn init_tracing(json: bool) {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,allez=debug"));
    let builder = tracing_subscriber::fmt().with_env_filter(filter);
    if json {
        builder.json().init();
    } else {
        builder.init();
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
    tracing::info!("shutdown signal received");
}

async fn metrics(State(engine): State<Arc<AppEngine>>) -> impl IntoResponse {
    format!("# TYPE allez_rooms gauge\nallez_rooms {}\n", engine.room_count().await)
}

async fn ws(upgrade: WebSocketUpgrade, State(engine): State<Arc<AppEngine>>) -> impl IntoResponse {
    upgrade.protocols([SUBPROTOCOL]).max_frame_size(64 * 1024).max_message_size(64 * 1024).on_upgrade(move |socket| connection(socket, engine))
}

/// Bridge one WebSocket to the engine's channel interface.
async fn connection(socket: WebSocket, engine: Arc<AppEngine>) {
    let (mut sink, mut stream) = socket.split();
    let (inbound_tx, inbound_rx) = mpsc::channel::<String>(64);
    let (outbound_tx, mut outbound_rx) = mpsc::channel::<Outbound>(512);

    let reader = tokio::spawn(async move {
        while let Some(Ok(message)) = stream.next().await {
            match message {
                Message::Text(text) => {
                    if inbound_tx.send(text.to_string()).await.is_err() {
                        break;
                    }
                }
                Message::Close(_) => break,
                _ => {}
            }
        }
    });
    let writer = tokio::spawn(async move {
        while let Some(item) = outbound_rx.recv().await {
            let result = match item {
                Outbound::Frame(text) => sink.send(Message::Text(text.into())).await,
                Outbound::Close(code, reason) => {
                    let _ = sink.send(Message::Close(Some(CloseFrame { code, reason: reason.into() }))).await;
                    break;
                }
            };
            if result.is_err() {
                break;
            }
        }
        let _ = tokio::time::timeout(Duration::from_secs(1), sink.close()).await;
    });

    engine.serve(inbound_rx, outbound_tx).await;
    reader.abort();
    let _ = writer.await;
}

/// `ALLEZ_TURN_URLS` (comma-separated) and `ALLEZ_TURN_SECRET`, with
/// optional `ALLEZ_TURN_TTL_SECS` (default 12 h): TURN relays handed
/// to clients with fresh credentials per transport.
fn turn_config() -> anyhow::Result<Option<allez_engine::TurnConfig>> {
    let Ok(urls) = std::env::var("ALLEZ_TURN_URLS") else { return Ok(None) };
    let urls: Vec<String> = urls.split(',').map(str::trim).filter(|u| !u.is_empty()).map(str::to_owned).collect();
    if let Some(bad) = urls.iter().find(|u| !(u.starts_with("turn:") || u.starts_with("turns:"))) {
        anyhow::bail!("ALLEZ_TURN_URLS: {bad} is not a turn: / turns: URL");
    }
    let secret = std::env::var("ALLEZ_TURN_SECRET").map_err(|_| anyhow::anyhow!("ALLEZ_TURN_URLS needs ALLEZ_TURN_SECRET"))?;
    let ttl = std::env::var("ALLEZ_TURN_TTL_SECS").ok().map(|s| s.parse::<u64>()).transpose()?.unwrap_or(12 * 3600);
    tracing::info!(?urls, ttl_secs = ttl, "TURN relays");
    Ok(Some(allez_engine::TurnConfig { urls, secret: secret.into_bytes(), ttl: std::time::Duration::from_secs(ttl) }))
}

/// The keys tokens may be signed with: `ALLEZ_TOKEN_SECRET`
/// as the default project's, plus `ALLEZ_KEYS_FILE` (a JSON list of
/// `{project, kid, secret}`) for more projects. Secrets are never logged.
fn keys(token_secret: &str, keys_file: Option<&str>) -> Result<KeyStore> {
    let store = KeyStore::single(token_secret.as_bytes()).context("ALLEZ_TOKEN_SECRET")?;
    let store = match keys_file {
        Some(json) => store.with_file(json).context("ALLEZ_KEYS_FILE")?,
        None => store,
    };
    tracing::info!(keys = store.len(), "token keys");
    Ok(store)
}
