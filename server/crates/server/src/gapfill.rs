//! Keeps a tapped RTP stream alive through gaps.
//!
//! ffmpeg's grid (`overlay`) and mixer (`amix`) wait forever on an input
//! that stops, and a muted microphone or paused camera stops its RTP. So
//! between the tap and ffmpeg, the relay rewrites the stream onto its own
//! sequence numbers, timestamps (on a clock shared by the job's streams)
//! and SSRC, and fills gaps:
//! - **audio:** an Opus silence frame every 20 ms, after 100 ms without media;
//! - **video, short gaps:** after 100 ms without a frame, a frame that
//!   repeats the last picture (`vp8_repeat`) every 40 ms. A still screen
//!   share sends a frame only when it changes, and ffmpeg's `overlay`
//!   waits for every input, so without these one slow input slowed the
//!   whole composite to its pace. Repeats change no reference, so real
//!   frames carry on after them;
//! - **video, long gaps:** a tiny black VP8 keyframe five times a second,
//!   after 3 s without media (a paused camera shows black). Once black was
//!   sent, real video resumes only at a keyframe: earlier frames reference
//!   pictures ffmpeg never decoded.
//!
//! Video frames get the relay's own picture ids, so repeats and black
//! frames sit in one unbroken sequence with the real ones.

use std::time::{Duration, Instant};

use crate::vp8_repeat::{keyframe_info, repeat_frame};

/// Video: how long without a frame before repeating the last picture.
const REPEAT_AFTER: Duration = Duration::from_millis(100);
/// Video: how often to repeat it (the composite's 25 fps).
const REPEAT_EVERY: Duration = Duration::from_millis(40);

/// A 320×180 black VP8 keyframe (134 bytes, encoded once with libvpx).
const BLACK_KEYFRAME: [u8; 134] = [
    0xf0, 0x0e, 0x00, 0x9d, 0x01, 0x2a, 0x40, 0x01, 0xb4, 0x00, 0x00, 0x47, 0x08, 0x85, 0x85, 0x88, 0x85, 0x84, 0x88, 0x02,
    0x02, 0x00, 0x06, 0x16, 0x04, 0xf7, 0x06, 0x81, 0x64, 0x9f, 0x6b, 0xdb, 0x9b, 0x27, 0x38, 0x7b, 0x27, 0x38, 0x7b, 0x27,
    0x38, 0x7b, 0x27, 0x38, 0x7b, 0x27, 0x38, 0x7b, 0x27, 0x38, 0x7b, 0x27, 0x38, 0x7b, 0x27, 0x38, 0x7b, 0x27, 0x38, 0x7b,
    0x27, 0x38, 0x7b, 0x27, 0x38, 0x7b, 0x27, 0x38, 0x7b, 0x27, 0x38, 0x7b, 0x27, 0x38, 0x7b, 0x27, 0x38, 0x7b, 0x27, 0x38,
    0x7b, 0x27, 0x38, 0x7b, 0x27, 0x38, 0x7b, 0x27, 0x38, 0x7b, 0x27, 0x38, 0x7b, 0x27, 0x38, 0x7b, 0x27, 0x38, 0x7b, 0x27,
    0x38, 0x7b, 0x27, 0x38, 0x7b, 0x27, 0x38, 0x7b, 0x27, 0x38, 0x7b, 0x27, 0x38, 0x7b, 0x27, 0x38, 0x7b, 0x27, 0x38, 0x7b,
    0x27, 0x38, 0x7b, 0x27, 0x38, 0x7b, 0x27, 0x2e, 0x00, 0xfe, 0xff, 0xab, 0x50, 0x80,
];

/// An Opus silence frame (TOC: CELT fullband 20 ms, mono).
const OPUS_SILENCE: [u8; 3] = [0xf8, 0xff, 0xfe];

/// What a stream carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Media {
    /// VP8 video.
    Vp8,
    /// Opus audio.
    Opus,
}

impl Media {
    fn gap(self) -> Duration {
        match self {
            Self::Vp8 => Duration::from_secs(3),
            Self::Opus => Duration::from_millis(100),
        }
    }

    fn every(self) -> Duration {
        match self {
            Self::Vp8 => Duration::from_millis(200),
            Self::Opus => Duration::from_millis(20),
        }
    }
}

