//! A host (or co-host): a camera in three layers and a microphone, both
//! made up (`media.rs`), sent until told to stop. Like a real sender it
//! makes a keyframe when asked for one, and stops the layers the server
//! says nobody wants.

use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use anyhow::{anyhow, Result};
use rtc::media_stream::MediaStreamTrack;
use rtc::peer_connection::sdp::RTCSessionDescription;
use rtc::rtp_transceiver::rtp_sender::{RTCRtpCodec, RTCRtpCodingParameters, RTCRtpEncodingParameters, RtpCodecKind};
use serde_json::{json, Value};
use webrtc::media_stream::track_local::static_rtp::TrackLocalStaticRTP;
use webrtc::media_stream::track_local::TrackLocal;
use webrtc::peer_connection::PeerConnectionEventHandler;

use super::media::{Stream, FPS, LAYERS};
use super::peer::{self, Asked};
use crate::sdp;
use crate::signal::Incoming;

const VIDEO: u8 = 96;
const AUDIO: u8 = 111;

struct Quiet;
#[async_trait::async_trait]
impl PeerConnectionEventHandler for Quiet {}

fn track(name: &str, ssrc: u32, kind: RtpCodecKind) -> Arc<TrackLocalStaticRTP> {
    let (mime, clock_rate, channels) = if kind == RtpCodecKind::Audio { ("audio/opus", 48_000, 2) } else { ("video/VP8", 90_000, 0) };
    let codec = RTCRtpCodec { mime_type: mime.into(), clock_rate, channels, ..Default::default() };
    let encoding = RTCRtpEncodingParameters { rtp_coding_parameters: RTCRtpCodingParameters { ssrc: Some(ssrc), ..Default::default() }, codec, ..Default::default() };
    Arc::new(TrackLocalStaticRTP::new(MediaStreamTrack::new("host".into(), name.into(), name.into(), kind, vec![encoding])))
}

/// Join and publish; media flows until the task that holds this is dropped.
/// Keyframes made are added to `keyframes`.
pub async fn run(url: String, token: String, user: String, index: u32, media_host: Option<IpAddr>, ready: tokio::sync::mpsc::Sender<Result<()>>, keyframes: Arc<AtomicU64>) {
    let asked = Asked::default();
    match Box::pin(start(&url, &token, &user, index, media_host, asked.clone())).await {
        Ok((joined, pc, sound, layers)) => {
            let _ = ready.send(Ok(())).await;
            let top = Arc::new(AtomicUsize::new(LAYERS.len() - 1));
            tokio::select! {
                () = send_sound(&sound, index) => {}
                () = send_video(&layers, index, &asked, &top, &keyframes) => {}
                why = follow(joined.events, &top) => eprintln!("{user}: {why}"),
            }
            joined.signal.close();
            let _ = pc.close().await;
        }
        Err(e) => {
            let _ = ready.send(Err(e.context(user))).await;
        }
    }
}

type Tracks = Vec<Arc<TrackLocalStaticRTP>>;

/// `layer` counts from 0; sound is after the last layer.
fn ssrc(index: u32, layer: u32) -> u32 {
    10_000 + index * 10 + layer
}

