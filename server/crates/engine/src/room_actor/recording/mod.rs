//! Per-track recordings: each audio and video track of the
//! room (or the ones asked for) into its own file, codecs kept, plus the
//! data timeline (`data.jsonl`). A track that leaves ends its file; one
//! that arrives (a republish too) starts a new one. Files are final only
//! when the runner says so, so a stopped recording is `stopping` until
//! every file is saved.

mod view;

use std::collections::HashMap;
use std::time::Duration;

use allez_domain as dom;
use allez_media::{sdp_session, Kind, MediaError, RoomMedia, Tap};
use allez_protocol as wire;
use tokio::sync::mpsc;

use super::egress::{hook, live, EgressEvent, MAX_CRASHES};
use super::{RoomActor, RoomCommand};
use crate::egress::{next_ports, EgressJob, EgressProcess, EgressStore, EgressTarget, ProcessEvent, SavedFile};
use crate::error::EngineError;
use crate::wire as w;

/// A keyframe this often on recorded video, so the file can be seeked and
/// recovers from a loss (the publisher otherwise sends one only on request).
const KEYFRAME_EVERY: Duration = Duration::from_secs(5);

/// How long taps keep sending while stopped files finish.
pub(in crate::room_actor) const FINISH_TAPS: Duration = Duration::from_secs(6);

/// How long an ended room waits for its files to be saved.
const END_WAIT: Duration = Duration::from_secs(30);

/// Aborts its task when dropped.
#[derive(Debug)]
pub(in crate::room_actor) struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileState {
    Recording,
    Saved(SavedFile),
    /// Nothing was recorded (the track left before any media).
    Empty,
}

/// One file: one track, from one process.
#[derive(Debug)]
struct File {
    name: String,
    run: u64,
    track: dom::TrackId,
    user: dom::UserId,
    source: dom::TrackSource,
    started_at: Option<u64>,
    ended_at: Option<u64>,
    state: FileState,
}

/// A process recording one track now.
#[derive(Debug)]
struct Run<T> {
    id: u64,
    track: dom::TrackId,
    video: bool,
    resumed: bool,
    tap: T,
    process: Box<dyn EgressProcess>,
    _kicks: AbortOnDrop,
}

#[derive(Debug)]
pub(super) struct Recording<T> {
    id: String,
    status: wire::EgressStatus,
    started_at: u64,
    ended_at: Option<u64>,
    error: Option<String>,
    /// Track ids or user ids to record; `None`: every audio and video track.
    only: Option<Vec<String>>,
    include_data: bool,
    store: Box<dyn EgressStore>,
    /// Data lines the store couldn't keep up with.
    dropped: u64,
    runs: Vec<Run<T>>,
    files: Vec<File>,
    /// Crashes per track; past `MAX_CRASHES` the track is given up.
    crashes: HashMap<dom::TrackId, u32>,
    next_run: u64,
}

impl<T> Recording<T> {
    fn wants(&self, track: &dom::Track) -> bool {
        let listed = |id: &str| self.only.as_ref().is_none_or(|only| only.iter().any(|o| o == id));
        listed(track.id.as_str()) || listed(track.owner.as_str())
    }

    fn file(&mut self, run: u64) -> Option<&mut File> {
        self.files.iter_mut().find(|f| f.run == run)
    }
}

impl<R: RoomMedia> RoomActor<R> {
    pub(super) fn recording(&self, id: &str) -> Result<usize, EngineError> {
        self.egress.recordings.iter().position(|r| r.id == id).ok_or_else(|| EngineError::NotFound(format!("egress {id}")))
    }

