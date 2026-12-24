//! One bot viewer: join, subscribe to the first video track over real
//! WebRTC, follow its tile timeline, and count what arrives.

use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use rtc::interceptor::Registry;
use rtc::peer_connection::configuration::interceptor_registry::register_default_interceptors;
use rtc::peer_connection::configuration::media_engine::{MediaEngine, MIME_TYPE_VP8};
use rtc::peer_connection::configuration::RTCConfigurationBuilder;
use rtc::peer_connection::sdp::RTCSessionDescription;
use rtc::rtp_transceiver::rtp_sender::{RTCPFeedback, RTCRtpCodec, RTCRtpCodecParameters, RtpCodecKind};
use serde_json::{json, Value};
use tokio::sync::mpsc;
use webrtc::media_stream::track_remote::{TrackRemote, TrackRemoteEvent};
use webrtc::peer_connection::{PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler, RTCIceConnectionState, RTCPeerConnectionState};

use crate::signal::{Incoming, Signal};
use crate::shaper::{Link, ShapedRuntime};
use crate::view::{NetStep, Step, Tile};
use crate::{sdp, vp8};

/// RTCP feedback the stack really generates (default interceptors: NACK,
/// TWCC receiver, RTCP reports). Advertising more would mislead the
/// server's bandwidth estimation.
const FEEDBACK: [(&str, &str); 3] = [("nack", ""), ("nack", "pli"), ("transport-cc", "")];

/// Header extensions the stack really handles.
const EXTENSIONS: [&str; 2] = ["urn:ietf:params:rtp-hdrext:sdes:mid", "http://www.ietf.org/id/draft-holmer-rmcat-transport-wide-cc-extensions-01"];

/// What one bot is told to do.
#[derive(Debug, Clone)]
pub struct BotConfig {
    pub user: String,
    pub url: String,
    pub token: String,
    pub media_host: Option<IpAddr>,
    pub steps: Vec<Step>,
    pub net: Vec<NetStep>,
}

/// What arrived so far on the bot's track.
#[derive(Debug, Default)]
pub struct Counters {
    pub packets: u64,
    pub bytes: u64,
    pub frames: u64,
    /// From the last keyframe; `None` until one arrives.
    pub size: Option<(u16, u16)>,
    /// Bandwidth probes received on the probator stream.
    pub probe_packets: u64,
    pub probe_bytes: u64,
}

/// The result of one bot's run.
#[derive(Debug)]
pub struct Outcome {
    pub user: String,
    pub received_media: bool,
    /// Why it stopped early (closed by the server, failed), if it did.
    pub error: Option<String>,
}

#[derive(Clone)]
struct Handler {
    counters: Arc<Mutex<Counters>>,
    failed: mpsc::UnboundedSender<String>,
    /// State changes, for the log.
    states: mpsc::UnboundedSender<String>,
}

#[async_trait::async_trait]
impl PeerConnectionEventHandler for Handler {
    async fn on_ice_connection_state_change(&self, state: RTCIceConnectionState) {
        let _ = self.states.send(format!("ice {state}"));
    }

    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        let _ = self.states.send(format!("peer {state}"));
        if matches!(state, RTCPeerConnectionState::Failed) {
            let _ = self.failed.send(format!("peer connection {state}"));
        }
    }

    async fn on_track(&self, track: Arc<dyn TrackRemote>) {
        if track.ssrcs().await.contains(&u32::try_from(sdp::PROBATOR_SSRC).unwrap_or_default()) {
            // Bandwidth probes, not media: counted apart.
            let counters = self.counters.clone();
            tokio::spawn(async move {
                while let Some(event) = track.poll().await {
                    if let TrackRemoteEvent::OnRtpPacket(packet) = event {
                        let mut c = counters.lock().unwrap_or_else(PoisonError::into_inner);
                        c.probe_packets += 1;
                        c.probe_bytes += packet.payload.len() as u64;
                    }
                }
            });
            return;
        }
        let counters = self.counters.clone();
        tokio::spawn(async move {
            while let Some(event) = track.poll().await {
                if let TrackRemoteEvent::OnRtpPacket(packet) = event {
                    let mut c = counters.lock().unwrap_or_else(PoisonError::into_inner);
                    c.packets += 1;
                    c.bytes += packet.payload.len() as u64;
                    if packet.header.marker {
                        c.frames += 1;
                    }
                    if let Some(size) = vp8::keyframe_size(&packet.payload) {
                        c.size = Some(size);
                    }
                }
            }
        });
    }
}