/// One stream's filler state.
#[derive(Debug)]
pub struct GapFill {
    media: Media,
    payload_type: u8,
    clock_rate: u32,
    ssrc: u32,
    /// The job's shared time base: RTP time 0 for every stream.
    base: Instant,
    seq: u16,
    /// Real media is flowing (video: since a keyframe).
    live: bool,
    last_real: Option<Instant>,
    next_fill: Option<Instant>,
    /// Added to real RTP timestamps (set when real media (re)starts).
    offset: u32,
    /// The last VP8 picture id sent: the relay's own sequence.
    picture_id: u16,
    /// The last real frame is still arriving (no marker yet): no repeat
    /// in the middle of it.
    frame_open: bool,
    /// The sender's picture id form: none, 7-bit or 15-bit (`true`).
    /// Repeats copy it: ffmpeg checks ids only between frames that have
    /// them alike, and reads a repeat with an id after a frame without
    /// one as a lost picture.
    picture_id_form: Option<bool>,
    /// A frame repeating the last picture, for the stream's current size.
    repeat: Option<Vec<u8>>,
    /// The size and version that `repeat` was built for.
    repeat_for: Option<(u16, u16, u8)>,
    next_repeat: Option<Instant>,
    /// A screen share: a still screen keeps its last picture, never black.
    slides: bool,
}

impl GapFill {
    /// A filler for one stream of a job whose streams share `base`.
    #[must_use]
    pub fn new(media: Media, payload_type: u8, clock_rate: u32, ssrc: u32, base: Instant) -> Self {
        Self { media, payload_type, clock_rate, ssrc, base, seq: 0, live: false, last_real: None, next_fill: None, offset: 0, picture_id: 0, picture_id_form: Some(true), frame_open: false, repeat: None, repeat_for: None, next_repeat: None, slides: false }
    }

    /// Marks a screen share (see `slides`).
    #[must_use]
    pub fn slides(mut self, slides: bool) -> Self {
        self.slides = slides;
        self
    }

    /// RTP time of `now` on the shared base.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn rtp_now(&self, now: Instant) -> u32 {
        // Wrapping on purpose: RTP time is modulo 2^32.
        ((now - self.base).as_secs_f64() * f64::from(self.clock_rate)) as u64 as u32
    }

    fn header(&mut self, first: u8, marker: bool, ts: u32) -> [u8; 12] {
        self.seq = self.seq.wrapping_add(1);
        let mut h = [0u8; 12];
        h[0] = first;
        h[1] = (u8::from(marker) << 7) | self.payload_type;
        h[2..4].copy_from_slice(&self.seq.to_be_bytes());
        h[4..8].copy_from_slice(&ts.to_be_bytes());
        h[8..12].copy_from_slice(&self.ssrc.to_be_bytes());
        h
    }

    /// A real packet: what to send on (rewritten), or `None` to drop it.
    pub fn real(&mut self, packet: &[u8], now: Instant) -> Option<Vec<u8>> {
        let rtp = Rtp::parse(packet)?;
        let mut picture_id_at = None;
        if self.media == Media::Vp8 {
            let vp8 = Vp8::parse(rtp.payload)?;
            if !self.live && !vp8.keyframe_start {
                return None;
            }
            if vp8.keyframe_start {
                let info = rtp.payload.get(vp8.header_at..).and_then(keyframe_info);
                if info.is_some() && info != self.repeat_for {
                    self.repeat = info.map(|(w, h, version)| repeat_frame(w, h, version));
                    self.repeat_for = info;
                }
            }
            // Each frame (the start of its first partition) takes our next id.
            if vp8.start {
                self.picture_id = (self.picture_id + 1) & 0x7fff;
                self.picture_id_form = vp8.picture_id_at.map(|(_, long)| long);
            }
            picture_id_at = vp8.picture_id_at.map(|(at, long)| (rtp.payload_at + at, long));
            self.frame_open = !rtp.marker;
            self.next_repeat = None;
        }
        if !self.live {
            self.live = true;
            self.offset = self.rtp_now(now).wrapping_sub(rtp.timestamp);
        }
        self.last_real = Some(now);
        // Keep the padding/extension/CSRC bits: the rest of the header
        // and the payload are passed through.
        let head = self.header(packet[0], rtp.marker, rtp.timestamp.wrapping_add(self.offset));
        let mut out = Vec::with_capacity(packet.len());
        out.extend_from_slice(&head);
        out.extend_from_slice(&packet[12..]);
        let [hi, lo] = self.picture_id.to_be_bytes();
        match picture_id_at {
            Some((at, true)) => out[at..at + 2].copy_from_slice(&[0x80 | hi, lo]),
            Some((at, false)) => out[at] = lo & 0x7f,
            None => {}
        }
        Some(out)
    }

    /// Called often (every 10 ms or so): a filler packet if one is due.
    pub fn tick(&mut self, now: Instant) -> Option<Vec<u8>> {
        // A still screen stays live on repeats; anything else goes black.
        let still_screen = self.slides && self.repeat.is_some();
        if self.live && !still_screen && self.last_real.is_none_or(|t| now - t >= self.media.gap()) {
            self.live = false;
        }
        if self.live {
            return self.repeat(now);
        }
        if self.next_fill.is_some_and(|t| now < t) {
            return None;
        }
        self.next_fill = Some(now + self.media.every());
        let ts = self.rtp_now(now);
        Some(match self.media {
            Media::Opus => {
                let mut out = self.header(0x80, false, ts).to_vec();
                out.extend_from_slice(&OPUS_SILENCE);
                out
            }
            Media::Vp8 => {
                self.picture_id = (self.picture_id + 1) & 0x7fff;
                let [hi, lo] = self.picture_id.to_be_bytes();
                // Descriptor: X, S, partition 0; I; a 15-bit picture id.
                let mut out = self.header(0x80, true, ts).to_vec();
                out.extend_from_slice(&[0x90, 0x80, 0x80 | hi, lo]);
                out.extend_from_slice(&BLACK_KEYFRAME);
                out
            }
        })
    }
}