async fn start(url: &str, token: &str, user: &str, index: u32, media_host: Option<IpAddr>, asked: Asked) -> Result<(peer::Joined, Arc<dyn webrtc::peer_connection::PeerConnection>, Arc<TrackLocalStaticRTP>, Tracks)> {
    let joined = peer::join(url, token, user).await?;
    let transport = joined.signal.request("transport.create", json!({ "direction": "send" })).await?;
    let pc = peer::connection(Arc::new(Quiet), &[VIDEO], &[AUDIO], media_host, asked).await?;
    let mut layers = Tracks::new();
    for (layer, l) in (0..).zip(LAYERS) {
        let t = track(l.rid, ssrc(index, layer), RtpCodecKind::Video);
        pc.add_track(t.clone()).await?;
        layers.push(t);
    }
    let sound = track("sound", ssrc(index, 3), RtpCodecKind::Audio);
    pc.add_track(sound.clone()).await?;

    let offer = pc.create_offer(None).await?;
    let dtls = sdp::dtls_parameters(&offer.sdp)?;
    let answer = sdp::answer(&transport, &offer.sdp, media_host)?;
    pc.set_local_description(offer).await?;
    pc.set_remote_description(RTCSessionDescription::answer(answer)?).await?;
    let transport_id = &transport["transport_id"];
    joined.signal.request("transport.connect", json!({ "transport_id": transport_id, "dtls_parameters": dtls })).await?;

    let feedback = |list: &[(&str, &str)]| -> Value { list.iter().map(|(t, p)| json!({ "type": t, "parameter": p })).collect() };
    let encodings: Vec<Value> = (0..).zip(LAYERS).map(|(i, l)| json!({ "rid": l.rid, "ssrc": ssrc(index, i), "maxBitrate": l.bps })).collect();
    let sizes: Vec<Value> = LAYERS.iter().map(|l| json!({ "id": l.rid, "width": l.width, "height": l.height, "max_bitrate_bps": l.bps })).collect();
    joined
        .signal
        .request(
            "media.produce",
            json!({ "transport_id": transport_id, "kind": "video", "source": "camera", "layers": sizes, "rtp_parameters": {
                "mid": "video",
                "codecs": [{ "mimeType": "video/VP8", "payloadType": VIDEO, "clockRate": 90000, "parameters": {}, "rtcpFeedback": feedback(&peer::VIDEO_FEEDBACK) }],
                "headerExtensions": [], "encodings": encodings, "rtcp": { "cname": user, "reducedSize": true },
            } }),
        )
        .await?;
    joined
        .signal
        .request(
            "media.produce",
            json!({ "transport_id": transport_id, "kind": "audio", "source": "microphone", "rtp_parameters": {
                "mid": "audio",
                "codecs": [{ "mimeType": "audio/opus", "payloadType": AUDIO, "clockRate": 48000, "channels": 2, "parameters": {}, "rtcpFeedback": [] }],
                "headerExtensions": [], "encodings": [{ "ssrc": ssrc(index, 3) }], "rtcp": { "cname": user, "reducedSize": true },
            } }),
        )
        .await?;
    Ok((joined, pc, sound, layers))
}

async fn send_sound(track: &TrackLocalStaticRTP, index: u32) {
    let mut stream = Stream::new(ssrc(index, 3), AUDIO);
    let mut every = tokio::time::interval(Duration::from_millis(20));
    for tick in 0u32.. {
        every.tick().await;
        // Fails until connected.
        let _ = track.write_rtp(stream.sound(tick.wrapping_mul(960), super::now_us())).await;
    }
}

async fn send_video(tracks: &Tracks, index: u32, asked: &Asked, top: &AtomicUsize, keyframes: &AtomicU64) {
    let mut streams: Vec<Stream> = (0..).zip(LAYERS).map(|(i, _)| Stream::new(ssrc(index, i), VIDEO)).collect();
    let mut on = vec![false; LAYERS.len()];
    let mut every = tokio::time::interval(Duration::from_secs(1) / FPS);
    for tick in 0u32.. {
        every.tick().await;
        let top = top.load(Ordering::Relaxed);
        let wanted = std::mem::take(&mut *asked.lock().unwrap_or_else(PoisonError::into_inner));
        for (i, ((stream, track), layer)) in streams.iter_mut().zip(tracks).zip(LAYERS).enumerate() {
            // A layer that starts, starts with a keyframe.
            let starts = i <= top && !std::mem::replace(&mut on[i], i <= top);
            if i > top {
                continue;
            }
            let key = starts || wanted.contains(&stream.ssrc);
            keyframes.fetch_add(u64::from(key), Ordering::Relaxed);
            for packet in stream.frame(layer, key, tick.wrapping_mul(90_000 / FPS), super::now_us()) {
                let _ = track.write_rtp(packet).await;
            }
        }
    }
}

/// Follow which layers are wanted, until the connection ends.
async fn follow(mut events: tokio::sync::mpsc::UnboundedReceiver<Incoming>, top: &AtomicUsize) -> anyhow::Error {
    loop {
        match events.recv().await {
            Some(Incoming::Event(t, d)) if t == "media.send_layers" => {
                if let Some(i) = LAYERS.iter().position(|l| d["max_layer"] == l.rid) {
                    top.store(i, Ordering::Relaxed);
                }
            }
            Some(Incoming::Event(..)) => {}
            Some(Incoming::Closed(code)) => return anyhow!("closed (code {code:?})"),
            None => return anyhow!("closed"),
        }
    }
}