/// The capabilities we send in `media.device`: the router's VP8 with only
/// the feedback and extensions this stack really implements (no RTX).
fn device_caps(router: &Value) -> Result<Value> {
    let vp8 = router["codecs"].as_array().and_then(|c| c.iter().find(|c| c["mimeType"].as_str().is_some_and(|m| m.eq_ignore_ascii_case(MIME_TYPE_VP8)))).ok_or_else(|| anyhow!("router has no VP8"))?;
    let mut vp8 = vp8.clone();
    vp8["rtcpFeedback"] = FEEDBACK.iter().map(|(t, p)| json!({ "type": t, "parameter": p })).collect();
    let extensions: Vec<Value> =
        router["headerExtensions"].as_array().into_iter().flatten().filter(|e| e["kind"] == "video" && EXTENSIONS.contains(&e["uri"].as_str().unwrap_or_default())).cloned().collect();
    Ok(json!({ "codecs": [vp8], "headerExtensions": extensions }))
}

async fn peer_connection(handler: Arc<Handler>, payload_type: u8, media_host: Option<IpAddr>, link: Arc<Link>) -> Result<Arc<dyn PeerConnection>> {
    let mut media = MediaEngine::default();
    // The consumer's payload type, and mediasoup's probator one (127): the
    // probes must be accepted and acknowledged, or the server's estimate
    // never grows back after a dip.
    for pt in [payload_type, 127] {
        let rtcp_feedback = FEEDBACK.iter().map(|(t, p)| RTCPFeedback { typ: (*t).to_owned(), parameter: (*p).to_owned() }).collect();
        media.register_codec(
            RTCRtpCodecParameters { rtp_codec: RTCRtpCodec { mime_type: MIME_TYPE_VP8.to_owned(), clock_rate: 90000, channels: 0, sdp_fmtp_line: String::new(), rtcp_feedback }, payload_type: pt },
            RtpCodecKind::Video,
        )?;
    }
    let registry = register_default_interceptors(Registry::new(), &mut media)?;
    let pc = Box::pin(
        PeerConnectionBuilder::new()
            .with_configuration(RTCConfigurationBuilder::new().build())
            .with_media_engine(media)
            .with_interceptor_registry(registry)
            .with_handler(handler)
            // Inbound packets pass through the bot's shaped link.
            .with_runtime(ShapedRuntime::new(link))
            // The stack gathers no loopback candidate when bound to 0.0.0.0, so a
            // server on this machine is unreachable that way: bind to loopback.
            .with_udp_addrs(vec![if media_host.is_some_and(|h| h.is_loopback()) { "127.0.0.1:0" } else { "0.0.0.0:0" }])
            .build(),
    )
    .await?;
    Ok(Arc::new(pc))
}

/// Run one bot until `stop` or until it fails; `report` gets a JSON line
/// every 2 s.
pub async fn run(cfg: BotConfig, stop: tokio::sync::watch::Receiver<bool>) -> Outcome {
    let counters = Arc::new(Mutex::new(Counters::default()));
    let result = Box::pin(run_inner(&cfg, counters.clone(), stop)).await;
    let received_media = counters.lock().unwrap_or_else(PoisonError::into_inner).packets > 0;
    Outcome { user: cfg.user, received_media, error: result.err().map(|e| format!("{e:#}")) }
}

