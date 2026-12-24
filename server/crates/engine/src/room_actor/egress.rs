//! Egress outputs of a room: who goes out (the first host on
//! camera, with their microphone), tapping their tracks, keeping the tapped
//! camera at its top layer, and restarting the runner's process when the
//! source changes (a republish, a microphone added) or the process dies.

use std::sync::Arc;
use std::time::Duration;

use allez_domain as dom;
use allez_media::{sdp_session, RoomMedia, Tap, TapInfo};
use allez_protocol as wire;
use tokio::sync::mpsc;

use super::{RoomActor, RoomCommand};
use crate::egress::{next_ports, EgressHook, EgressJob, EgressProcess, EgressRunner, EgressTarget, ProcessEvent};
use crate::error::EngineError;
use crate::wire as w;

/// How long taps keep sending while a stopped output finishes.
const FINISH_TAPS: Duration = Duration::from_secs(6);

/// Restarts after a crash before giving up.
pub(super) const MAX_CRASHES: u32 = 5;

/// What an output sends: one person's camera and microphone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Source {
    user: dom::UserId,
    video: dom::TrackId,
    audio: Option<dom::TrackId>,
}

#[derive(Debug)]
pub(super) struct Output<T> {
    pub(super) id: String,
    target: EgressTarget,
    pub(super) status: wire::EgressStatus,
    started_at: u64,
    ended_at: Option<u64>,
    error: Option<String>,
    /// HLS: samples of `record` topics go into the playlist.
    pub(super) include_data: bool,
    /// What is tapped now.
    current: Option<Source>,
    taps: Vec<T>,
    process: Option<Box<dyn EgressProcess>>,
    /// Bumped on every (re)start; stale exits and kicks are ignored.
    generation: u64,
    restarts: u32,
    crashes: u32,
}

/// A process's report: (egress id, which process, what happened).
pub(super) type EgressEvent = (String, u64, ProcessEvent);

/// A room's outputs, and who runs them.
#[derive(Debug)]
pub(super) struct Outputs<T> {
    pub(super) runner: Option<Arc<dyn EgressRunner>>,
    /// Where processes report. The room owns this channel, so reports
    /// arrive for as long as the room runs, its handles gone or not.
    pub(super) events: mpsc::UnboundedSender<EgressEvent>,
    pub(super) list: Vec<Output<T>>,
    /// Per-track recordings.
    pub(super) recordings: Vec<super::recording::Recording<T>>,
    /// Composites.
    pub(super) composites: Vec<super::composite::Composite<T>>,
    /// Outputs whose process should be listening now: (id, generation).
    pub(super) kicks: Vec<(String, u64)>,
}

impl<T> Outputs<T> {
    /// The outputs, and the receiving end of their processes' reports.
    pub(super) fn new(runner: Option<Arc<dyn EgressRunner>>) -> (Self, mpsc::UnboundedReceiver<EgressEvent>) {
        let (events, rx) = mpsc::unbounded_channel();
        (Self { runner, events, list: Vec::new(), recordings: Vec::new(), composites: Vec::new(), kicks: Vec::new() }, rx)
    }
}

/// A hook for process `generation` of `id`. It may be called from any
/// thread, and after the process was dropped (a file being finalized).
pub(super) fn hook(events: &mpsc::UnboundedSender<EgressEvent>, id: String, generation: u64) -> EgressHook {
    let events = events.clone();
    Box::new(move |event| {
        let _ = events.send((id.clone(), generation, event));
    })
}

/// Whether an output is still going.
pub(super) fn live(status: wire::EgressStatus) -> bool {
    matches!(status, wire::EgressStatus::Starting | wire::EgressStatus::Active)
}

impl<R: RoomMedia> RoomActor<R> {
    /// Egress commands (from `handle`).
    pub(super) fn egress_command(&mut self, command: RoomCommand<R>) {
        match command {
            RoomCommand::EgressStart { request, reply } => {
                let _ = reply.send(self.egress_start_permitted(&request));
            }
            RoomCommand::EgressGet { id, reply } => {
                let _ = reply.send(self.egress_get(&id));
            }
            RoomCommand::EgressList { reply } => {
                let _ = reply.send(Ok(self.egress_list()));
            }
            RoomCommand::EgressStop { id, reply } => {
                let _ = reply.send(self.egress_stop(&id));
            }
            RoomCommand::EgressKick { id, generation } => self.egress.kicks.push((id, generation)),
            _ => {}
        }
    }