    pub(super) fn recording_start(&mut self, request: &wire::EgressStartRequest) -> Result<wire::Egress, EngineError> {
        let Some(runner) = self.egress.runner.clone() else {
            return Err(EngineError::NotImplemented("egress is not configured on this server".into()));
        };
        let id = format!("eg_{}", uuid::Uuid::new_v4().simple());
        let store = runner.store(&id).map_err(|e| EngineError::Media(MediaError::Engine(e)))?;
        self.egress.recordings.push(Recording {
            id: id.clone(),
            status: wire::EgressStatus::Starting,
            started_at: w::now_ms(),
            ended_at: None,
            error: None,
            only: request.tracks.clone(),
            include_data: request.include_data.unwrap_or(false),
            store,
            dropped: 0,
            runs: Vec::new(),
            files: Vec::new(),
            crashes: HashMap::new(),
            next_run: 0,
        });
        let i = self.egress.recordings.len() - 1;
        self.notify_egress(id, wire::EgressStatus::Starting, None);
        self.recording_manifest(i);
        Ok(self.recording_view(i))
    }

    fn recording_status(&mut self, i: usize, status: wire::EgressStatus) {
        let r = &mut self.egress.recordings[i];
        if r.status != status {
            r.status = status;
            let (id, error) = (r.id.clone(), r.error.clone());
            self.notify_egress(id, status, error);
            self.recording_manifest(i);
        }
    }

    pub(super) fn recording_stop(&mut self, i: usize) {
        if !live(self.egress.recordings[i].status) {
            return;
        }
        self.recording_status(i, wire::EgressStatus::Stopping);
        let runs: Vec<u64> = self.egress.recordings[i].runs.iter().map(|r| r.id).collect();
        for run in runs {
            self.end_run(i, run, true);
        }
        self.recording_done(i);
    }

    /// A stopping recording whose files are all saved is complete.
    fn recording_done(&mut self, i: usize) {
        let r = &mut self.egress.recordings[i];
        if r.status != wire::EgressStatus::Stopping || r.files.iter().any(|f| f.state == FileState::Recording) {
            return;
        }
        r.ended_at = Some(w::now_ms());
        if r.dropped > 0 {
            tracing::warn!(egress = %r.id, dropped = r.dropped, "recording: data lines dropped");
        }
        self.recording_status(i, wire::EgressStatus::Complete);
    }

    /// End a file: `finish` lets the process finish on live input (a
    /// stop); otherwise (the track left, the process crashed) it goes now.
    fn end_run(&mut self, i: usize, run: u64, finish: bool) {
        let r = &mut self.egress.recordings[i];
        let Some(pos) = r.runs.iter().position(|x| x.id == run) else { return };
        let Run { track, video, tap, process, .. } = r.runs.remove(pos);
        if let Some(f) = r.file(run) {
            f.ended_at.get_or_insert_with(w::now_ms);
        }
        if finish {
            process.finish();
            tokio::spawn(async move {
                tokio::time::sleep(FINISH_TAPS).await;
                drop(tap);
            });
        } else {
            drop(process);
            drop(tap);
        }
        if video {
            self.pin_layer(&track, false);
        }
    }

    /// After each command: a file for every wanted track, none for gone ones.
    pub(super) async fn flush_recordings(&mut self) {
        for i in 0..self.egress.recordings.len() {
            let r = &self.egress.recordings[i];
            if !live(r.status) {
                continue;
            }
            let gone: Vec<u64> = r.runs.iter().filter(|x| !self.room.tracks.contains_key(&x.track)).map(|x| x.id).collect();
            let new: Vec<dom::TrackId> = self
                .room
                .tracks
                .values()
                .filter(|t| r.wants(t) && !r.runs.iter().any(|x| x.track == t.id) && r.crashes.get(&t.id).copied().unwrap_or(0) <= MAX_CRASHES)
                .map(|t| t.id.clone())
                .collect();
            for run in gone {
                self.end_run(i, run, false);
            }
            for track in new {
                self.start_run(i, &track).await;
            }
            // Recording something: a track, or the data timeline.
            let r = &self.egress.recordings[i];
            if !r.runs.is_empty() || r.include_data {
                self.recording_status(i, wire::EgressStatus::Active);
            }
        }
    }

