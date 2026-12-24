use allez_media::StreamStats;

use super::*;

fn stream(id: &str, packets: u64, lost: u64, jitter_ms: Option<f64>) -> StreamStats {
    StreamStats { id: id.into(), packets, lost, bytes: packets * 1000, jitter_ms }
}

fn link(down: bool, rtt_ms: Option<f64>, streams: Vec<StreamStats>) -> (String, bool, LinkStats) {
    (if down { "recv" } else { "send" }.into(), down, LinkStats { rtt_ms, cut: false, streams })
}

/// Windows of 10 s, one after another.
struct Windows(Quality, u64);

impl Windows {
    fn new() -> Self {
        Self(Quality { since: 1_000, ..Quality::default() }, 1_000)
    }

    fn next(&mut self, links: Vec<(String, bool, LinkStats)>) -> Option<QualitySample> {
        self.1 += 10_000;
        self.0.close(self.1, false, links)
    }
}

#[test]
fn a_window_is_judged_by_what_was_new_in_it() {
    let mut w = Windows::new();
    let first = w.next(vec![link(false, Some(40.4), vec![stream("1", 900, 100, None)])]).unwrap();
    assert_eq!((first.from_ms, first.to_ms, first.grade), (1_000, 11_000, Grade::Poor), "a tenth lost");
    assert_eq!(first.reasons, [Reason::UploadLoss]);
    assert_eq!(first.rtt_ms, Some(40.0));
    assert_eq!(first.up, Some(Way { bitrate_bps: 720_000, loss: Some(0.1), jitter_ms: None }));
    assert_eq!(first.down, None);
    let second = w.next(vec![link(false, Some(40.0), vec![stream("1", 1_900, 100, None)])]).unwrap();
    assert_eq!((second.grade, second.up.unwrap().loss), (Grade::Excellent, Some(0.0)), "that was before");
    let third = w.next(vec![link(false, None, vec![stream("1", 2_870, 130, None), stream("2", 100, 0, None)])]).unwrap();
    assert_eq!(third.grade, Grade::Good, "30 of 1100: between 2 % and 5 %");
}

#[test]
fn each_direction_has_its_own_loss_and_the_worst_reason_comes_first() {
    let mut w = Windows::new();
    let sample = w.next(vec![link(false, Some(250.0), vec![stream("1", 1_000, 0, Some(45.0))]), link(true, Some(180.0), vec![stream("9", 1_000, 80, None)])]).unwrap();
    assert_eq!(sample.grade, Grade::Poor);
    assert_eq!(sample.reasons, [Reason::DownloadLoss, Reason::RoundTrip, Reason::UploadJitter]);
    assert_eq!((sample.up.unwrap().loss, sample.down.unwrap().loss), (Some(0.0), Some(0.08)));
}

#[test]
fn too_little_says_nothing() {
    let mut w = Windows::new();
    assert_eq!(w.next(vec![]), None, "no media");
    assert_eq!(w.next(vec![link(true, Some(900.0), vec![])]), None, "nor with a transport that carries none");
    let few = w.next(vec![link(true, None, vec![stream("1", 20, 10, None)])]).unwrap();
    assert_eq!((few.grade, few.down.unwrap().loss), (Grade::Excellent, None), "20 packets");
    assert_eq!(w.next(vec![link(true, None, vec![stream("1", 20, 10, Some(500.0))])]), None, "paused since");
    // Someone who left at once.
    assert_eq!(w.0.close(w.1 + 300, true, vec![link(true, None, vec![stream("1", 900, 500, None)])]), None);
}

#[test]
fn unreachable_is_lost_with_or_without_media() {
    let mut w = Windows::new();
    let quiet = w.0.close(11_000, true, vec![]).unwrap();
    assert_eq!((quiet.grade, quiet.reasons), (Grade::Lost, vec![Reason::Unreachable]));
    // The socket is fine; media has no way through.
    let mut cut = link(true, None, vec![stream("1", 1_000, 0, None)]);
    cut.2.cut = true;
    let sample = w.0.close(21_000, false, vec![cut]).unwrap();
    assert_eq!(sample.grade, Grade::Lost);
}

#[test]
fn a_downlink_too_small_for_the_video() {
    let mut w = Windows::new();
    let mut after = |no_video: u32, less: u32| {
        for i in 0..10 {
            w.0.tick(i < no_video, i < less);
        }
        let packets = w.1 / 10;
        w.next(vec![link(true, None, vec![stream("1", packets, 0, None)])]).unwrap()
    };
    assert_eq!(after(0, 4).grade, Grade::Excellent, "a moment on a lower layer");
    let less = after(0, 5);
    assert_eq!((less.grade, less.reasons), (Grade::Good, vec![Reason::Bandwidth]));
    assert_eq!(after(3, 0).grade, Grade::Poor, "no video at all");
    assert_eq!(after(0, 0).grade, Grade::Excellent, "each window counts its own seconds");
    for _ in 0..10 {
        w.0.tick(true, false);
    }
    let nothing = w.next(vec![link(true, None, vec![stream("1", 99_999, 0, None)])]);
    assert!(nothing.is_some());
    for _ in 0..10 {
        w.0.tick(true, false);
    }
    let nothing = w.next(vec![link(true, None, vec![stream("1", 99_999, 0, None)])]).expect("nothing arrives, and it should");
    assert_eq!((nothing.grade, nothing.down), (Grade::Poor, None));
}