    /// A process reported.
    pub(super) fn egress_event(&mut self, (id, generation, event): EgressEvent) {
        if self.recording(&id).is_ok() {
            self.recording_event(&id, generation, event);
        } else if self.composite(&id).is_ok() {
            self.composite_event(&id, generation, event);
        } else if let ProcessEvent::Exited { code, detail } = event {
            self.egress_exited(&id, generation, code, &detail);
        }
    }

    /// The first host (by join order) with a camera, and their microphone.
    fn egress_source(&self) -> Option<Source> {
        let mut hosts: Vec<&dom::Participant> = self.room.participants.values().filter(|p| p.role == dom::Role::Host).collect();
        hosts.sort_by_key(|p| p.idx);
        hosts.into_iter().find_map(|p| {
            let track = |source| self.room.tracks.values().find(|t| t.owner == p.user_id && t.source == source).map(|t| t.id.clone());
            Some(Source { user: p.user_id.clone(), video: track(dom::TrackSource::Camera)?, audio: track(dom::TrackSource::Microphone) })
        })
    }

    fn view(&self, o: &Output<R::Tap>) -> wire::Egress {
        wire::Egress {
            egress_id: o.id.clone(),
            room_id: self.room.id.to_string(),
            r#type: match o.target {
                EgressTarget::Hls => wire::EgressType::Hls,
                // A pusher is only ever a composite's second stage, never an output of its own.
                EgressTarget::Rtmp(_) | EgressTarget::Push { .. } => wire::EgressType::Rtmp,
                EgressTarget::File(_) => wire::EgressType::Track,
                EgressTarget::Composite { .. } => wire::EgressType::Composite,
            },
            status: o.status,
            started_at: w::ms(o.started_at),
            ended_at: o.ended_at.map(w::ms),
            files: None,
            playback_url: if o.target == EgressTarget::Hls { self.egress.runner.as_ref().and_then(|r| r.playback_url(&o.id)) } else { None },
            error: o.error.clone(),
        }
    }

    fn output(&self, id: &str) -> Result<usize, EngineError> {
        self.egress.list.iter().position(|o| o.id == id).ok_or_else(|| EngineError::NotFound(format!("egress {id}")))
    }

    /// `egress.updated` for one output.
    fn egress_updated(&mut self, i: usize) {
        let o = &self.egress.list[i];
        self.notify_egress(o.id.clone(), o.status, o.error.clone());
    }

    /// `egress.updated` to whoever may record.
    pub(super) fn notify_egress(&mut self, egress_id: String, status: wire::EgressStatus, error: Option<String>) {
        self.hook_egress(&egress_id, status);
        let event = wire::EgressUpdatedEvent { egress_id, status, error };
        let audience: Vec<dom::UserId> = self.room.participants.values().filter(|p| p.caps.has(&dom::Capability::RoomRecord)).map(|p| p.user_id.clone()).collect();
        tracing::info!(egress = %event.egress_id, status = ?event.status, error = ?event.error, "egress");
        if !audience.is_empty() {
            self.broadcast(&w::frame("egress.updated", None, None, w::json(&event)), Some(&audience));
        }
    }

    fn set_status(&mut self, i: usize, status: wire::EgressStatus) {
        if self.egress.list[i].status != status {
            self.egress.list[i].status = status;
            self.egress_updated(i);
        }
    }

    pub(super) fn egress_start(&mut self, request: &wire::EgressStartRequest) -> Result<wire::Egress, EngineError> {
        check_request(request)?;
        let Some(runner) = &self.egress.runner else {
            return Err(EngineError::NotImplemented("egress is not configured on this server".into()));
        };
        // Streams aren't kept; recordings need a place first.
        if matches!(request.r#type, wire::EgressType::Track | wire::EgressType::Composite) {
            runner.may_record(self.project.as_str()).map_err(EngineError::NoStorage)?;
        }
        let target = match (&request.r#type, &request.rtmp_url) {
            (wire::EgressType::Track, _) => return self.recording_start(request),
            (wire::EgressType::Composite, _) => return self.composite_start(request, None),
            // With a layout or orientation, a restream carries the composed
            // scene; without, the first host's camera.
            (wire::EgressType::Rtmp, Some(url)) if (url.starts_with("rtmp://") || url.starts_with("rtmps://")) && (request.layout.is_some() || request.orientation.is_some()) => return self.composite_start(request, Some(url.clone())),
            (wire::EgressType::Hls, _) => EgressTarget::Hls,
            (wire::EgressType::Rtmp, Some(url)) if url.starts_with("rtmp://") || url.starts_with("rtmps://") => EgressTarget::Rtmp(url.clone()),
            (wire::EgressType::Rtmp, _) => return Err(EngineError::BadRequest("rtmp egress needs rtmp_url (rtmp:// or rtmps://)".into())),
        };
        let id = format!("eg_{}", uuid::Uuid::new_v4().simple());
        self.egress.list.push(Output { id, target, status: wire::EgressStatus::Starting, started_at: w::now_ms(), ended_at: None, error: None, include_data: request.include_data.unwrap_or(false), current: None, taps: Vec::new(), process: None, generation: 0, restarts: 0, crashes: 0 });
        let i = self.egress.list.len() - 1;
        self.egress_updated(i);
        Ok(self.view(&self.egress.list[i]))
    }

    pub(super) fn egress_get(&self, id: &str) -> Result<wire::Egress, EngineError> {
        if let Ok(i) = self.recording(id) {
            return Ok(self.recording_view(i));
        }
        if let Ok(i) = self.composite(id) {
            return Ok(self.composite_view(i));
        }
        Ok(self.view(&self.egress.list[self.output(id)?]))
    }

    pub(super) fn egress_list(&self) -> Vec<wire::Egress> {
        let recordings = (0..self.egress.recordings.len()).map(|i| self.recording_view(i));
        let composites = (0..self.egress.composites.len()).map(|i| self.composite_view(i));
        self.egress.list.iter().map(|o| self.view(o)).chain(recordings).chain(composites).collect()
    }

    pub(super) fn egress_stop(&mut self, id: &str) -> Result<wire::Egress, EngineError> {
        if let Ok(i) = self.recording(id) {
            self.recording_stop(i);
            return Ok(self.recording_view(i));
        }
        if let Ok(i) = self.composite(id) {
            self.composite_stop(i);
            return Ok(self.composite_view(i));
        }
        let i = self.output(id)?;
        if live(self.egress.list[i].status) {
            self.set_status(i, wire::EgressStatus::Stopping);
            if let Some(process) = self.egress.list[i].process.take() {
                process.finish();
                // The process finishes on the stream it is reading: keep the
                // taps sending a little longer.
                let taps = std::mem::take(&mut self.egress.list[i].taps);
                tokio::spawn(async move {
                    tokio::time::sleep(FINISH_TAPS).await;
                    drop(taps);
                });
            }
            self.egress_teardown(i);
            self.egress.list[i].ended_at = Some(w::now_ms());
            self.set_status(i, wire::EgressStatus::Complete);
        }
        Ok(self.view(&self.egress.list[i]))
    }

    /// Stop the process and the taps; release the pinned layer.
    fn egress_teardown(&mut self, i: usize) {
        let o = &mut self.egress.list[i];
        o.generation += 1;
        o.process = None;
        o.taps.clear();
        if let Some(source) = o.current.take() {
            self.pin_layer(&source.video, false);
        }
    }

    /// The process ended by itself: restart it, unless it keeps crashing.
    pub(super) fn egress_exited(&mut self, id: &str, generation: u64, code: Option<i32>, detail: &str) {
        let Ok(i) = self.output(id) else { return };
        let o = &mut self.egress.list[i];
        if o.generation != generation || !live(o.status) {
            return;
        }
        o.crashes += 1;
        tracing::warn!(egress = id, ?code, detail, crashes = o.crashes, "egress process exited");
        let crashes = o.crashes;
        self.egress_teardown(i);
        if crashes > MAX_CRASHES {
            let detail: String = detail.chars().take(300).collect();
            self.egress.list[i].error = Some(format!("the output process kept exiting (code {code:?}): {detail}"));
            self.egress.list[i].ended_at = Some(w::now_ms());
            self.set_status(i, wire::EgressStatus::Failed);
        }
        // Otherwise the next flush starts it again.
    }

    /// The process is listening: start the streams, ask for a keyframe.
    async fn egress_kick(&mut self, id: &str, generation: u64) {
        if self.recording(id).is_ok() {
            return self.recording_kick(id, generation).await;
        }
        if self.composite(id).is_ok() {
            return self.composite_kick(id, generation).await;
        }
        let Ok(i) = self.output(id) else { return };
        let o = &self.egress.list[i];
        if o.generation != generation {
            return;
        }
        for tap in &o.taps {
            if let Err(e) = tap.resume().await {
                tracing::warn!(egress = id, error = %e, "egress: resume tap");
            }
            if tap.info().kind == allez_media::Kind::Video {
                let _ = tap.request_key_frame().await;
            }
        }
    }

    /// After each command: bring every live output in line with the room.
    pub(super) async fn flush_egress(&mut self) {
        for (id, generation) in std::mem::take(&mut self.egress.kicks) {
            self.egress_kick(&id, generation).await;
        }
        self.flush_recordings().await;
        self.flush_composites().await;
        let wanted = self.egress_source();
        for i in 0..self.egress.list.len() {
            let o = &self.egress.list[i];
            if !live(o.status) || (o.current == wanted && o.process.is_some()) {
                continue;
            }
            self.egress_teardown(i);
            match &wanted {
                None => self.set_status(i, wire::EgressStatus::Starting),
                Some(source) => self.egress_run(i, source.clone()).await,
            }
        }
    }

    async fn egress_run(&mut self, i: usize, source: Source) {
        let Some(runner) = self.egress.runner.clone() else { return };
        let port = next_ports();
        let mut taps = Vec::new();
        let mut infos: Vec<(TapInfo, u16)> = Vec::new();
        for (track, port) in std::iter::once((&source.video, port)).chain(source.audio.as_ref().map(|a| (a, next_ports()))) {
            match self.media.tap(track.as_str(), port).await {
                Ok(tap) => {
                    infos.push((tap.info(), port));
                    taps.push(tap);
                }
                // The track went away meanwhile; the next flush tries again.
                Err(e) => return tracing::warn!(egress = %self.egress.list[i].id, error = %e, "egress: tap"),
            }
        }
        let refs: Vec<(&TapInfo, u16)> = infos.iter().map(|(info, port)| (info, *port)).collect();
        let o = &mut self.egress.list[i];
        o.generation += 1;
        let job = EgressJob { egress_id: o.id.clone(), project: self.project.to_string(), room_id: self.room.id.to_string(), sdp: sdp_session(&refs), target: o.target.clone(), video: true, audio: source.audio.is_some(), restart: o.restarts };
        let (id, generation) = (o.id.clone(), o.generation);
        match runner.start(&job, hook(&self.egress.events, id.clone(), generation)) {
            Ok(process) => {
                o.process = Some(process);
                o.taps = taps;
                o.current = Some(source.clone());
                o.restarts += 1;
                self.pin_layer(&source.video, true);
                // Streams start once the process listens; a second keyframe
                // request covers a slow start.
                if let Some(tx) = self.self_tx.upgrade() {
                    tokio::spawn(async move {
                        for wait in [Duration::from_millis(800), Duration::from_secs(2)] {
                            tokio::time::sleep(wait).await;
                            let _ = tx.send(RoomCommand::EgressKick { id: id.clone(), generation }).await;
                        }
                    });
                }
                self.set_status(i, wire::EgressStatus::Active);
            }
            Err(e) => {
                let o = &mut self.egress.list[i];
                o.error = Some(e);
                o.ended_at = Some(w::now_ms());
                self.set_status(i, wire::EgressStatus::Failed);
            }
        }
    }
}

/// Fields that don't apply to a type are refused rather than ignored.
fn check_request(r: &wire::EgressStartRequest) -> Result<(), EngineError> {
    let track = matches!(r.r#type, wire::EgressType::Track | wire::EgressType::Composite);
    if r.s3.is_some() {
        return Err(EngineError::NotImplemented("s3 upload (files stay in the server's egress directory for now)".into()));
    }
    if !matches!(r.r#type, wire::EgressType::Composite | wire::EgressType::Rtmp) && (r.layout.is_some() || r.orientation.is_some()) {
        return Err(EngineError::BadRequest("layout and orientation apply to composite and rtmp egress".into()));
    }
    if !track && r.tracks.is_some() {
        return Err(EngineError::BadRequest("tracks applies to track and composite egress".into()));
    }
    if r.r#type == wire::EgressType::Rtmp && r.include_data.is_some() {
        return Err(EngineError::BadRequest("include_data applies to hls, track and composite egress: RTMP platforms drop it".into()));
    }
    if r.r#type != wire::EgressType::Rtmp && r.rtmp_url.is_some() {
        return Err(EngineError::BadRequest("rtmp_url applies to rtmp egress".into()));
    }
    Ok(())
}
