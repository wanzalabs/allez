//! A VP8 frame that repeats the previous picture (docs/22 part 5).
//!
//! ffmpeg's `overlay` waits for a new frame from every input, so one slow
//! input (a still screen share sends a frame only when it changes) slows
//! the whole composite to its pace. The relay fills short gaps with this:
//! an inter frame in which every macroblock is skipped, predicted from
//! the last frame with a zero motion vector, so it decodes to exactly the
//! picture before. It neither refreshes nor changes any reference or
//! probability, so the sender's next real frame decodes as if it never
//! happened, and no keyframe is needed after it.
//!
//! Built from RFC 6386: the bool encoder (§7.3), the frame header
//! (§19.2), the macroblock header (§19.3) and its tables.

/// Token probability update flags (RFC 6386 §13.4), all coded as "no update".
const COEFF_UPDATE_PROBS: [u8; 1056] = [
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 176, 246, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    223, 241, 252, 255, 255, 255, 255, 255, 255, 255, 255, 249, 253, 253, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 244, 252, 255, 255, 255, 255, 255, 255, 255, 255, 234, 254, 254, 255, 255, 255, 255, 255, 255, 255, 255,
    253, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 246, 254, 255, 255, 255, 255, 255, 255, 255, 255,
    239, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255, 254, 255, 254, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 248, 254, 255, 255, 255, 255, 255, 255, 255, 255, 251, 255, 254, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255,
    251, 254, 254, 255, 255, 255, 255, 255, 255, 255, 255, 254, 255, 254, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 254, 253, 255, 254, 255, 255, 255, 255, 255, 255, 250, 255, 254, 255, 254, 255, 255, 255, 255, 255, 255,
    254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    217, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 225, 252, 241, 253, 255, 255, 254, 255, 255, 255, 255,
    234, 250, 241, 250, 253, 255, 253, 254, 255, 255, 255, 255, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    223, 254, 254, 255, 255, 255, 255, 255, 255, 255, 255, 238, 253, 254, 254, 255, 255, 255, 255, 255, 255, 255,
    255, 248, 254, 255, 255, 255, 255, 255, 255, 255, 255, 249, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 253, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    247, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255, 252, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 254, 254, 255, 255, 255, 255, 255, 255, 255, 255,
    253, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 254, 253, 255, 255, 255, 255, 255, 255, 255, 255, 250, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    186, 251, 250, 255, 255, 255, 255, 255, 255, 255, 255, 234, 251, 244, 254, 255, 255, 255, 255, 255, 255, 255,
    251, 251, 243, 253, 254, 255, 254, 255, 255, 255, 255, 255, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255,
    236, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255, 251, 253, 253, 254, 254, 255, 255, 255, 255, 255, 255,
    255, 254, 254, 255, 255, 255, 255, 255, 255, 255, 255, 254, 254, 254, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    254, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    248, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 250, 254, 252, 254, 255, 255, 255, 255, 255, 255, 255,
    248, 254, 249, 253, 255, 255, 255, 255, 255, 255, 255, 255, 253, 253, 255, 255, 255, 255, 255, 255, 255, 255,
    246, 253, 253, 255, 255, 255, 255, 255, 255, 255, 255, 252, 254, 251, 254, 254, 255, 255, 255, 255, 255, 255,
    255, 254, 252, 255, 255, 255, 255, 255, 255, 255, 255, 248, 254, 253, 255, 255, 255, 255, 255, 255, 255, 255,
    253, 255, 254, 254, 255, 255, 255, 255, 255, 255, 255, 255, 251, 254, 255, 255, 255, 255, 255, 255, 255, 255,
    245, 251, 254, 255, 255, 255, 255, 255, 255, 255, 255, 253, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 251, 253, 255, 255, 255, 255, 255, 255, 255, 255, 252, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 252, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    249, 255, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 254, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 253, 255, 255, 255, 255, 255, 255, 255, 255, 250, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
];

/// Motion vector probability update flags (RFC 6386 §17.2).
const MV_UPDATE_PROBS: [[u8; 19]; 2] = [
    [237, 246, 253, 253, 254, 254, 254, 254, 254, 254, 254, 254, 254, 254, 250, 250, 252, 254, 254],
    [231, 243, 245, 253, 254, 254, 254, 254, 254, 254, 254, 254, 254, 254, 251, 251, 254, 254, 254],
];

/// The first column of `vp8_mode_contexts` (RFC 6386 §18.3): the
/// probability of ZEROMV, by how many neighbours (weighted 2, 2, 1) also
/// used a zero vector.
const ZERO_MV_PROBS: [u8; 6] = [7, 14, 135, 60, 159, 234];

