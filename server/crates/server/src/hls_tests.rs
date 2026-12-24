use super::*;
use allez_engine::egress::EgressHook;

/// An MPEG-TS packet that starts a video frame at `pts`.
fn segment(pts: u64) -> Vec<u8> {
    let mut p = vec![0xffu8; 188 * 2];
    // First a table (no PES), then the frame, after an adaptation field.
    p[..5].copy_from_slice(&[0x47, 0x40, 0x11, 0x10, 0]);
    let f = &mut p[188..];
    f[..5].copy_from_slice(&[0x47, 0x41, 0x00, 0x30, 7]);
    let b = |v: u64| u8::try_from(v & 0xff).unwrap();
    f[12..26].copy_from_slice(&[0, 0, 1, 0xe0, 0, 0, 0x80, 0x80, 5, b(0x21 | (pts >> 30 & 7) << 1), b(pts >> 22), b((pts >> 15 & 0x7f) << 1 | 1), b(pts >> 7), b((pts & 0x7f) << 1 | 1)]);
    p
}

struct Setup {
    lists: Playlists,
    dir: std::path::PathBuf,
    /// Media time 0.
    zero: u64,
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

async fn setup(audio: bool) -> Setup {
    let dir = std::env::temp_dir().join(format!("allez-hls-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let lists = Playlists::default();
    let events: Arc<EgressHook> = Arc::new(Box::new(|_| {}));
    let arrivals = Arc::new(Arrivals::default());
    arrivals.note(&events);
    let zero = arrivals.started_ms().unwrap();
    // A little earlier: Linux stamps files with a clock that runs some ms
    // behind, and these segments are written at once.
    lists.run("eg_1", audio, arrivals, zero - 50);
    Setup { lists, dir, zero }
}

impl Setup {
    /// Segments `from..to` of 2 s, and ffmpeg's playlist of them.
    fn playlist(&self, from: u64, to: u64, extra_ms: f64) -> String {
        let mut out = String::from("#EXTM3U\n#EXT-X-TARGETDURATION:2\n");
        for n in from..to {
            let pts = ((n * 2000) as f64 + 1400.0 + extra_ms) * 90.0;
            std::fs::write(self.dir.join(format!("seg_{n}.ts")), segment(pts.round() as u64)).unwrap();
            let _ = write!(out, "#EXTINF:2.000000,\nseg_{n}.ts\n");
        }
        out
    }

    fn sample(&self, at: u64, topic: &str, user: &str, n: u64) {
        let ts = self.zero + at;
        self.lists.sample("eg_1", ts, topic, user, format!("{{\"ts\":{ts},\"user_id\":\"{user}\",\"n\":{n}}}"));
    }

    fn fill(&self, playlist: &str) -> String {
        self.lists.fill("eg_1", &self.dir, playlist, self.zero)
    }
}

/// Each segment's samples, as their `n`.
fn data(filled: &str) -> Vec<Vec<u64>> {
    filled
        .lines()
        .filter_map(|l| l.strip_prefix("#EXT-X-DATERANGE:"))
        .map(|l| {
            let b64 = l.split("X-DATA=\"").nth(1).unwrap().trim_end_matches('"');
            let json: serde_json::Value = serde_json::from_slice(&base64::engine::general_purpose::STANDARD.decode(b64).unwrap()).unwrap();
            json.as_array().unwrap().iter().map(|s| s["n"].as_u64().unwrap()).collect()
        })
        .collect()
}

#[tokio::test]
async fn segments_get_their_real_time() {
    for audio in [false, true] {
        let s = setup(audio).await;
        let playlist = s.playlist(0, 2, if audio { AAC_MS } else { 0.0 });
        let filled = s.fill(&playlist);
        let times: Vec<&str> = filled.lines().filter_map(|l| l.strip_prefix("#EXT-X-PROGRAM-DATE-TIME:")).collect();
        assert_eq!(times, [iso(s.zero), iso(s.zero + 2000)], "audio {audio}");
        assert!(!filled.contains("DATERANGE"), "no data, no tag");
        assert!(filled.contains(&format!("#EXT-X-PROGRAM-DATE-TIME:{}\nseg_1.ts\n", iso(s.zero + 2000))));
    }
}

#[tokio::test]
async fn each_segment_has_its_samples_once_and_never_changes() {
    let s = setup(false).await;
    s.sample(100, "hr", "a", 1);
    s.sample(1900, "hr", "a", 2);
    s.sample(2100, "hr", "a", 3);
    s.sample(2200, "hr", "b", 4);
    s.sample(9000, "hr", "a", 5);
    let playlist = s.playlist(0, 2, 0.0);
    let first = s.fill(&playlist);
    // Each starts with every sender's newest from before, for whoever joins there.
    assert_eq!(data(&first), [vec![1, 2], vec![2, 3, 4]]);
    // One that came too late for its segment is in the next.
    s.sample(3900, "hr", "b", 6);
    assert_eq!(s.fill(&playlist), first);
    let next = s.fill(&s.playlist(1, 3, 0.0));
    assert_eq!(data(&next), [vec![2, 3, 4], vec![3, 4, 6]]);
}

#[tokio::test]
async fn a_busy_segment_is_thinned_but_keeps_everyones_newest() {
    let s = setup(false).await;
    let pad = "x".repeat(100);
    for n in 0..2000u64 {
        let (ts, user) = (s.zero + n, n % 10);
        s.lists.sample("eg_1", ts, "gps", &user.to_string(), format!("{{\"ts\":{ts},\"n\":{n},\"pad\":\"{pad}\"}}"));
    }
    let got = data(&s.fill(&s.playlist(0, 1, 0.0))).remove(0);
    assert!(got.len() >= 90 && got.len() * 130 <= SEGMENT_BYTES + 2000, "{}", got.len());
    assert!((1990..2000).all(|n| got.contains(&n)));
}

#[tokio::test]
async fn unknown_outputs_and_unreadable_segments_are_left_alone() {
    let s = setup(false).await;
    let playlist = s.playlist(0, 1, 0.0);
    assert_eq!(s.lists.fill("eg_other", &s.dir, &playlist, s.zero), playlist);
    std::fs::write(s.dir.join("seg_0.ts"), b"not a segment").unwrap();
    assert_eq!(s.fill(&playlist), playlist);
}

#[test]
fn reads_large_and_missing_times() {
    for pts in [0, 126_000, 0x1_ffff_ffff, 0x1_2345_6789] {
        assert_eq!(first_pts(&segment(pts)), Some(pts));
    }
    assert_eq!(first_pts(&[0x47; 188]), None);
    assert_eq!(iso(1_797_965_580_930), "2026-12-22T18:53:00.930Z");
}
