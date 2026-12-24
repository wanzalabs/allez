//! Composite egress: the room's videos in a layout (grid,
//! spotlight, screen share) and its microphones mixed, into
//! one `composite.mp4`.
//! - **Who:** every camera and screen (by join order; the layout decides
//!   which are drawn and where) and every microphone, or those `tracks`
//!   names (track or user ids).
//!   Paused tracks stay in: the runner fills their gaps (black, silence).
//! - **Parts:** the runner's graph is fixed, so a track joining or leaving
//!   starts a new process and a new part. When the composite stops, the
//!   runner joins the parts into the final file.
//! - **Layers:** tiles are small, so cameras are held at the layer their
//!   tile needs, not the top.

mod auto;
mod ending;
mod live;
mod picture;
mod view;

pub(super) use auto::Auto;

use allez_domain as dom;
use allez_media::{sdp_session, Kind, MediaError, RoomMedia, Tap, TapInfo};
use allez_protocol as wire;

use super::egress::{hook, live, MAX_CRASHES};
use super::recording::{kicker, AbortOnDrop, FINISH_TAPS};
use super::RoomActor;
use crate::egress::{next_ports, EgressJob, EgressProcess, EgressStore, EgressTarget, ProcessEvent, SavedFile};
use crate::error::EngineError;
use crate::layout::{tile_layer, Layout, Tile};
use crate::wire as w;

/// Most camera tiles; later cameras are left out.
pub(super) const MAX_TILES: usize = 9;

/// Most microphones mixed.
pub(super) const MAX_VOICES: usize = 16;

/// The process generation the final join reports with (runs count from 1).
const JOIN: u64 = 0;

/// The final file.
pub(super) const FILE: &str = "composite.mp4";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Recording,
    Saved(SavedFile),
    Empty,
}

/// One process's output.
#[derive(Debug)]
struct Part {
    name: String,
    run: u64,
    started_at: Option<u64>,
    ended_at: Option<u64>,
    state: State,
}

/// The process running now.
#[derive(Debug)]
struct Run<T> {
    id: u64,
    resumed: bool,
    taps: Vec<T>,
    process: Box<dyn EgressProcess>,
    /// Layer holds: (track, layer).
    pins: Vec<(dom::TrackId, u8)>,
    _kicks: AbortOnDrop,
}

/// The joined file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Joined {
    No,
    Joining,
    Done(SavedFile),
    Failed,
}

/// Whose tracks a composite has.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Who {
    Everyone,
    /// The hosts, without co-hosts.
    Hosts,
    /// These track or user ids.
    Listed(Vec<String>),
}

/// What a composite is started with.
#[derive(Debug)]
struct Setup {
    layout: Layout,
    portrait: bool,
    push: Option<String>,
    who: Who,
    include_data: bool,
}

#[derive(Debug)]
pub(super) struct Composite<T> {
    id: String,
    status: wire::EgressStatus,
    started_at: u64,
    ended_at: Option<u64>,
    error: Option<String>,
    canvas: (u16, u16),
    layout: Layout,
    /// A composed restream: its pusher; `None` records parts.
    push: Option<live::Pusher>,
    who: Who,
    include_data: bool,
    store: Box<dyn EgressStore>,
    dropped: u64,
    /// The tracks of the running part, in draw and mix order, and the
    /// videos' tiles: a change of either starts a new part.
    current: Vec<dom::TrackId>,
    tiles: Vec<Tile>,
    run: Option<Run<T>>,
    parts: Vec<Part>,
    crashes: u32,
    next_run: u64,
    joined: Joined,
}

impl<R: RoomMedia> RoomActor<R> {
    pub(super) fn composite(&self, id: &str) -> Result<usize, EngineError> {
        self.egress.composites.iter().position(|c| c.id == id).ok_or_else(|| EngineError::NotFound(format!("egress {id}")))
    }

