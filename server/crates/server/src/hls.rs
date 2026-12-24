//! Real times and data in HLS playlists.
//!
//! ffmpeg writes the playlist; this fills it in as it's served:
//! - **`EXT-X-PROGRAM-DATE-TIME`:** when each segment's first frame reached
//!   the server. ffmpeg's own runs about 2 s late: it stamps when it starts
//!   writing. A segment's media time comes from its first video packet, and
//!   media time 0 from the relay in front of ffmpeg (`relay`).
//! - **`EXT-X-DATERANGE`:** the room's data for that segment, for outputs
//!   that ask (`include_data`): base64 JSON in `X-DATA`.
//!
//! What a segment says is settled when it's first served and never changes:
//! players hold a playlist to that.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fmt::Write as _;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use base64::Engine as _;

use crate::relay::Arrivals;

/// Samples waiting for their segment, at most this many and this old.
const WAITING: usize = 20_000;
const WAITING_MS: u64 = 60_000;
/// Data in one segment, before base64; more is thinned out.
const SEGMENT_BYTES: usize = 32 * 1024;
/// Newest samples repeated in each segment, for viewers who just came.
const CURRENT: usize = 200;
/// An output's times are kept this long after it was last used.
const IDLE_MS: u64 = 3_600_000;
/// The MPEG-TS muxer starts at 1.4 s, and with sound the video waits for
/// the AAC encoder's first 1024 samples.
const MUX_MS: f64 = 1_400.0;
const AAC_MS: f64 = 1024.0 / 48.0;
/// PTS counts 90 kHz in 33 bits.
const PTS_WRAP_MS: f64 = 8_589_934_592.0 / 90.0;

/// One data sample, as it goes out.
#[derive(Debug, Clone)]
struct Sample {
    ts: u64,
    /// Its topic and sender.
    of: (String, String),
    json: String,
}

/// One ffmpeg of an output: a new one starts when the source changes.
#[derive(Debug)]
struct Run {
    started: u64,
    audio: bool,
    arrivals: Arc<Arrivals>,
}

/// An output's times and data.
#[derive(Debug, Default)]
struct Output {
    used: u64,
    runs: Vec<Run>,
    waiting: VecDeque<Sample>,
    current: BTreeMap<(String, String), Sample>,
    /// What each served segment says.
    settled: HashMap<String, String>,
}

/// Every HLS output's times and data, by egress id.
#[derive(Debug, Clone, Default)]
pub struct Playlists(Arc<Mutex<HashMap<String, Output>>>);

impl Playlists {
    /// An ffmpeg started writing `id`.
    pub fn run(&self, id: &str, audio: bool, arrivals: Arc<Arrivals>, now: u64) {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.retain(|_, o| o.used + IDLE_MS > now);
        let o = all.entry(id.to_owned()).or_default();
        o.used = now;
        o.runs.push(Run { started: now, audio, arrivals });
        // A playlist holds 6 segments: older runs have left it.
        if o.runs.len() > 8 {
            o.runs.remove(0);
        }
    }

    /// A sample for `id`'s viewers.
    pub fn sample(&self, id: &str, ts: u64, topic: &str, user: &str, json: String) {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(o) = all.get_mut(id) else { return };
        o.waiting.push_back(Sample { ts, of: (topic.to_owned(), user.to_owned()), json });
        while o.waiting.len() > WAITING || o.waiting.front().is_some_and(|s| s.ts + WAITING_MS < ts) {
            let Some(old) = o.waiting.pop_front() else { break };
            keep(&mut o.current, old);
        }
    }

    /// `playlist`, as ffmpeg wrote it for `id` into `dir`, filled in.
    pub fn fill(&self, id: &str, dir: &Path, playlist: &str, now: u64) -> String {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(o) = all.get_mut(id) else { return playlist.to_owned() };
        o.used = now;
        let mut out = String::with_capacity(playlist.len() * 2);
        let mut length = 0.0;
        let mut names = Vec::new();
        for line in playlist.lines() {
            if let Some(rest) = line.strip_prefix("#EXTINF:") {
                length = rest.split(',').next().and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0) * 1000.0;
            } else if !line.is_empty() && !line.starts_with('#') {
                if !o.settled.contains_key(line) {
                    if let Some(text) = o.settle(line, dir, length) {
                        o.settled.insert(line.to_owned(), text);
                    }
                }
                out.push_str(o.settled.get(line).map_or("", String::as_str));
                names.push(line);
            }
            out.push_str(line);
            out.push('\n');
        }
        o.settled.retain(|name, _| names.contains(&name.as_str()));
        out
    }
}

/// Keep `s` if it's its sender's newest.
fn keep(current: &mut BTreeMap<(String, String), Sample>, s: Sample) {
    if current.get(&s.of).is_none_or(|was| was.ts <= s.ts) {
        current.insert(s.of.clone(), s);
    }
    if current.len() > CURRENT {
        if let Some(oldest) = current.values().min_by_key(|s| s.ts).map(|s| s.of.clone()) {
            current.remove(&oldest);
        }
    }
}

