//! Taps: one track's RTP sent to a local process (egress).

use std::fmt::Debug;
use std::future::Future;
use std::fmt::Write as _;

use crate::{Kind, MediaError};

/// What a tap sends, enough to describe it to a receiver (`sdp`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TapInfo {
    /// Audio or video.
    pub kind: Kind,
    /// RTP payload type.
    pub payload_type: u8,
    /// Codec name as in SDP (`VP8`, `opus`).
    pub codec: String,
    /// RTP clock rate.
    pub clock_rate: u32,
    /// Audio channels.
    pub channels: Option<u8>,
    /// The stream's SSRC.
    pub ssrc: Option<u32>,
    /// A screen share: marked `a=content:slides` (RFC 4796), so a gap
    /// filler keeps showing a still screen instead of blacking it out.
    pub slides: bool,
}

impl TapInfo {
    /// An SDP for a receiver listening on `127.0.0.1:port` (RTCP on
    /// `port + 1`), e.g. `ffmpeg -protocol_whitelist file,udp,rtp -i tap.sdp`.
    #[must_use]
    pub fn sdp(&self, port: u16) -> String {
        sdp_session(&[(self, port)])
    }

    /// This stream's `m=` section, for a receiver on `127.0.0.1:port`.
    #[must_use]
    pub fn sdp_media(&self, port: u16) -> String {
        let media = match self.kind {
            Kind::Audio => "audio",
            Kind::Video => "video",
        };
        let mut sdp = String::new();
        let _ = write!(sdp, "m={media} {port} RTP/AVP {}\r\n", self.payload_type);
        let _ = write!(sdp, "a=rtpmap:{} {}/{}", self.payload_type, self.codec, self.clock_rate);
        if let Some(channels) = self.channels {
            let _ = write!(sdp, "/{channels}");
        }
        sdp.push_str("\r\na=recvonly\r\n");
        if self.slides {
            sdp.push_str("a=content:slides\r\n");
        }
        sdp
    }
}

/// One SDP for several taps, each on its own port (e.g. a camera and a
/// microphone into one ffmpeg).
#[must_use]
pub fn sdp_session(streams: &[(&TapInfo, u16)]) -> String {
    let mut sdp = String::from("v=0\r\no=- 0 0 IN IP4 127.0.0.1\r\ns=allez tap\r\nc=IN IP4 127.0.0.1\r\nt=0 0\r\n");
    for (info, port) in streams {
        sdp.push_str(&info.sdp_media(*port));
    }
    sdp
}

/// One track's RTP out of the room to `127.0.0.1` (created by
/// `RoomMedia::tap`). Starts paused. Dropping it stops it.
pub trait Tap: Send + Sync + Debug + 'static {
    /// What it sends.
    fn info(&self) -> TapInfo;

    /// Start sending (after the receiver is listening).
    fn resume(&self) -> impl Future<Output = Result<(), MediaError>> + Send;

    /// Ask the publisher for a keyframe (video), so the receiver can start
    /// decoding.
    fn request_key_frame(&self) -> impl Future<Output = Result<(), MediaError>> + Send;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sdp_for_ffmpeg() {
        let video = TapInfo { kind: Kind::Video, payload_type: 101, codec: "VP8".into(), clock_rate: 90000, channels: None, ssrc: Some(7), slides: false };
        assert_eq!(video.sdp(50000), "v=0\r\no=- 0 0 IN IP4 127.0.0.1\r\ns=allez tap\r\nc=IN IP4 127.0.0.1\r\nt=0 0\r\nm=video 50000 RTP/AVP 101\r\na=rtpmap:101 VP8/90000\r\na=recvonly\r\n");
        let audio = TapInfo { kind: Kind::Audio, payload_type: 100, codec: "opus".into(), clock_rate: 48000, channels: Some(2), ssrc: None, slides: false };
        assert!(audio.sdp(50002).contains("m=audio 50002 RTP/AVP 100\r\na=rtpmap:100 opus/48000/2\r\n"));
        let screen = TapInfo { slides: true, ..video.clone() };
        assert!(screen.sdp(50004).ends_with("a=recvonly\r\na=content:slides\r\n"));
    }
}