    /// Start a composite: a recording, or with `push` (an RTMP URL) a
    /// composed restream.
    pub(super) fn composite_start(&mut self, request: &wire::EgressStartRequest, push: Option<String>) -> Result<wire::Egress, EngineError> {
        let Some(runner) = self.egress.runner.clone() else {
            return Err(EngineError::NotImplemented("egress is not configured on this server".into()));
        };
        let layout = match request.layout.as_deref() {
            None => Layout::Grid,
            Some(name) => Layout::parse(name, None).ok_or_else(|| EngineError::BadRequest("composite layouts: grid, spotlight, screen, scene (follow the room's scene)".into()))?,
        };
        let who = request.tracks.clone().map_or(Who::Everyone, Who::Listed);
        let setup = Setup { layout, portrait: request.orientation == Some(wire::Orientation::Portrait), push, who, include_data: request.include_data.unwrap_or(false) };
        let id = format!("eg_{}", uuid::Uuid::new_v4().simple());
        let store = runner.store(&id).map_err(|e| EngineError::Media(MediaError::Engine(e)))?;
        Ok(self.composite_open(id, setup, store))
    }

    fn composite_open(&mut self, id: String, setup: Setup, store: Box<dyn EgressStore>) -> wire::Egress {
        let Setup { layout, portrait, push, who, include_data } = setup;
        self.egress.composites.push(Composite {
            id: id.clone(),
            status: wire::EgressStatus::Starting,
            started_at: w::now_ms(),
            ended_at: None,
            error: None,
            canvas: if portrait { (720, 1280) } else { (1280, 720) },
            layout,
            push: push.map(live::Pusher::new),
            who,
            include_data,
            store,
            dropped: 0,
            current: Vec::new(),
            tiles: Vec::new(),
            run: None,
            parts: Vec::new(),
            crashes: 0,
            next_run: 0,
            joined: Joined::No,
        });
        let i = self.egress.composites.len() - 1;
        self.notify_egress(id, wire::EgressStatus::Starting, None);
        self.composite_manifest(i);
        self.composite_view(i)
    }

    fn composite_status(&mut self, i: usize, status: wire::EgressStatus) {
        let c = &mut self.egress.composites[i];
        if c.status != status {
            c.status = status;
            let (id, error) = (c.id.clone(), c.error.clone());
            self.notify_egress(id, status, error);
            self.composite_manifest(i);
        }
    }

    /// After each command: the running part matches who is in the room.
    pub(super) async fn flush_composites(&mut self) {
        for i in 0..self.egress.composites.len() {
            let c = &self.egress.composites[i];
            if !live(c.status) || c.crashes > MAX_CRASHES {
                continue;
            }
            let (set, tiles) = self.composite_picture(i);
            if set == c.current && tiles == c.tiles && (c.run.is_some() || set.is_empty()) {
                self.push_flush(i);
                continue;
            }
            // A recording's part finishes, not dies: the runner keeps the
            // input flowing (gap filler), so it writes what ffmpeg still
            // holds. A restream's dies first: two writers on the pusher's
            // port would garble the stream.
            let recording = c.push.is_none();
            self.composite_end_run(i, recording);
            if !set.is_empty() {
                self.composite_run(i, set, tiles).await;
            }
        }
    }

    /// End the running part: `finish` lets it write what it holds (a stop,
    /// someone joining or leaving); otherwise (a crash) it goes now.
    fn composite_end_run(&mut self, i: usize, finish: bool) {
        let c = &mut self.egress.composites[i];
        c.current.clear();
        c.tiles.clear();
        let Some(Run { id, taps, process, pins, .. }) = c.run.take() else { return };
        if let Some(p) = c.parts.iter_mut().find(|p| p.run == id) {
            p.ended_at.get_or_insert_with(w::now_ms);
        }
        if finish {
            process.finish();
            tokio::spawn(async move {
                tokio::time::sleep(FINISH_TAPS).await;
                drop(taps);
            });
        } else {
            drop(process);
            drop(taps);
        }
        for (track, layer) in pins {
            self.pin_at(&track, layer, false);
        }
    }

