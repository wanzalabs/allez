//! Composed restreams: an `rtmp` egress started with a
//! `layout` or `orientation` runs as a composite whose parts send MPEG-TS
//! to a local port, read by one long-lived pusher holding the RTMP
//! connection. A layout or membership change restarts the composite, not
//! the pusher, so the platform keeps one connection.
//! - **No overlap:** the old part is killed before the next starts; two
//!   writers on one port would garble the stream.
//! - **No files:** no parts are joined and no manifest is written.

use allez_media::RoomMedia;
use allez_protocol as wire;

use super::super::egress::{hook, live, MAX_CRASHES};
use crate::egress::{next_ports, EgressJob, EgressProcess, EgressTarget};
use crate::room_actor::RoomActor;
use crate::wire as w;

/// The process generation a pusher reports with (runs count from 1; the
/// join is 0).
pub(super) const PUSH: u64 = u64::MAX;

/// A composed restream's second stage.
#[derive(Debug)]
pub(super) struct Pusher {
    url: String,
    port: u16,
    process: Option<Box<dyn EgressProcess>>,
    crashes: u32,
}

impl Pusher {
    pub(super) fn new(url: String) -> Self {
        Self { url, port: next_ports(), process: None, crashes: 0 }
    }
}

impl<R: RoomMedia> RoomActor<R> {
    /// The pusher's port, starting it if it isn't running (`None`: it
    /// couldn't start; the next flush tries again).
    pub(super) fn push_ensure(&mut self, i: usize) -> Option<u16> {
        let runner = self.egress.runner.clone()?;
        let room_id = self.room.id.to_string();
        let c = &mut self.egress.composites[i];
        let p = c.push.as_mut()?;
        if p.process.is_none() {
            let job = EgressJob { egress_id: c.id.clone(), project: self.project.to_string(), room_id, sdp: String::new(), target: EgressTarget::Push { port: p.port, url: p.url.clone() }, video: true, audio: true, restart: p.crashes };
            match runner.start(&job, hook(&self.egress.events, c.id.clone(), PUSH)) {
                Ok(process) => p.process = Some(process),
                Err(e) => {
                    p.crashes += 1;
                    tracing::warn!(egress = %c.id, error = %e, "restream: start the pusher");
                    return None;
                }
            }
        }
        Some(p.port)
    }

    /// Stopping: the pusher finishes (flushes and closes the connection).
    pub(super) fn push_stop(&mut self, i: usize) {
        let c = &mut self.egress.composites[i];
        if let Some(process) = c.push.as_mut().and_then(|p| p.process.take()) {
            process.finish();
        }
        c.ended_at = Some(w::now_ms());
        self.composite_status(i, wire::EgressStatus::Complete);
    }

    /// The pusher exited by itself (the ingest refused or dropped it):
    /// the next flush starts another, up to `MAX_CRASHES` times.
    pub(super) fn push_exited(&mut self, i: usize, code: Option<i32>, detail: &str) {
        let c = &mut self.egress.composites[i];
        let Some(p) = c.push.as_mut() else { return };
        if !live(c.status) || p.process.is_none() {
            return;
        }
        p.process = None;
        p.crashes += 1;
        tracing::warn!(egress = %c.id, ?code, detail, crashes = p.crashes, "restream pusher exited");
        if p.crashes > MAX_CRASHES {
            let detail: String = detail.chars().take(300).collect();
            c.error = Some(format!("the restream kept failing (code {code:?}): {detail}"));
            c.ended_at = Some(w::now_ms());
            self.composite_end_run(i, false);
            self.composite_status(i, wire::EgressStatus::Failed);
        }
    }

    /// After each command, for a live composite with a running part: its
    /// pusher is up.
    pub(super) fn push_flush(&mut self, i: usize) {
        let c = &self.egress.composites[i];
        if c.push.as_ref().is_some_and(|p| p.process.is_none()) && c.run.is_some() {
            let _ = self.push_ensure(i);
        }
    }
}
