//! What hosts and viewers share: joining, and a peer connection that offers
//! only what this stack really does.

use std::collections::HashSet;
use std::collections::VecDeque;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use anyhow::{Context, Result};
use rtc::interceptor::{Interceptor, Packet, Registry, Slot, StreamInfo, TaggedPacket};
use rtc::peer_connection::configuration::interceptor_registry::register_default_interceptors;
use rtc::peer_connection::configuration::media_engine::{MediaEngine, MIME_TYPE_OPUS, MIME_TYPE_VP8};
use rtc::peer_connection::configuration::RTCConfigurationBuilder;
use rtc::rtcp::payload_feedbacks::full_intra_request::FullIntraRequest;
use rtc::rtcp::payload_feedbacks::picture_loss_indication::PictureLossIndication;
use rtc::rtp_transceiver::rtp_sender::{RTCPFeedback, RTCRtpCodec, RTCRtpCodecParameters, RtpCodecKind};
use rtc::sansio::Protocol;
use serde_json::{json, Value};
use tokio::sync::mpsc;
use webrtc::peer_connection::{PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler};

use crate::signal::{Incoming, Signal};

pub const VIDEO_FEEDBACK: [(&str, &str); 3] = [("nack", ""), ("nack", "pli"), ("transport-cc", "")];
pub const AUDIO_FEEDBACK: [(&str, &str); 1] = [("transport-cc", "")];
const EXTENSIONS: [&str; 2] = ["urn:ietf:params:rtp-hdrext:sdes:mid", "http://www.ietf.org/id/draft-holmer-rmcat-transport-wide-cc-extensions-01"];

pub struct Joined {
    pub signal: Arc<Signal>,
    pub events: mpsc::UnboundedReceiver<Incoming>,
    pub tracks: Vec<Value>,
}

/// Join, and say what this stack can receive.
pub async fn join(url: &str, token: &str, user: &str) -> Result<Joined> {
    let (signal, events) = Signal::connect(url).await?;
    let client = json!({ "sdk": "bot", "sdk_version": env!("CARGO_PKG_VERSION"), "platform": "headless" });
    let joined = signal.request("room.join", json!({ "token": token, "device_id": format!("{user}-device"), "client": client })).await.context("room.join")?;
    let router = signal.request("media.capabilities", json!({})).await?["router_rtp_capabilities"].clone();
    signal.request("media.device", json!({ "rtp_capabilities": device_caps(&router) })).await?;
    Ok(Joined { signal, events, tracks: joined["snapshot"]["tracks"].as_array().cloned().unwrap_or_default() })
}

fn feedback(list: &[(&str, &str)]) -> Value {
    list.iter().map(|(t, p)| json!({ "type": t, "parameter": p })).collect()
}

/// The router's Opus and VP8, with the feedback we send; no RTX.
fn device_caps(router: &Value) -> Value {
    let codecs: Vec<Value> = router["codecs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let mime = c["mimeType"].as_str()?;
            let list = if mime.eq_ignore_ascii_case(MIME_TYPE_VP8) {
                &VIDEO_FEEDBACK[..]
            } else if mime.eq_ignore_ascii_case(MIME_TYPE_OPUS) {
                &AUDIO_FEEDBACK[..]
            } else {
                return None;
            };
            let mut codec = c.clone();
            codec["rtcpFeedback"] = feedback(list);
            Some(codec)
        })
        .collect();
    let extensions: Vec<Value> = router["headerExtensions"].as_array().into_iter().flatten().filter(|e| EXTENSIONS.contains(&e["uri"].as_str().unwrap_or_default())).cloned().collect();
    json!({ "codecs": codecs, "headerExtensions": extensions })
}

/// Streams a keyframe was asked for.
pub type Asked = Arc<Mutex<HashSet<u32>>>;

/// A peer connection with these payload types.
pub async fn connection(handler: Arc<dyn PeerConnectionEventHandler>, video: &[u8], audio: &[u8], media_host: Option<IpAddr>, asked: Asked) -> Result<Arc<dyn PeerConnection>> {
    let mut media = MediaEngine::default();
    let codec = |mime: &str, clock_rate, channels, list: &[(&str, &str)]| RTCRtpCodec {
        mime_type: mime.to_owned(),
        clock_rate,
        channels,
        sdp_fmtp_line: String::new(),
        rtcp_feedback: list.iter().map(|(t, p)| RTCPFeedback { typ: (*t).to_owned(), parameter: (*p).to_owned() }).collect(),
    };
    for pt in video {
        media.register_codec(RTCRtpCodecParameters { rtp_codec: codec(MIME_TYPE_VP8, 90_000, 0, &VIDEO_FEEDBACK), payload_type: *pt }, RtpCodecKind::Video)?;
    }
    for pt in audio {
        media.register_codec(RTCRtpCodecParameters { rtp_codec: codec(MIME_TYPE_OPUS, 48_000, 2, &AUDIO_FEEDBACK), payload_type: *pt }, RtpCodecKind::Audio)?;
    }
    let registry = register_default_interceptors(Registry::new(), &mut media)?.with(Slot::from(14_000), KeyframeRequests { asked, reads: VecDeque::new(), writes: VecDeque::new() });
    let bind = if media_host.is_some_and(|h| h.is_loopback()) { "127.0.0.1:0" } else { "0.0.0.0:0" };
    let pc = Box::pin(
        PeerConnectionBuilder::new()
            .with_configuration(RTCConfigurationBuilder::new().build())
            .with_media_engine(media)
            .with_interceptor_registry(registry)
            .with_handler(handler)
            .with_udp_addrs(vec![bind])
            .build(),
    )
    .await?;
    Ok(Arc::new(pc))
}

/// Notes which streams a keyframe is asked for (PLI, FIR). Goes last, once
/// the others have read the feedback.
struct KeyframeRequests {
    asked: Asked,
    reads: VecDeque<TaggedPacket>,
    writes: VecDeque<TaggedPacket>,
}

impl Protocol<TaggedPacket, TaggedPacket, ()> for KeyframeRequests {
    type Rout = TaggedPacket;
    type Wout = TaggedPacket;
    type Eout = ();
    type Error = rtc::shared::error::Error;
    type Time = Instant;

    fn handle_read(&mut self, msg: TaggedPacket) -> Result<(), Self::Error> {
        if let Packet::Rtcp(packets) = &msg.message.packet {
            let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
            for packet in packets {
                if let Some(pli) = packet.as_any().downcast_ref::<PictureLossIndication>() {
                    asked.insert(pli.media_ssrc);
                } else if let Some(fir) = packet.as_any().downcast_ref::<FullIntraRequest>() {
                    asked.extend(fir.fir.iter().map(|f| f.ssrc));
                }
            }
        }
        self.reads.push_back(msg);
        Ok(())
    }

    fn poll_read(&mut self) -> Option<Self::Rout> {
        self.reads.pop_front()
    }

    fn handle_write(&mut self, msg: TaggedPacket) -> Result<(), Self::Error> {
        self.writes.push_back(msg);
        Ok(())
    }

    fn poll_write(&mut self) -> Option<Self::Wout> {
        self.writes.pop_front()
    }
}

impl Interceptor for KeyframeRequests {
    fn bind_local_stream(&mut self, _info: &StreamInfo) {}
    fn unbind_local_stream(&mut self, _info: &StreamInfo) {}
    fn bind_remote_stream(&mut self, _info: &StreamInfo) {}
    fn unbind_remote_stream(&mut self, _info: &StreamInfo) {}
}