async fn run_inner(cfg: &BotConfig, counters: Arc<Mutex<Counters>>, mut stop: tokio::sync::watch::Receiver<bool>) -> Result<()> {
    let (signal, mut events) = Signal::connect(&cfg.url).await?;
    let joined = signal
        .request("room.join", json!({ "token": cfg.token, "device_id": format!("{}-device", cfg.user), "client": { "sdk": "bot", "sdk_version": env!("CARGO_PKG_VERSION"), "platform": "headless" } }))
        .await
        .context("room.join")?;
    let router = signal.request("media.capabilities", json!({})).await?["router_rtp_capabilities"].clone();
    signal.request("media.device", json!({ "rtp_capabilities": device_caps(&router)? })).await?;

    // The first video track: already there, or the next one published.
    let first_video = |tracks: &Value| tracks.as_array().into_iter().flatten().find(|t| t["kind"] == "video").and_then(|t| t["track_id"].as_str().map(str::to_owned));
    let mut track_id = first_video(&joined["snapshot"]["tracks"]);
    while track_id.is_none() {
        match events.recv().await {
            Some(Incoming::Event(t, d)) if t == "track.published" => track_id = first_video(&json!([d["track"]])),
            Some(Incoming::Closed(code)) => bail!("closed before any video track (code {code:?})"),
            None => bail!("closed before any video track"),
            _ => {}
        }
    }
    let track_id = track_id.expect("loop exits with a track");

    let transport = signal.request("transport.create", json!({ "direction": "recv" })).await?;
    let sub = signal.request("media.subscribe", json!({ "track_id": track_id, "transport_id": transport["transport_id"] })).await?;
    let consumer_id = sub["consumer_id"].as_str().ok_or_else(|| anyhow!("no consumer id"))?.to_owned();
    let pt = sub["rtp_parameters"]["codecs"][0]["payloadType"].as_u64().and_then(|p| u8::try_from(p).ok()).ok_or_else(|| anyhow!("no payload type"))?;

    let (failed, mut failures) = mpsc::unbounded_channel();
    let (states, mut state_changes) = mpsc::unbounded_channel();
    let link = Link::new();
    let pc = Box::pin(peer_connection(Arc::new(Handler { counters: counters.clone(), failed, states }), pt, cfg.media_host, link.clone())).await?;
    let sections = [sub["rtp_parameters"].clone(), sdp::probator(&sub["rtp_parameters"])];
    pc.set_remote_description(RTCSessionDescription::offer(sdp::offer(&transport, &sections, cfg.media_host)?)?).await?;
    let answer = pc.create_answer(None).await?;
    let dtls = sdp::dtls_parameters(&answer.sdp)?;
    if std::env::var_os("ALLEZ_BOT_SDP").is_some() {
        eprintln!("--- answer ---\n{}", answer.sdp);
    }
    pc.set_local_description(answer).await?;
    signal.request("transport.connect", json!({ "transport_id": transport["transport_id"], "dtls_parameters": dtls })).await?;
    signal.request("media.consumer_resume", json!({ "consumer_id": consumer_id })).await?;
    log(cfg, "subscribed", json!({ "track_id": track_id, "consumer_id": consumer_id }));

    let started = Instant::now();
    let mut steps = cfg.steps.iter().peekable();
    let mut net = cfg.net.iter().peekable();
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    let mut last_report = Instant::now();
    let mut last_bytes = 0;
    let outcome = loop {
        tokio::select! {
            _ = tick.tick() => {
                while let Some(step) = steps.next_if(|s| started.elapsed() >= s.at) {
                    let d = match step.tile {
                        Tile::Shown(w, h) => json!({ "consumer_id": consumer_id, "visible": true, "size": { "w": w, "h": h } }),
                        Tile::Hidden => json!({ "consumer_id": consumer_id, "visible": false }),
                    };
                    signal.request("media.set_visibility", d).await.context("media.set_visibility")?;
                    log(cfg, "tile", json!({ "tile": format!("{:?}", step.tile) }));
                }
                while let Some(step) = net.next_if(|s| started.elapsed() >= s.at) {
                    link.set(step.shape);
                    log(cfg, "net", json!({ "net": step.shape.to_string() }));
                }
                if last_report.elapsed() >= Duration::from_secs(2) {
                    let elapsed = last_report.elapsed().as_secs_f64();
                    last_report = Instant::now();
                    let c = counters.lock().unwrap_or_else(PoisonError::into_inner);
                    // Precision loss above 2^52 bytes doesn't matter for a rate.
                    #[allow(clippy::cast_precision_loss)]
                    let kbps = ((c.bytes - last_bytes) as f64 * 8.0 / 1000.0 / elapsed).round();
                    last_bytes = c.bytes;
                    let dropped = link.dropped_queue.load(std::sync::atomic::Ordering::Relaxed) + link.dropped_loss.load(std::sync::atomic::Ordering::Relaxed);
                    log(cfg, "stats", json!({ "packets": c.packets, "bytes": c.bytes, "kbps": kbps, "frames": c.frames, "size": c.size.map(|(w, h)| format!("{w}x{h}")), "dropped": dropped, "probes": c.probe_packets, "ssrcs": link.ssrc_counts() }));
                }
            }
            event = events.recv() => match event {
                Some(Incoming::Event(t, d)) if t == "subscription.layer" => log(cfg, "layer", json!({ "layer": d["layer"], "reason": d["reason"] })),
                Some(Incoming::Event(..)) => {}
                Some(Incoming::Closed(code)) => break Err(anyhow!("closed by the server (code {})", code.map_or("none".into(), |c| c.to_string()))),
                None => break Err(anyhow!("signalling ended")),
            },
            Some(why) = failures.recv() => break Err(anyhow!(why)),
            Some(state) = state_changes.recv() => log(cfg, "state", json!({ "state": state })),
            _ = stop.changed() => break Ok(()),
        }
    };
    let _ = signal.request("room.leave", json!({})).await;
    signal.close();
    let _ = pc.close().await;
    outcome
}

/// One JSON line on stdout.
pub fn log(cfg: &BotConfig, what: &str, mut fields: Value) {
    if let Some(map) = fields.as_object_mut() {
        map.insert("bot".into(), json!(cfg.user));
        map.insert("event".into(), json!(what));
        map.insert("t_ms".into(), json!(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis())));
    }
    println!("{fields}");
}
