//! Taps on mediasoup: a paused consumer on a loopback `PlainTransport`
//! (no ICE, DTLS or SRTP) sending to a local receiver.

use std::net::{IpAddr, Ipv4Addr};

use ::mediasoup::prelude::*;

use crate::tap::TapInfo;
use crate::{Kind, MediaError};

/// A mediasoup tap. Dropping it closes the consumer and its transport.
#[derive(Debug)]
pub struct MsTap {
    consumer: Consumer,
    _transport: PlainTransport,
}

fn err(what: &str) -> impl Fn(::mediasoup::worker::RequestError) -> MediaError + '_ {
    move |e| MediaError::Engine(format!("{what}: {e}"))
}

/// Tap `track_id` of `router` to `127.0.0.1:rtp_port` (RTCP `rtp_port + 1`).
pub(crate) async fn tap(router: &Router, track_id: &str, rtp_port: u16) -> Result<MsTap, MediaError> {
    let producer_id: ProducerId = track_id.parse().map_err(|_| MediaError::NotFound(track_id.to_owned()))?;
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let listen = ListenInfo {
        protocol: Protocol::Udp,
        ip: loopback,
        announced_address: None,
        expose_internal_ip: false,
        port: None,
        port_range: None,
        flags: None,
        send_buffer_size: None,
        recv_buffer_size: None,
    };
    let mut options = PlainTransportOptions::new(listen);
    options.rtcp_mux = false;
    options.comedia = false;
    // A local receiver like ffmpeg never reports what reaches it. Estimating
    // bandwidth, mediasoup would stay at its 600 kbps first guess, and a
    // track whose top layer costs more would be recorded at a lower one.
    options.enable_bwe = false;
    let transport = router.create_plain_transport(options).await.map_err(|e| MediaError::Engine(format!("plain transport: {e}")))?;
    let remote = PlainTransportRemoteParameters { ip: Some(loopback), port: Some(rtp_port), rtcp_port: Some(rtp_port.saturating_add(1)), srtp_parameters: None };
    transport.connect(remote).await.map_err(err("connect tap"))?;
    // The receiver takes whatever the router has.
    let caps = serde_json::to_value(router.rtp_capabilities()).and_then(serde_json::from_value).map_err(|e| MediaError::Engine(format!("router capabilities: {e}")))?;
    let mut consume = ConsumerOptions::new(producer_id, caps);
    consume.paused = true;
    // The top layer of a simulcast track, whatever viewers do.
    consume.preferred_layers = Some(ConsumerLayers { spatial_layer: u8::MAX, temporal_layer: None });
    let consumer = transport.consume(consume).await.map_err(|e| MediaError::Engine(format!("consume tap: {e}")))?;
    Ok(MsTap { consumer, _transport: transport })
}

impl crate::Tap for MsTap {
    fn info(&self) -> TapInfo {
        let params = self.consumer.rtp_parameters();
        let codec = params.codecs.first();
        let (payload_type, codec_name, clock_rate, channels) = match codec {
            Some(RtpCodecParameters::Audio { mime_type, payload_type, clock_rate, channels, .. }) => (*payload_type, audio_name(*mime_type), clock_rate.get(), Some(channels.get())),
            Some(RtpCodecParameters::Video { mime_type, payload_type, clock_rate, .. }) => (*payload_type, video_name(*mime_type), clock_rate.get(), None),
            None => (0, String::new(), 0, None),
        };
        TapInfo {
            kind: if self.consumer.kind() == MediaKind::Audio { Kind::Audio } else { Kind::Video },
            payload_type,
            codec: codec_name,
            clock_rate,
            channels,
            ssrc: params.encodings.first().and_then(|e| e.ssrc),
            // The engine knows the source and sets it.
            slides: false,
        }
    }

    async fn resume(&self) -> Result<(), MediaError> {
        self.consumer.resume().await.map_err(err("resume tap"))
    }

    async fn request_key_frame(&self) -> Result<(), MediaError> {
        self.consumer.request_key_frame().await.map_err(err("keyframe"))
    }
}

fn audio_name(m: MimeTypeAudio) -> String {
    match m {
        MimeTypeAudio::Opus => "opus".into(),
        other => format!("{other:?}"),
    }
}

fn video_name(m: MimeTypeVideo) -> String {
    match m {
        MimeTypeVideo::Vp8 => "VP8".into(),
        MimeTypeVideo::Vp9 => "VP9".into(),
        MimeTypeVideo::H264 => "H264".into(),
        other => format!("{other:?}"),
    }
}

#[cfg(test)]
#[path = "tap_tests.rs"]
mod tests;