impl GapFill {
    /// Video between frames: the last picture again, if a frame is overdue.
    fn repeat(&mut self, now: Instant) -> Option<Vec<u8>> {
        let quiet = self.last_real.is_some_and(|t| now - t >= REPEAT_AFTER);
        if self.media != Media::Vp8 || self.frame_open || !quiet || self.next_repeat.is_some_and(|t| now < t) {
            return None;
        }
        let frame = self.repeat.clone()?;
        self.next_repeat = Some(now + REPEAT_EVERY);
        self.picture_id = (self.picture_id + 1) & 0x7fff;
        let [hi, lo] = self.picture_id.to_be_bytes();
        let mut out = self.header(0x80, true, self.rtp_now(now)).to_vec();
        // Descriptor: S, partition 0, and a picture id only as the sender has one.
        match self.picture_id_form {
            Some(true) => out.extend_from_slice(&[0x90, 0x80, 0x80 | hi, lo]),
            Some(false) => out.extend_from_slice(&[0x90, 0x80, lo & 0x7f]),
            None => out.push(0x10),
        }
        out.extend_from_slice(&frame);
        Some(out)
    }
}

/// The parts of an RTP packet the filler needs.
struct Rtp<'a> {
    marker: bool,
    timestamp: u32,
    payload: &'a [u8],
    /// Where the payload starts in the packet.
    payload_at: usize,
}

impl<'a> Rtp<'a> {
    fn parse(p: &'a [u8]) -> Option<Self> {
        if p.len() < 12 || p[0] >> 6 != 2 {
            return None;
        }
        let mut off = 12 + 4 * usize::from(p[0] & 0x0f);
        if p[0] & 0x10 != 0 {
            let words = u16::from_be_bytes([*p.get(off + 2)?, *p.get(off + 3)?]);
            off += 4 + 4 * usize::from(words);
        }
        let mut end = p.len();
        if p[0] & 0x20 != 0 {
            end = end.checked_sub(usize::from(*p.last()?))?;
        }
        Some(Self { marker: p[1] & 0x80 != 0, timestamp: u32::from_be_bytes([p[4], p[5], p[6], p[7]]), payload: p.get(off..end)?, payload_at: off })
    }
}

/// The parts of a VP8 payload descriptor the filler needs.
struct Vp8 {
    /// The start of a frame (its first partition).
    start: bool,
    keyframe_start: bool,
    /// Where the picture id is, and whether it is the 15-bit form.
    picture_id_at: Option<(usize, bool)>,
    /// Where the VP8 payload (after the descriptor) starts.
    header_at: usize,
}

