//! A viewer: joins, receives every track over real WebRTC, and measures.

use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use rtc::peer_connection::sdp::RTCSessionDescription;
use rtc::rtp_transceiver::rtp_sender::RtpCodecKind;
use serde_json::{json, Value};
use webrtc::media_stream::track_remote::{TrackRemote, TrackRemoteEvent};
use webrtc::peer_connection::{PeerConnectionEventHandler, RTCPeerConnectionState};

use super::measure::{Histogram, Received, Totals};
use super::{media, now_us, peer};
use crate::signal::Incoming;
use crate::{sdp, vp8};

/// How one viewer is doing.
#[derive(Debug, Default)]
pub struct State {
    tracks: Vec<Arc<Mutex<Received>>>,
    /// From starting to connect to a whole keyframe's first packet.
    pub first_picture: Option<Duration>,
    /// How long chat took to arrive.
    chat: Histogram,
    /// The server said it sends no video for now (L4).
    pub sound_only: bool,
    /// Why it ended, if it did.
    pub failed: Option<String>,
}

pub type Shared = Arc<Mutex<State>>;

impl State {
    /// What arrived since the last call; expects `tracks` of them.
    pub fn take(&mut self, tracks: usize) -> (Totals, Histogram) {
        let at = Instant::now();
        let mut all = Totals::default();
        for t in &self.tracks {
            all.merge(&t.lock().unwrap_or_else(PoisonError::into_inner).take(at));
        }
        all.silent += tracks.saturating_sub(self.tracks.len()) as u64;
        (all, std::mem::take(&mut self.chat))
    }
}

fn lock(state: &Shared) -> std::sync::MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Handler {
    state: Shared,
    started: Instant,
}

#[async_trait::async_trait]
impl PeerConnectionEventHandler for Handler {
    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        if state == RTCPeerConnectionState::Failed {
            lock(&self.state).failed.get_or_insert_with(|| "media connection failed".into());
        }
    }

    async fn on_track(&self, track: Arc<dyn TrackRemote>) {
        if track.ssrcs().await.contains(&u32::try_from(sdp::PROBATOR_SSRC).unwrap_or_default()) {
            return;
        }
        let video = track.kind().await == RtpCodecKind::Video;
        let received = Arc::new(Mutex::new(Received::new(video)));
        lock(&self.state).tracks.push(received.clone());
        let (state, started) = (self.state.clone(), self.started);
        tokio::spawn(async move {
            let mut pictured = !video;
            while let Some(event) = track.poll().await {
                let TrackRemoteEvent::OnRtpPacket(packet) = event else { continue };
                let size = if video { vp8::keyframe_size(&packet.payload) } else { None };
                let delay = media::sent_at(&packet.payload).map(|at| now_us().saturating_sub(at) / 1000);
                if size.is_some() && !std::mem::replace(&mut pictured, true) {
                    lock(&state).first_picture.get_or_insert_with(|| started.elapsed());
                }
                received.lock().unwrap_or_else(PoisonError::into_inner).packet(packet.header.sequence_number, packet.payload.len(), packet.header.marker, size, delay, Instant::now());
            }
        });
    }
}

/// What a viewer is told to do.
#[derive(Debug, Clone)]
pub struct Viewer {
    pub url: String,
    pub token: String,
    pub user: String,
    pub media_host: Option<IpAddr>,
    /// Tracks to wait for before receiving them all.
    pub tracks: usize,
    /// How large each video is shown, if it says so.
    pub tile: Option<(u32, u32)>,
}

/// Watch until this task is dropped; what goes wrong is in `state`. Texts
/// from `chat` are sent.
pub async fn run(viewer: Viewer, state: Shared, mut chat: tokio::sync::mpsc::Receiver<()>) {
    if let Err(e) = Box::pin(watch(&viewer, &state, &mut chat)).await {
        lock(&state).failed.get_or_insert_with(|| format!("{e:#}"));
    }
}

async fn watch(v: &Viewer, state: &Shared, chat: &mut tokio::sync::mpsc::Receiver<()>) -> Result<()> {
    let started = Instant::now();
    let peer::Joined { signal, mut events, tracks } = peer::join(&v.url, &v.token, &v.user).await?;
    if tracks.len() < v.tracks {
        bail!("{} tracks in the room, not {}", tracks.len(), v.tracks);
    }
    let transport = signal.request("transport.create", json!({ "direction": "recv" })).await?;
    let mut sections: Vec<Value> = Vec::new();
    let mut consumers = Vec::new();
    for track in &tracks {
        let sub = signal.request("media.subscribe", json!({ "track_id": track["track_id"], "transport_id": transport["transport_id"] })).await.context("media.subscribe")?;
        sections.push(sub["rtp_parameters"].clone());
        consumers.push((sub["consumer_id"].clone(), track["kind"] == "video"));
    }
    if let Some(video) = sections.iter().zip(&consumers).find(|(_, (_, video))| *video).map(|(s, _)| s.clone()) {
        sections.push(sdp::probator(&video));
    }
    let types = |kind: &str| -> Vec<u8> {
        let mut types: Vec<u8> = sections.iter().filter_map(|s| s["codecs"].get(0)).filter(|c| c["mimeType"].as_str().is_some_and(|m| m.starts_with(kind))).filter_map(|c| c["payloadType"].as_u64()?.try_into().ok()).collect();
        types.sort_unstable();
        types.dedup();
        types
    };
    let handler = Arc::new(Handler { state: state.clone(), started });
    let pc = peer::connection(handler, &types("video"), &types("audio"), v.media_host, peer::Asked::default()).await?;
    pc.set_remote_description(RTCSessionDescription::offer(sdp::offer(&transport, &sections, v.media_host)?)?).await?;
    let answer = pc.create_answer(None).await?;
    let dtls = sdp::dtls_parameters(&answer.sdp)?;
    pc.set_local_description(answer).await?;
    signal.request("transport.connect", json!({ "transport_id": transport["transport_id"], "dtls_parameters": dtls })).await?;
    for (id, video) in &consumers {
        if let Some((w, h)) = v.tile.filter(|_| *video) {
            signal.request("media.set_visibility", json!({ "consumer_id": id, "visible": true, "size": { "w": w, "h": h } })).await?;
        }
        signal.request("media.consumer_resume", json!({ "consumer_id": id })).await?;
    }
    let mut sent = 0u64;
    loop {
        tokio::select! {
            event = events.recv() => match event {
                Some(Incoming::Event(t, d)) => {
                    if t == "subscription.level" {
                        lock(state).sound_only = d["level"].as_u64().is_some_and(|l| l >= 4);
                    }
                    if let Some(at) = d["text"].as_str().filter(|_| t == "chat.message").and_then(|t| t.strip_prefix("load ")?.parse::<u64>().ok()) {
                        lock(state).chat.add(now_us().saturating_sub(at) / 1000);
                    }
                }
                Some(Incoming::Closed(code)) => return Err(anyhow!("closed by the server (code {})", code.map_or("none".into(), |c| c.to_string()))),
                None => return Err(anyhow!("signalling ended")),
            },
            Some(()) = chat.recv() => {
                sent += 1;
                let d = json!({ "text": format!("load {}", now_us()), "client_msg_id": format!("{}-{sent}", v.user) });
                signal.request("chat.send", d).await.context("chat.send")?;
            }
        }
    }
}