    async fn start_run(&mut self, i: usize, track_id: &dom::TrackId) {
        let Some(runner) = self.egress.runner.clone() else { return };
        let Some(track) = self.room.tracks.get(track_id).cloned() else { return };
        let port = next_ports();
        let tap = match self.media.tap(track_id.as_str(), port).await {
            Ok(tap) => tap,
            // The track went away meanwhile; the next flush sees it gone.
            Err(e) => return tracing::warn!(egress = %self.egress.recordings[i].id, error = %e, "recording: tap"),
        };
        let info = tap.info();
        let video = info.kind == Kind::Video;
        let r = &mut self.egress.recordings[i];
        r.next_run += 1;
        let run = r.next_run;
        let earlier = r.files.iter().filter(|f| f.track == *track_id).count();
        let source = w::source_name(track.source);
        let name = if earlier == 0 { format!("{source}-{track_id}.webm") } else { format!("{source}-{track_id}-{}.webm", earlier + 1) };
        let job = EgressJob { egress_id: r.id.clone(), project: self.project.to_string(), room_id: self.room.id.to_string(), sdp: sdp_session(&[(&info, port)]), target: EgressTarget::File(name.clone()), video, audio: !video, restart: 0 };
        match runner.start(&job, hook(&self.egress.events, r.id.clone(), run)) {
            Ok(process) => {
                let kicks = kicker(self.self_tx.clone(), r.id.clone(), run, video);
                r.files.push(File { name, run, track: track_id.clone(), user: track.owner.clone(), source: track.source, started_at: None, ended_at: None, state: FileState::Recording });
                r.runs.push(Run { id: run, track: track_id.clone(), video, resumed: false, tap, process, _kicks: kicks });
                if video {
                    self.pin_layer(track_id, true);
                }
                self.recording_manifest(i);
            }
            Err(e) => {
                *r.crashes.entry(track_id.clone()).or_default() += 1;
                tracing::warn!(egress = %r.id, file = %name, error = %e, "recording: start");
                r.error = Some(format!("{name}: {e}"));
                self.recording_manifest(i);
            }
        }
    }

    /// The process is listening: start the stream; ask for a keyframe.
    pub(super) async fn recording_kick(&mut self, id: &str, run: u64) {
        let Ok(i) = self.recording(id) else { return };
        let Some(x) = self.egress.recordings[i].runs.iter().find(|x| x.id == run) else { return };
        let first = !x.resumed;
        if first {
            if let Err(e) = x.tap.resume().await {
                tracing::warn!(egress = id, error = %e, "recording: resume tap");
            }
        }
        if x.video {
            let _ = x.tap.request_key_frame().await;
        }
        if first {
            if let Some(x) = self.egress.recordings[i].runs.iter_mut().find(|x| x.id == run) {
                x.resumed = true;
            }
        }
    }

    pub(super) fn recording_event(&mut self, id: &str, run: u64, event: ProcessEvent) {
        let Ok(i) = self.recording(id) else { return };
        let r = &mut self.egress.recordings[i];
        match event {
            ProcessEvent::Started { at_ms } => {
                let include_data = r.include_data;
                let Some(f) = r.file(run) else { return };
                f.started_at = Some(at_ms);
                let anchor = serde_json::json!({ "type": "file", "ts": at_ms, "file": f.name, "track_id": f.track.as_str(), "user_id": f.user.as_str(), "source": w::source_name(f.source) });
                if include_data && !r.store.data(anchor.to_string()) {
                    r.dropped += 1;
                }
                self.recording_manifest(i);
            }
            ProcessEvent::Exited { code, detail } => {
                let Some(track) = r.runs.iter().find(|x| x.id == run).map(|x| x.track.clone()) else { return };
                let crashes = r.crashes.entry(track.clone()).or_default();
                *crashes += 1;
                tracing::warn!(egress = id, track = %track, ?code, detail = %detail, crashes = *crashes, "recording process exited");
                if *crashes > MAX_CRASHES {
                    let detail: String = detail.chars().take(300).collect();
                    r.error = Some(format!("recording {track} kept failing (code {code:?}): {detail}"));
                }
                // The next flush starts the track again, in a new file.
                self.end_run(i, run, false);
                self.recording_manifest(i);
            }
            ProcessEvent::Saved(saved) => {
                let Some(f) = r.file(run) else { return };
                f.state = saved.map_or(FileState::Empty, FileState::Saved);
                f.ended_at.get_or_insert_with(w::now_ms);
                self.recording_manifest(i);
                self.recording_done(i);
            }
        }
    }

