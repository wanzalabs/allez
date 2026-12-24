//! Made-up media with the shape of the real thing: VP8 frames in simulcast
//! layers and Opus packets. Nobody decodes it, so only what a server reads
//! is real: the VP8 descriptor and the keyframe header. Every packet ends
//! with the time it was sent, which is how delay is measured.

use rtc::rtp;

/// Marks the time at a packet's end.
const MARK: [u8; 4] = *b"lrtc";
/// Payload bytes per packet, as WebRTC senders keep it under the MTU.
const MAX_PAYLOAD: usize = 1100;
pub const FPS: u32 = 30;

/// One simulcast layer: like the web SDK's for 720p.
#[derive(Debug, Clone, Copy)]
pub struct Layer {
    pub rid: &'static str,
    pub width: u16,
    pub height: u16,
    pub bps: u32,
}

pub const LAYERS: [Layer; 3] = [
    Layer { rid: "r0", width: 320, height: 180, bps: 150_000 },
    Layer { rid: "r1", width: 640, height: 360, bps: 500_000 },
    Layer { rid: "r2", width: 1280, height: 720, bps: 1_500_000 },
];

fn stamped(mut payload: Vec<u8>, len: usize, now_us: u64) -> Vec<u8> {
    payload.resize(len.max(payload.len()), 0);
    payload.extend_from_slice(&MARK);
    payload.extend_from_slice(&now_us.to_be_bytes());
    payload
}

/// When this packet was sent (the sender's clock, µs), if it's ours.
pub fn sent_at(payload: &[u8]) -> Option<u64> {
    let tail = payload.len().checked_sub(12)?;
    let (mark, time) = payload[tail..].split_at(4);
    (mark == MARK).then(|| u64::from_be_bytes(time.try_into().unwrap_or_default()))
}

/// One RTP stream being sent.
#[derive(Debug)]
pub struct Stream {
    pub ssrc: u32,
    payload_type: u8,
    seq: u16,
    picture: u16,
}

impl Stream {
    pub fn new(ssrc: u32, payload_type: u8) -> Self {
        Self { ssrc, payload_type, seq: 0, picture: 0 }
    }

    fn packet(&mut self, timestamp: u32, marker: bool, payload: Vec<u8>) -> rtp::Packet {
        self.seq = self.seq.wrapping_add(1);
        rtp::Packet {
            header: rtp::header::Header { version: 2, marker, payload_type: self.payload_type, sequence_number: self.seq, timestamp, ssrc: self.ssrc, ..Default::default() },
            payload: payload.into(),
        }
    }

    /// One video frame. A keyframe is four times the size of the others.
    pub fn frame(&mut self, layer: Layer, key: bool, timestamp: u32, now_us: u64) -> Vec<rtp::Packet> {
        self.picture = (self.picture + 1) & 0x7fff;
        let mut left = (layer.bps / 8 / FPS) as usize * if key { 4 } else { 1 };
        let mut packets = Vec::new();
        while left > 0 {
            let first = packets.is_empty();
            let size = left.min(MAX_PAYLOAD);
            left -= size;
            // RFC 7741: X, S on the frame's first packet; then I and a 15-bit picture id.
            let [hi, lo] = (self.picture | 0x8000).to_be_bytes();
            let mut payload = vec![if first { 0x90 } else { 0x80 }, 0x80, hi, lo];
            if first {
                payload.push(if key { 0x50 } else { 0x51 });
                payload.extend_from_slice(&[0x2a, 0x00]);
                if key {
                    payload.extend_from_slice(&[0x9d, 0x01, 0x2a]);
                    payload.extend_from_slice(&layer.width.to_le_bytes());
                    payload.extend_from_slice(&layer.height.to_le_bytes());
                }
            }
            packets.push(self.packet(timestamp, left == 0, stamped(payload, size.saturating_sub(12), now_us)));
        }
        packets
    }

    /// 20 ms of sound at about 32 kbps.
    pub fn sound(&mut self, timestamp: u32, now_us: u64) -> rtp::Packet {
        self.packet(timestamp, false, stamped(vec![0x78], 68, now_us))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vp8;

    #[test]
    fn frames_look_like_vp8_and_say_when_they_left() {
        let mut stream = Stream::new(7, 96);
        let key = stream.frame(LAYERS[2], true, 0, 1234);
        assert_eq!(vp8::keyframe_size(&key[0].payload), Some((1280, 720)));
        assert!(key.iter().skip(1).all(|p| vp8::keyframe_size(&p.payload).is_none()));
        assert!(key.iter().all(|p| sent_at(&p.payload) == Some(1234) && p.payload.len() <= MAX_PAYLOAD));
        assert_eq!(key.iter().filter(|p| p.header.marker).count(), 1, "the last one only");
        let inter = stream.frame(LAYERS[2], false, 3000, 5);
        assert_eq!(vp8::keyframe_size(&inter[0].payload), None);
        assert_eq!(inter[0].header.sequence_number, key.last().unwrap().header.sequence_number + 1);
        assert_eq!(sent_at(b"short"), None);
        assert_eq!(sent_at(&[0; 40]), None);
    }

    #[test]
    fn a_layer_has_its_bitrate() {
        for layer in LAYERS {
            let mut stream = Stream::new(7, 96);
            let bytes: usize = (0..FPS).flat_map(|i| stream.frame(layer, false, i, 0)).map(|p| p.payload.len()).sum();
            let bps = u32::try_from(bytes * 8).unwrap();
            assert!(bps.abs_diff(layer.bps) < layer.bps / 20, "{}: {bps}", layer.rid);
        }
    }
}