    async fn composite_run(&mut self, i: usize, set: Vec<dom::TrackId>, tiles: Vec<Tile>) {
        let Some(runner) = self.egress.runner.clone() else { return };
        let mut taps = Vec::new();
        let mut infos: Vec<(TapInfo, u16)> = Vec::new();
        for track in &set {
            let port = next_ports();
            match self.media.tap(track.as_str(), port).await {
                Ok(tap) => {
                    let mut info = tap.info();
                    info.slides = self.room.tracks.get(track).is_some_and(|t| t.source == dom::TrackSource::Screen);
                    infos.push((info, port));
                    taps.push(tap);
                }
                // The track went away meanwhile; the next flush tries again.
                Err(e) => return tracing::warn!(egress = %self.egress.composites[i].id, error = %e, "composite: tap"),
            }
        }
        let refs: Vec<(&TapInfo, u16)> = infos.iter().map(|(info, port)| (info, *port)).collect();
        let videos: Vec<dom::TrackId> = set.iter().zip(&infos).filter(|(_, (info, _))| info.kind == Kind::Video).map(|(t, _)| t.clone()).collect();
        // A restream's pusher first: the part sends to it.
        let live = if self.egress.composites[i].push.is_some() {
            let Some(port) = self.push_ensure(i) else { return };
            Some(port)
        } else {
            None
        };
        let c = &mut self.egress.composites[i];
        c.next_run += 1;
        let run = c.next_run;
        let name = if live.is_some() { format!("live-{run}") } else { format!("composite-{}.mkv", c.parts.len() + 1) };
        let (width, height) = c.canvas;
        let target = EgressTarget::Composite { name: name.clone(), width, height, tiles: tiles.clone(), live };
        let job = EgressJob { egress_id: c.id.clone(), project: self.project.to_string(), room_id: self.room.id.to_string(), sdp: sdp_session(&refs), target, video: !videos.is_empty(), audio: videos.len() < set.len(), restart: u32::try_from(run - 1).unwrap_or(u32::MAX) };
        match runner.start(&job, hook(&self.egress.events, c.id.clone(), run)) {
            Ok(process) => {
                // Each camera at the layer its tile needs: the spotlight's
                // main tile the top, thumbnails the lowest.
                let pins: Vec<(dom::TrackId, u8)> = videos.into_iter().zip(&tiles).map(|(t, tile)| (t, tile_layer(*tile, (width, height)))).collect();
                let kicks = kicker(self.self_tx.clone(), c.id.clone(), run, !pins.is_empty());
                c.parts.push(Part { name, run, started_at: None, ended_at: None, state: State::Recording });
                c.run = Some(Run { id: run, resumed: false, taps, process, pins: pins.clone(), _kicks: kicks });
                c.current = set;
                c.tiles = tiles;
                for (track, layer) in &pins {
                    self.pin_at(track, *layer, true);
                }
                self.composite_status(i, wire::EgressStatus::Active);
                self.composite_manifest(i);
            }
            Err(e) => {
                c.crashes += 1;
                tracing::warn!(egress = %c.id, error = %e, "composite: start");
                c.error = Some(format!("{name}: {e}"));
                if c.crashes > MAX_CRASHES {
                    self.composite_stop(i);
                } else {
                    self.composite_manifest(i);
                }
            }
        }
    }

    /// The process is listening: start the streams; keyframes for video.
    pub(super) async fn composite_kick(&mut self, id: &str, run: u64) {
        let Ok(i) = self.composite(id) else { return };
        let Some(r) = self.egress.composites[i].run.as_ref().filter(|r| r.id == run) else { return };
        let first = !r.resumed;
        for tap in &r.taps {
            if first {
                if let Err(e) = tap.resume().await {
                    tracing::warn!(egress = id, error = %e, "composite: resume tap");
                }
            }
            if tap.info().kind == Kind::Video {
                let _ = tap.request_key_frame().await;
            }
        }
        if let Some(r) = self.egress.composites[i].run.as_mut() {
            r.resumed = true;
        }
    }