    /// Whether a live recording takes data samples.
    pub(super) fn records_data(&self) -> bool {
        self.egress.recordings.iter().any(|r| r.include_data && live(r.status)) || self.composites_take_data() || self.hls_takes_data()
    }

    /// Samples of a `record: true` topic, into every live recording's
    /// `data.jsonl`: server time, topic, who sent it, and the payload.
    pub(super) fn record_samples(&mut self, topic: &str, user_id: &dom::UserId, samples: &[(u32, u64, ciborium::Value)]) {
        let lines: Vec<String> = samples
            .iter()
            .map(|(seq, ts, payload)| {
                let payload = serde_json::to_value(payload).unwrap_or_default();
                serde_json::json!({ "type": "sample", "ts": ts, "topic": topic, "user_id": user_id.as_str(), "seq": seq, "payload": payload }).to_string()
            })
            .collect();
        for r in self.egress.recordings.iter_mut().filter(|r| r.include_data && live(r.status)) {
            for line in &lines {
                if !r.store.data(line.clone()) {
                    r.dropped += 1;
                }
            }
        }
        self.composite_lines(&lines);
        self.hls_samples(topic, user_id, samples);
    }

    /// The room ended: stop every recording and wait (a while) for their
    /// files to be saved.
    pub(super) async fn end_recordings(&mut self, events: &mut mpsc::UnboundedReceiver<EgressEvent>) {
        for i in 0..self.egress.recordings.len() {
            self.recording_stop(i);
        }
        self.composites_end();
        let deadline = tokio::time::Instant::now() + END_WAIT;
        while self.egress.recordings.iter().any(|r| r.status == wire::EgressStatus::Stopping) || self.composites_waiting() {
            match tokio::time::timeout_at(deadline, events.recv()).await {
                Ok(Some(event)) => self.egress_event(event),
                Ok(None) | Err(_) => break,
            }
        }
        for i in 0..self.egress.recordings.len() {
            let r = &mut self.egress.recordings[i];
            if r.status == wire::EgressStatus::Stopping {
                r.error = Some("the room ended before every file was saved".into());
                r.ended_at = Some(w::now_ms());
                self.recording_status(i, wire::EgressStatus::Complete);
            }
        }
        self.composites_give_up();
    }
}

/// Kicks a new process's stream: at +0.8 s (it listens by then) and +2 s
/// (a slow start), then for video a keyframe every `KEYFRAME_EVERY`.
pub(in crate::room_actor) fn kicker<R: RoomMedia>(tx: mpsc::WeakSender<RoomCommand<R>>, id: String, run: u64, video: bool) -> AbortOnDrop {
    AbortOnDrop(tokio::spawn(async move {
        for n in 0u32.. {
            let wait = match n {
                0 => Duration::from_millis(800),
                1 => Duration::from_millis(1200),
                _ if video => KEYFRAME_EVERY,
                _ => return,
            };
            tokio::time::sleep(wait).await;
            let Some(tx) = tx.upgrade() else { return };
            if tx.send(RoomCommand::EgressKick { id: id.clone(), generation: run }).await.is_err() {
                return;
            }
        }
    }))
}