impl Vp8 {
    fn parse(d: &[u8]) -> Option<Self> {
        let first = *d.first()?;
        let mut i = 1;
        let mut picture_id_at = None;
        if first & 0x80 != 0 {
            let ext = *d.get(1)?;
            i = 2;
            if ext & 0x80 != 0 {
                let b = *d.get(i)?;
                if b & 0x80 != 0 {
                    d.get(i + 1)?;
                    picture_id_at = Some((i, true));
                    i += 2;
                } else {
                    picture_id_at = Some((i, false));
                    i += 1;
                }
            }
            if ext & 0x40 != 0 {
                i += 1;
            }
            if ext & 0x30 != 0 {
                i += 1;
            }
        }
        // S set, partition index 0.
        let start = first & 0x10 != 0 && first.trailing_zeros() >= 3;
        // The VP8 header's P bit: 0 on a keyframe.
        let keyframe_start = start && d.get(i).is_some_and(|h| h & 0x01 == 0);
        Some(Self { start, keyframe_start, picture_id_at, header_at: i })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(seq: u16, ts: u32, marker: bool, payload: &[u8]) -> Vec<u8> {
        let mut p = vec![0x80, (u8::from(marker) << 7) | 0x60];
        p.extend_from_slice(&seq.to_be_bytes());
        p.extend_from_slice(&ts.to_be_bytes());
        p.extend_from_slice(&0xdead_beef_u32.to_be_bytes());
        p.extend_from_slice(payload);
        p
    }

    fn seq(p: &[u8]) -> u16 {
        u16::from_be_bytes([p[2], p[3]])
    }

    fn ts(p: &[u8]) -> u32 {
        u32::from_be_bytes([p[4], p[5], p[6], p[7]])
    }

    /// A VP8 payload: extended descriptor with a 15-bit picture id.
    fn vp8(picture_id: u16, keyframe: bool) -> Vec<u8> {
        let [hi, lo] = picture_id.to_be_bytes();
        vec![0x90, 0x80, 0x80 | hi, lo, u8::from(!keyframe), 0, 0]
    }

    #[test]
    fn silence_fills_a_muted_microphone_and_real_audio_takes_over() {
        let base = Instant::now();
        let mut f = GapFill::new(Media::Opus, 111, 48_000, 7, base);
        // Before any media: silence at once, then every 20 ms.
        let first = f.tick(base).unwrap();
        assert_eq!(&first[12..], &OPUS_SILENCE);
        assert!(f.tick(base + Duration::from_millis(10)).is_none());
        let second = f.tick(base + Duration::from_millis(20)).unwrap();
        assert_eq!((seq(&second), ts(&second)), (2, 960));
        // Real audio: rewritten onto our seq, ssrc and the shared clock.
        let t = base + Duration::from_millis(40);
        let out = f.real(&packet(500, 123_456, false, &[1, 2, 3]), t).unwrap();
        assert_eq!((seq(&out), ts(&out), &out[8..12], &out[12..]), (3, 1920, &7u32.to_be_bytes()[..], &[1u8, 2, 3][..]));
        let next = f.real(&packet(501, 123_456 + 960, false, &[4]), t + Duration::from_millis(20)).unwrap();
        assert_eq!((seq(&next), ts(&next)), (4, 2880));
        assert!(f.tick(t + Duration::from_millis(50)).is_none(), "live: no filler");
        // Muted: after 100 ms, silence again, on the same timeline.
        let gap = f.tick(t + Duration::from_millis(130)).unwrap();
        assert_eq!((seq(&gap), &gap[12..]), (5, &OPUS_SILENCE[..]));
        assert!(ts(&gap) > ts(&next));
    }

    #[test]
    fn a_paused_camera_shows_black_and_resumes_only_at_a_keyframe() {
        let base = Instant::now();
        let mut f = GapFill::new(Media::Vp8, 96, 90_000, 9, base);
        let black = f.tick(base).unwrap();
        assert_eq!(black[1] & 0x80, 0x80, "a whole frame: marker set");
        assert_eq!(&black[16..], &BLACK_KEYFRAME);
        // Delta frames before a keyframe are dropped.
        assert!(f.real(&packet(10, 1000, true, &vp8(40, false)), base + Duration::from_millis(50)).is_none());
        assert!(f.tick(base + Duration::from_millis(100)).is_none(), "next filler in 200 ms");
        let key = f.real(&packet(11, 4000, false, &vp8(41, true)), base + Duration::from_millis(150)).unwrap();
        assert_eq!(seq(&key), 2);
        assert!(f.real(&packet(12, 7000, true, &vp8(42, false)), base + Duration::from_millis(180)).is_some(), "live now");
        // A slow camera (2 fps) isn't black (repeats need a real keyframe's size: see repeat_tests).
        assert!(f.tick(base + Duration::from_millis(680)).is_none());
        // Paused: black after 3 s, continuing our picture ids (black 1, key 2, delta 3).
        assert!(f.tick(base + Duration::from_millis(3100)).is_none());
        let pause = f.tick(base + Duration::from_millis(3200)).unwrap();
        assert_eq!(u16::from_be_bytes([pause[14] & 0x7f, pause[15]]), 4);
        assert!(f.real(&packet(13, 9000, true, &vp8(43, false)), base + Duration::from_millis(3250)).is_none(), "back, but not at a keyframe");
    }

    #[test]
    fn parses_short_descriptors_and_rejects_garbage() {
        assert!(Vp8::parse(&[0x10, 0x00]).unwrap().keyframe_start);
        assert!(!Vp8::parse(&[0x00, 0x00]).unwrap().keyframe_start, "not a partition start");
        assert!(Rtp::parse(&[0x80, 96, 0, 1]).is_none());
        assert!(Rtp::parse(&[0x40; 20]).is_none(), "not RTP v2");
    }
}

#[cfg(test)]
#[path = "gapfill_repeat_tests.rs"]
mod repeat_tests;