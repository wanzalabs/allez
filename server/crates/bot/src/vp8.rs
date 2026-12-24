//! The frame size of a VP8 keyframe, from the first RTP packet of the
//! frame (RFC 7741 payload descriptor + VP8 frame header). No decoder.

/// `Some((width, height))` if `payload` starts a VP8 keyframe.
pub fn keyframe_size(payload: &[u8]) -> Option<(u16, u16)> {
    let first = *payload.first()?;
    let (extended, start, partition) = (first & 0x80 != 0, first & 0x10 != 0, first & 0x07);
    if !start || partition != 0 {
        return None; // not the frame's first packet
    }
    let mut at = 1;
    if extended {
        let x = *payload.get(at)?;
        at += 1;
        if x & 0x80 != 0 {
            // PictureID: 7 or 15 bits (M flag).
            at += if payload.get(at)? & 0x80 != 0 { 2 } else { 1 };
        }
        if x & 0x40 != 0 {
            at += 1; // TL0PICIDX
        }
        if x & 0x30 != 0 {
            at += 1; // TID / KEYIDX
        }
    }
    let frame = payload.get(at..)?;
    // Frame tag: bit 0 clear = keyframe; then the start code and sizes.
    if frame.len() < 10 || frame[0] & 0x01 != 0 || frame[3..6] != [0x9d, 0x01, 0x2a] {
        return None;
    }
    let width = u16::from_le_bytes([frame[6], frame[7]]) & 0x3fff;
    let height = u16::from_le_bytes([frame[8], frame[9]]) & 0x3fff;
    Some((width, height))
}

#[cfg(test)]
mod tests {
    use super::keyframe_size;

    /// A keyframe header for `w`×`h` after the given descriptor.
    fn packet(descriptor: &[u8], w: u16, h: u16) -> Vec<u8> {
        let mut p = descriptor.to_vec();
        p.extend_from_slice(&[0x50, 0x2a, 0x00, 0x9d, 0x01, 0x2a]);
        p.extend_from_slice(&w.to_le_bytes());
        p.extend_from_slice(&h.to_le_bytes());
        p
    }

    #[test]
    fn reads_sizes_behind_any_descriptor() {
        assert_eq!(keyframe_size(&packet(&[0x10], 320, 180)), Some((320, 180)), "minimal descriptor");
        // X + I with a 15-bit picture id + L + T.
        assert_eq!(keyframe_size(&packet(&[0x90, 0xe0, 0x81, 0x23, 0x05, 0x40], 1280, 720)), Some((1280, 720)));
        // X + I with a 7-bit picture id.
        assert_eq!(keyframe_size(&packet(&[0x90, 0x80, 0x12], 640, 360)), Some((640, 360)));
    }

    #[test]
    fn ignores_non_keyframes_and_continuations() {
        let mut inter = packet(&[0x10], 320, 180);
        inter[1] |= 0x01; // inter frame
        assert_eq!(keyframe_size(&inter), None);
        assert_eq!(keyframe_size(&packet(&[0x00], 320, 180)), None, "not the first packet of the frame");
        assert_eq!(keyframe_size(&[0x10, 0x50]), None, "too short");
        assert_eq!(keyframe_size(&[]), None);
    }
}