/// The boolean entropy encoder (RFC 6386 §7.3).
struct BoolEncoder {
    out: Vec<u8>,
    range: u32,
    bottom: u32,
    bit_count: i32,
}

impl BoolEncoder {
    fn new() -> Self {
        Self { out: Vec::new(), range: 255, bottom: 0, bit_count: 24 }
    }

    fn carry(&mut self) {
        for byte in self.out.iter_mut().rev() {
            if *byte == 255 {
                *byte = 0;
            } else {
                *byte += 1;
                return;
            }
        }
    }

    /// Write `value`, whose probability of being false is `prob`/256.
    fn bool(&mut self, prob: u8, value: bool) {
        let split = 1 + (((self.range - 1) * u32::from(prob)) >> 8);
        if value {
            self.bottom = self.bottom.wrapping_add(split);
            self.range -= split;
        } else {
            self.range = split;
        }
        while self.range < 128 {
            self.range <<= 1;
            if self.bottom & (1 << 31) != 0 {
                self.carry();
            }
            self.bottom <<= 1;
            self.bit_count -= 1;
            if self.bit_count == 0 {
                self.out.push((self.bottom >> 24) as u8);
                self.bottom &= (1 << 24) - 1;
                self.bit_count = 8;
            }
        }
    }

    /// An unsigned `bits`-bit literal, most significant bit first.
    fn literal(&mut self, value: u32, bits: u32) {
        for i in (0..bits).rev() {
            self.bool(128, value >> i & 1 == 1);
        }
    }

    /// Pad out the partition, as libvpx does (32 zeros at even odds).
    fn finish(mut self) -> Vec<u8> {
        for _ in 0..32 {
            self.bool(128, false);
        }
        self.out
    }
}

/// A frame that shows the previous picture again, for a stream of
/// `width`×`height` at bitstream `version` (both from its last keyframe).
#[must_use]
pub fn repeat_frame(width: u16, height: u16, version: u8) -> Vec<u8> {
    let (cols, rows) = (u32::from(width).div_ceil(16), u32::from(height).div_ceil(16));
    let mut e = BoolEncoder::new();
    // Segmentation on, nothing updated: keeps the sender's segment map
    // for its next frame (a decoder copies it forward only while on).
    e.literal(1, 1);
    e.literal(0, 2);
    // No loop filter, so the picture is untouched.
    e.literal(0, 1); // filter type
    e.literal(0, 6); // level
    e.literal(0, 3); // sharpness
    e.literal(0, 1); // no loop filter deltas
    e.literal(0, 2); // one token partition
    e.literal(0, 7); // quantizer (no coefficients to dequantize)
    e.literal(0, 5); // no quantizer deltas
    // References and probabilities all left as they are.
    e.literal(0, 1); // refresh golden
    e.literal(0, 1); // refresh altref
    e.literal(0, 2); // copy to golden
    e.literal(0, 2); // copy to altref
    e.literal(0, 2); // sign biases
    e.literal(0, 1); // refresh entropy probabilities
    e.literal(0, 1); // refresh last
    for &prob in &COEFF_UPDATE_PROBS {
        e.bool(prob, false);
    }
    e.literal(1, 1); // macroblocks may skip their coefficients
    e.literal(1, 8); // prob_skip_false: skipping is cheap
    e.literal(1, 8); // prob_intra: inter is cheap
    e.literal(255, 8); // prob_last: the last frame is cheap
    e.literal(128, 8); // prob_gf
    e.literal(0, 1); // intra 16×16 probabilities unchanged
    e.literal(0, 1); // intra chroma probabilities unchanged
    for component in &MV_UPDATE_PROBS {
        for &prob in component {
            e.bool(prob, false);
        }
    }
    for row in 0..rows {
        for col in 0..cols {
            e.bool(1, true); // skipped: no coefficients
            e.bool(1, true); // inter
            e.bool(255, false); // from the last frame
            // ZEROMV. Neighbours outside the frame count as intra.
            let zero_neighbours = 2 * usize::from(row > 0) + 2 * usize::from(col > 0) + usize::from(row > 0 && col > 0);
            e.bool(ZERO_MV_PROBS[zero_neighbours], false);
        }
    }
    let first = e.finish();
    // The token partition: nothing in it.
    let tokens = BoolEncoder::new().finish();
    let size = u32::try_from(first.len()).unwrap_or(0) & 0x7_ffff;
    // Frame tag: inter frame (bit 0 set), version, shown, first partition size.
    let tag = 1 | (u32::from(version & 7) << 1) | (1 << 4) | (size << 5);
    let mut frame = tag.to_le_bytes()[..3].to_vec();
    frame.extend_from_slice(&first);
    frame.extend_from_slice(&tokens);
    frame
}

