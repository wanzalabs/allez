//! Egress port: the engine decides what goes out of a room and
//! when; a runner (ffmpeg in the server) turns tapped RTP into outputs.

use std::fmt::Debug;
use std::sync::atomic::{AtomicU32, Ordering};

/// What a running process reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProcessEvent {
    /// A file output got its first media: the server time (Unix ms) of
    /// the file's media time 0.
    Started {
        /// Server time of media time 0.
        at_ms: u64,
    },
    /// The process exited by itself (a crash, a refused push): its exit
    /// code and last words. Never sent after its handle was dropped.
    Exited {
        /// Exit code, if any.
        code: Option<i32>,
        /// The last log line.
        detail: String,
    },
    /// A file output is final, however it ended (stopped, dropped,
    /// crashed): sent exactly once, even after the handle was dropped.
    /// `None` when no media was recorded.
    Saved(Option<SavedFile>),
}

/// A finished file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SavedFile {
    /// Its size.
    pub bytes: u64,
    /// Its length.
    pub duration_ms: u64,
}

/// Receives a process's events, from any thread.
pub type EgressHook = Box<dyn Fn(ProcessEvent) + Send + Sync>;

/// A running output. Dropping it stops the process at once (a source
/// change or crash: the next process continues the output).
pub trait EgressProcess: Send + Sync + Debug {
    /// End the output for good: let the process finish its files (e.g.
    /// close the HLS playlist so players know it ended).
    fn finish(self: Box<Self>) {}
}

/// Where an output goes.
#[derive(Clone, PartialEq, Eq)]
pub enum EgressTarget {
    /// Live HLS files, served by the server.
    Hls,
    /// Pushed to an RTMP or RTMPS ingest URL (a streaming platform, a CDN).
    Rtmp(String),
    /// One track, codecs kept, into a file of this name (`.webm`) in the
    /// egress's directory.
    File(String),
    /// The SDP's videos drawn at `tiles` (in order, later on top) and its
    /// microphones mixed, on a `width`×`height` canvas, into this part
    /// (`.mkv`) in the egress's directory.
    Composite {
        /// The part's file name.
        name: String,
        /// Canvas width.
        width: u16,
        /// Canvas height.
        height: u16,
        /// Where each video of the SDP goes, in its order.
        tiles: Vec<crate::layout::Tile>,
        /// Live: MPEG-TS to this local UDP port (a `Push` reads it) instead
        /// of the part file; `name` then only names the logs.
        live: Option<u16>,
    },
    /// The long-lived second stage of a composed restream: MPEG-TS from
    /// the local UDP `port` (the composite, restarted on every layout or
    /// membership change) re-encoded and pushed to `url`, so the RTMP
    /// connection outlives those restarts.
    Push {
        /// The local UDP port the composite sends to.
        port: u16,
        /// The ingest URL (carries the stream key: never in logs).
        url: String,
    },
}

/// The URL carries the stream key: never in logs.
impl Debug for EgressTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Hls => f.write_str("Hls"),
            Self::Rtmp(url) => write!(f, "Rtmp({})", redact(url)),
            Self::File(name) => write!(f, "File({name})"),
            Self::Composite { name, width, height, tiles, live } => write!(f, "Composite({name}, {width}x{height}, {} tiles, live {live:?})", tiles.len()),
            Self::Push { port, url } => write!(f, "Push({port} -> {})", redact(url)),
        }
    }
}

/// An RTMP URL without its stream key (the last path segment).
#[must_use]
pub fn redact(url: &str) -> String {
    match url.rsplit_once('/') {
        Some((base, _)) => format!("{base}/<key>"),
        None => "<url>".into(),
    }
}

/// What to run: the tapped streams (as one SDP) into one output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EgressJob {
    /// The egress.
    pub egress_id: String,
    /// Its room's project: its files are that project's.
    pub project: String,
    /// Its room.
    pub room_id: String,
    /// The RTP streams to read, on loopback ports.
    pub sdp: String,
    /// Where it goes.
    pub target: EgressTarget,
    /// A video stream is in the SDP.
    pub video: bool,
    /// An audio stream is in the SDP.
    pub audio: bool,
    /// 0 for the first start; counts restarts (source changes, crashes),
    /// so a runner can continue an output instead of starting over.
    pub restart: u32,
}

/// A recording's own files, written in order off the room's task.
pub trait EgressStore: Send + Sync + Debug {
    /// Append one line to `data.jsonl`; `false` if it was dropped (the
    /// writer is behind).
    fn data(&self, line: String) -> bool;
    /// Replace `recording.json` (the manifest).
    fn manifest(&self, json: String);
}

/// Runs egress processes.
pub trait EgressRunner: Send + Sync + Debug + 'static {
    /// Start `job`. The process must listen on the SDP's ports before this
    /// returns or soon after; the engine starts the streams about a second
    /// later and asks for keyframes.
    fn start(&self, job: &EgressJob, events: EgressHook) -> Result<Box<dyn EgressProcess>, String>;

    /// A data sample for the viewers of `egress_id`'s HLS, taken at `ts`
    /// (server time), as JSON.
    fn hls_sample(&self, egress_id: &str, ts: u64, topic: &str, user_id: &str, json: String) {
        let _ = (egress_id, ts, topic, user_id, json);
    }

    /// Where viewers play `egress_id`'s HLS (e.g. `/hls/<id>/index.m3u8`).
    fn playback_url(&self, egress_id: &str) -> Option<String>;

    /// Whether `project`'s recordings have somewhere to go; if not, why,
    /// for whoever asked. Asked before one starts, so that nothing is
    /// recorded that couldn't be kept.
    fn may_record(&self, project: &str) -> Result<(), String> {
        let _ = project;
        Ok(())
    }

    /// The store for a recording's manifest and data timeline.
    fn store(&self, egress_id: &str) -> Result<Box<dyn EgressStore>, String> {
        Err(format!("no file storage for {egress_id}"))
    }

    /// Join a composite's `parts` (in order) into `name`, then report it
    /// `Saved` through `events` (with `duration_ms`); `Saved(None)` if the
    /// parts couldn't be joined.
    fn join(&self, egress_id: &str, parts: Vec<String>, name: String, duration_ms: u64, events: EgressHook) {
        let _ = (egress_id, parts, name, duration_ms);
        events(ProcessEvent::Saved(None));
    }

    /// Where a recorded file is downloaded.
    fn file_url(&self, room_id: &str, egress_id: &str, name: &str) -> String {
        format!("/v0/rooms/{room_id}/egress/{egress_id}/files/{name}")
    }
}

const FIRST_PORT: u32 = 50_000;
const PORTS: u32 = 10_000;
static NEXT: AtomicU32 = AtomicU32::new(0);

/// Four consecutive loopback ports for one output: video RTP and RTCP,
/// audio RTP and RTCP. Cycles through 50000–59999.
pub(crate) fn next_ports() -> u16 {
    let n = NEXT.fetch_add(4, Ordering::Relaxed) % PORTS;
    u16::try_from(FIRST_PORT + n).unwrap_or(50_000)
}
