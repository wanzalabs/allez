//! The gap filler's repeats: a slow video input keeps
//! the composite at full rate by repeating its last picture.

use std::time::{Duration, Instant};

use super::*;
use crate::vp8_repeat::repeat_frame;

/// An RTP packet carrying `payload`.
fn packet(seq: u16, ts: u32, marker: bool, payload: &[u8]) -> Vec<u8> {
    let mut p = vec![0x80, (u8::from(marker) << 7) | 0x60];
    p.extend_from_slice(&seq.to_be_bytes());
    p.extend_from_slice(&ts.to_be_bytes());
    p.extend_from_slice(&0xdead_beef_u32.to_be_bytes());
    p.extend_from_slice(payload);
    p
}

/// A whole VP8 frame in one packet: descriptor with a 15-bit picture id,
/// then a keyframe header for 640×360 (version 0) or a delta frame tag.
fn frame(picture_id: u16, keyframe: bool) -> Vec<u8> {
    let [hi, lo] = picture_id.to_be_bytes();
    let mut d = vec![0x90, 0x80, 0x80 | hi, lo];
    if keyframe {
        d.extend_from_slice(&[0x10, 0x02, 0x00, 0x9d, 0x01, 0x2a, 0x80, 0x02, 0x68, 0x01]);
    } else {
        d.extend_from_slice(&[0x11, 0x02, 0x00]);
    }
    d
}

fn picture_id(p: &[u8]) -> u16 {
    u16::from_be_bytes([p[14] & 0x7f, p[15]])
}

#[test]
fn a_slow_input_is_repeated_at_25_fps_and_real_frames_carry_on() {
    let base = Instant::now();
    let mut f = GapFill::new(Media::Vp8, 96, 90_000, 9, base);
    let ms = |n: u64| base + Duration::from_millis(n);
    // A keyframe, then a delta frame: our picture ids 1 and 2, whatever the sender's.
    let key = f.real(&packet(1, 0, true, &frame(700, true)), ms(0)).unwrap();
    assert_eq!(picture_id(&key), 1);
    let delta = f.real(&packet(2, 3000, true, &frame(701, false)), ms(30)).unwrap();
    assert_eq!(picture_id(&delta), 2);
    // Within 100 ms of a frame: nothing (a 10 fps camera isn't slow).
    assert!(f.tick(ms(120)).is_none());
    // After 100 ms: the last picture again, every 40 ms, ids continuing.
    let r1 = f.tick(ms(130)).unwrap();
    assert_eq!(&r1[16..], &repeat_frame(640, 360, 0)[..], "built for the keyframe's size");
    assert_eq!((picture_id(&r1), r1[1] & 0x80), (3, 0x80), "a whole frame: marker set");
    assert!(f.tick(ms(150)).is_none());
    let r2 = f.tick(ms(170)).unwrap();
    assert_eq!(picture_id(&r2), 4);
    // The sender's next frame (a delta: no keyframe needed) carries on.
    let back = f.real(&packet(3, 12_000, true, &frame(702, false)), ms(180)).unwrap();
    assert_eq!(picture_id(&back), 5);
    assert!(f.tick(ms(200)).is_none(), "fresh again");
    // Long quiet (paused): repeats until 3 s, then black, then a keyframe is needed.
    assert!(f.tick(ms(2_000)).is_some());
    let black = f.tick(ms(3_200)).unwrap();
    assert_ne!(&black[16..], &repeat_frame(640, 360, 0)[..], "black now");
    assert!(f.real(&packet(4, 99_000, true, &frame(703, false)), ms(3_300)).is_none());
}

#[test]
fn no_repeat_in_the_middle_of_a_frame_or_before_a_keyframe_size() {
    let base = Instant::now();
    let ms = |n: u64| base + Duration::from_millis(n);
    let mut f = GapFill::new(Media::Vp8, 96, 90_000, 9, base);
    // A keyframe whose last packet hasn't come: no repeat yet.
    f.real(&packet(1, 0, false, &frame(1, true)), ms(0)).unwrap();
    assert!(f.tick(ms(200)).is_none(), "frame still open");
    // Its last packet (a continuation: not a new frame, same id).
    let mut rest = vec![0x80, 0x80, 0x80, 0x01];
    rest.extend_from_slice(&[0xaa; 8]);
    let last = f.real(&packet(2, 0, true, &rest), ms(210)).unwrap();
    assert_eq!(picture_id(&last), 1, "the same frame keeps its id");
    assert!(f.tick(ms(320)).is_some());
    // Audio never repeats.
    let mut a = GapFill::new(Media::Opus, 111, 48_000, 7, base);
    a.real(&packet(1, 0, false, &[1]), ms(0)).unwrap();
    assert!(a.tick(ms(60)).is_none());
}

#[test]
fn repeats_carry_a_picture_id_only_as_the_sender_does() {
    let base = Instant::now();
    let ms = |n: u64| base + Duration::from_millis(n);
    let mut f = GapFill::new(Media::Vp8, 96, 90_000, 9, base);
    // A sender without picture ids (descriptor: S only), as some simulcast streams arrive.
    let mut key = vec![0x10];
    key.extend_from_slice(&[0x10, 0x02, 0x00, 0x9d, 0x01, 0x2a, 0x80, 0x02, 0x68, 0x01]);
    let out = f.real(&packet(1, 0, true, &key), ms(0)).unwrap();
    assert_eq!(&out[12..], &key[..], "passed through untouched");
    let r = f.tick(ms(120)).unwrap();
    assert_eq!(r[12], 0x10, "no extension, no id");
    assert_eq!(&r[13..], &repeat_frame(640, 360, 0)[..]);
    // A 7-bit sender gets 7-bit ids.
    let mut g = GapFill::new(Media::Vp8, 96, 90_000, 9, base);
    let mut short = vec![0x90, 0x80, 0x05];
    short.extend_from_slice(&key[1..]);
    let out = g.real(&packet(1, 0, true, &short), ms(0)).unwrap();
    assert_eq!(out[14], 1, "our id");
    let r = g.tick(ms(120)).unwrap();
    assert_eq!(&r[12..15], &[0x90, 0x80, 2]);
}

#[test]
fn a_still_screen_is_repeated_for_as_long_as_it_stays_still() {
    let base = Instant::now();
    let ms = |n: u64| base + Duration::from_millis(n);
    let mut f = GapFill::new(Media::Vp8, 96, 90_000, 9, base).slides(true);
    f.real(&packet(1, 0, true, &frame(1, true)), ms(0)).unwrap();
    // A minute without a new frame: still the last picture, never black.
    let late = f.tick(ms(60_000)).unwrap();
    assert_eq!(&late[16..], &repeat_frame(640, 360, 0)[..]);
    // And the next real frame (a delta) carries on.
    assert!(f.real(&packet(2, 9_000, true, &frame(2, false)), ms(60_010)).is_some());
}