impl Output {
    /// The tags of the segment `name`, `length` ms long.
    fn settle(&mut self, name: &str, dir: &Path, length: f64) -> Option<String> {
        let path = dir.join(name);
        let written = std::fs::metadata(&path).ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
        let written = u64::try_from(written.as_millis()).ok()?;
        let run = self.runs.iter().rev().find(|r| r.started <= written)?;
        let zero = run.arrivals.started_ms()?;
        let pts = first_pts(&head(&path)?)?;
        let media = pts as f64 / 90.0 - MUX_MS - if run.audio { AAC_MS } else { 0.0 };
        // A stream over 26.5 hours long: the PTS that ends about now.
        let wraps = ((written.saturating_sub(zero)) as f64 - media) / PTS_WRAP_MS;
        let start = zero.saturating_add((media + wraps.round() * PTS_WRAP_MS).max(0.0).round() as u64);
        let mut text = format!("#EXT-X-PROGRAM-DATE-TIME:{}\n", iso(start));
        if let Some(data) = self.data(start, start + length as u64) {
            let data = base64::engine::general_purpose::STANDARD.encode(data);
            let id = name.strip_suffix(".ts").unwrap_or(name);
            let _ = writeln!(text, "#EXT-X-DATERANGE:ID=\"data-{id}\",CLASS=\"allez.data\",START-DATE=\"{}\",DURATION={:.3},X-DATA=\"{data}\"", iso(start), length / 1000.0);
        }
        Some(text)
    }

    /// The samples up to `end` that no segment had yet, after each sender's
    /// newest from before `start`: a JSON array, oldest first.
    fn data(&mut self, start: u64, end: u64) -> Option<String> {
        let (mut due, later): (Vec<Sample>, Vec<Sample>) = self.waiting.drain(..).partition(|s| s.ts < end);
        self.waiting = later.into();
        due.sort_by_key(|s| s.ts);
        // Late ones, or from before anyone watched: only the newest matter.
        let from = due.partition_point(|s| s.ts + 1_000 < start);
        for s in due.drain(..from) {
            keep(&mut self.current, s);
        }
        let mut all: Vec<Sample> = self.current.values().cloned().collect();
        for s in &due {
            keep(&mut self.current, s.clone());
        }
        all.sort_by_key(|s| s.ts);
        for every in [200, 1_000, u64::MAX] {
            if all.iter().chain(&due).map(|s| s.json.len() + 1).sum::<usize>() <= SEGMENT_BYTES {
                break;
            }
            due = thin(due, every);
        }
        all.extend(due);
        let mut size = 2;
        // Newest first while they fit.
        let fits = all.iter().rev().take_while(|s| { size += s.json.len() + 1; size <= SEGMENT_BYTES }).count();
        let all = &all[all.len() - fits..];
        (!all.is_empty()).then(|| format!("[{}]", all.iter().map(|s| s.json.as_str()).collect::<Vec<_>>().join(",")))
    }
}

/// Each sender's newest sample per `every` ms, on each topic.
fn thin(samples: Vec<Sample>, every: u64) -> Vec<Sample> {
    let mut seen = std::collections::HashSet::new();
    let mut kept: Vec<Sample> = samples.into_iter().rev().filter(|s| seen.insert((s.of.clone(), s.ts / every))).collect();
    kept.reverse();
    kept
}

/// The start of a segment: its first frame's header is in there.
fn head(path: &Path) -> Option<Vec<u8>> {
    use std::io::Read as _;
    let mut out = Vec::new();
    std::fs::File::open(path).ok()?.take(188 * 64).read_to_end(&mut out).ok()?;
    Some(out)
}

/// The first video packet's presentation time in an MPEG-TS, at 90 kHz.
fn first_pts(ts: &[u8]) -> Option<u64> {
    ts.chunks_exact(188).find_map(|p| {
        // A packet that starts a payload, with one.
        if p[0] != 0x47 || p[1] & 0x40 == 0 || p[3] & 0x10 == 0 {
            return None;
        }
        let skip = if p[3] & 0x20 == 0 { 4 } else { 5 + usize::from(p[4]) };
        let pes = p.get(skip..)?;
        // Start code, a video stream, and a PTS.
        if pes.len() < 14 || pes[..3] != [0, 0, 1] || pes[3] & 0xf0 != 0xe0 || pes[7] & 0x80 == 0 {
            return None;
        }
        let b = |i: usize| u64::from(pes[i]);
        Some((b(9) >> 1 & 7) << 30 | b(10) << 22 | (b(11) >> 1) << 15 | b(12) << 7 | b(13) >> 1)
    })
}

/// `2026-12-22T18:53:00.930Z`.
fn iso(ms: u64) -> String {
    let secs = ms / 1000 % 86_400;
    format!("{}T{:02}:{:02}:{:02}.{:03}Z", crate::usage_log::utc_date(ms), secs / 3600, secs / 60 % 60, secs % 60, ms % 1000)
}

#[cfg(test)]
#[path = "hls_tests.rs"]
mod tests;