/// A keyframe's size and bitstream version, read from its first bytes.
#[must_use]
pub fn keyframe_info(frame: &[u8]) -> Option<(u16, u16, u8)> {
    if frame.len() < 10 || frame[0] & 1 != 0 || frame[3..6] != [0x9d, 0x01, 0x2a] {
        return None;
    }
    let width = u16::from_le_bytes([frame[6], frame[7]]) & 0x3fff;
    let height = u16::from_le_bytes([frame[8], frame[9]]) & 0x3fff;
    Some((width, height, (frame[0] >> 1) & 7))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    /// IVF frames (RFC-less container: a 32-byte header, then size, pts, data).
    fn ivf_frames(data: &[u8]) -> Vec<Vec<u8>> {
        let mut frames = Vec::new();
        let mut at = 32;
        while at + 12 <= data.len() {
            let size = u32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as usize;
            frames.push(data[at + 12..at + 12 + size].to_vec());
            at += 12 + size;
        }
        frames
    }

    fn ivf(header: &[u8], frames: &[Vec<u8>]) -> Vec<u8> {
        let mut out = header[..32].to_vec();
        out[24..28].copy_from_slice(&u32::try_from(frames.len()).unwrap().to_le_bytes());
        for (pts, f) in frames.iter().enumerate() {
            out.extend_from_slice(&u32::try_from(f.len()).unwrap().to_le_bytes());
            out.extend_from_slice(&(pts as u64).to_le_bytes());
            out.extend_from_slice(f);
        }
        out
    }

    /// Each decoded frame's MD5, as ffmpeg's VP8 decoder sees the file.
    fn decoded(path: &std::path::Path) -> Vec<String> {
        let out = Command::new("ffmpeg").args(["-v", "error", "-i"]).arg(path).args(["-f", "framemd5", "-"]).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert!(out.stderr.is_empty(), "decoder complained: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap().lines().filter(|l| !l.starts_with('#')).map(|l| l.rsplit(',').next().unwrap().trim().to_owned()).collect()
    }

    /// Real libvpx output (moving, so every frame differs) with repeats
    /// spliced in: each repeat shows the frame before it exactly, and
    /// the real frames after it decode exactly as without the repeats.
    #[test]
    fn repeats_the_previous_picture_and_leaves_the_stream_intact() {
        let dir = std::env::temp_dir().join(format!("vp8-repeat-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Odd sizes on purpose: partial macroblocks at the edges.
        for (w, h) in [(320, 180), (360, 202)] {
            let src = dir.join(format!("src-{w}.ivf"));
            let made = Command::new("ffmpeg")
                .args(["-v", "error", "-f", "lavfi", "-i", &format!("testsrc2=s={w}x{h}:r=25:d=2"), "-c:v", "libvpx", "-deadline", "realtime", "-cpu-used", "8", "-b:v", "500k", "-auto-alt-ref", "0", "-g", "100", "-y"])
                .arg(&src)
                .status()
                .unwrap();
            assert!(made.success());
            let data = std::fs::read(&src).unwrap();
            let frames = ivf_frames(&data);
            let (fw, fh, version) = keyframe_info(&frames[0]).unwrap();
            assert_eq!((fw, fh), (w, h));
            let repeat = repeat_frame(fw, fh, version);
            // After frames 0, 10 and 30: three repeats each.
            let mut spliced = Vec::new();
            for (i, f) in frames.iter().enumerate() {
                spliced.push(f.clone());
                if [0, 10, 30].contains(&i) {
                    spliced.extend(std::iter::repeat_n(repeat.clone(), 3));
                }
            }
            let out = dir.join(format!("spliced-{w}.ivf"));
            std::fs::write(&out, ivf(&data, &spliced)).unwrap();
            let original = decoded(&src);
            let with_repeats = decoded(&out);
            assert_eq!(with_repeats.len(), original.len() + 9);
            let mut expected = Vec::new();
            for (i, md5) in original.iter().enumerate() {
                expected.push(md5.clone());
                if [0, 10, 30].contains(&i) {
                    expected.extend(std::iter::repeat_n(md5.clone(), 3));
                }
            }
            assert_eq!(with_repeats, expected, "{w}×{h}");
            // Small: a few hundred bytes even at 720p.
            assert!(repeat_frame(1280, 720, 0).len() < 600, "{}", repeat_frame(1280, 720, 0).len());
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}