    pub(super) fn composite_stop(&mut self, i: usize) {
        if !live(self.egress.composites[i].status) {
            return;
        }
        self.composite_status(i, wire::EgressStatus::Stopping);
        if self.egress.composites[i].push.is_some() {
            // A restream: nothing to save or join.
            self.composite_end_run(i, false);
            return self.push_stop(i);
        }
        self.composite_end_run(i, true);
        self.composite_done(i);
    }

    /// A stopping composite whose parts are saved: join them, or (none
    /// had media) complete with no file.
    fn composite_done(&mut self, i: usize) {
        let c = &mut self.egress.composites[i];
        if c.status != wire::EgressStatus::Stopping || c.joined != Joined::No || c.parts.iter().any(|p| p.state == State::Recording) {
            return;
        }
        let saved: Vec<(String, u64)> = c.parts.iter().filter_map(|p| if let State::Saved(s) = p.state { Some((p.name.clone(), s.duration_ms)) } else { None }).collect();
        if saved.is_empty() {
            c.ended_at = Some(w::now_ms());
            return self.composite_status(i, wire::EgressStatus::Complete);
        }
        c.joined = Joined::Joining;
        let duration_ms = saved.iter().map(|(_, d)| d).sum();
        let parts = saved.into_iter().map(|(n, _)| n).collect();
        if let Some(runner) = self.egress.runner.clone() {
            runner.join(&c.id, parts, FILE.to_owned(), duration_ms, hook(&self.egress.events, c.id.clone(), JOIN));
        }
    }

    pub(super) fn composite_event(&mut self, id: &str, run: u64, event: ProcessEvent) {
        let Ok(i) = self.composite(id) else { return };
        let c = &mut self.egress.composites[i];
        match (run, event) {
            (live::PUSH, ProcessEvent::Exited { code, detail }) => self.push_exited(i, code, &detail),
            (live::PUSH, _) => {}
            (JOIN, ProcessEvent::Saved(saved)) => {
                c.joined = saved.map_or(Joined::Failed, Joined::Done);
                if saved.is_none() {
                    c.error = Some("joining the parts failed; they are kept in the egress directory".into());
                }
                self.composite_timeline(i);
                let c = &mut self.egress.composites[i];
                c.ended_at = Some(w::now_ms());
                self.composite_status(i, wire::EgressStatus::Complete);
            }
            (_, ProcessEvent::Started { at_ms }) => {
                if let Some(p) = c.parts.iter_mut().find(|p| p.run == run) {
                    p.started_at = Some(at_ms);
                }
            }
            (_, ProcessEvent::Exited { code, detail }) => {
                if c.run.as_ref().is_none_or(|r| r.id != run) {
                    return;
                }
                c.crashes += 1;
                tracing::warn!(egress = id, ?code, detail = %detail, crashes = c.crashes, "composite process exited");
                self.composite_end_run(i, false);
                let c = &mut self.egress.composites[i];
                if c.crashes > MAX_CRASHES {
                    let detail: String = detail.chars().take(300).collect();
                    c.error = Some(format!("the composite process kept exiting (code {code:?}): {detail}"));
                    self.composite_stop(i);
                }
                // Otherwise the next flush starts a new part.
            }
            (_, ProcessEvent::Saved(saved)) => {
                if let Some(p) = c.parts.iter_mut().find(|p| p.run == run) {
                    p.state = saved.map_or(State::Empty, State::Saved);
                    p.ended_at.get_or_insert_with(w::now_ms);
                }
                self.composite_manifest(i);
                self.composite_done(i);
            }
        }
    }
}
