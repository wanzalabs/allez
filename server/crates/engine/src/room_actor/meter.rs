//! Metering (per-room participant-minutes by tier, egress
//! minutes, bytes out), reported as `usage.room` when the room ends.
//! - **Participant-minutes** are integrated exactly: at every turn of the
//!   room's loop, the time since the last turn is added for each connected
//!   participant (reconnecting ones don't count) under the room's tier at
//!   that time: `video` while any video track is published, else `audio`
//!   while any audio track is, else `data`.
//! - **Bytes out:** what the SFU sent on the room's connections, reported by
//!   each connection every 10 s and when it closes.
//! - **Egress minutes:** each output from its start to its end.

use std::time::Duration;

use allez_domain as dom;
use allez_media::RoomMedia;
use allez_protocol as wire;
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::{RoomActor, RoomCommand};
use crate::wire as w;

/// How long an ended room waits for its connections' last byte reports.
const LAST_REPORTS: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Tier {
    Video,
    Audio,
    #[default]
    Data,
}

/// Usage so far.
#[derive(Debug)]
pub(super) struct Meter {
    last: Instant,
    tier: Tier,
    people: u32,
    /// Participant-milliseconds: video, audio, data.
    ms: [u128; 3],
    pub(super) bytes: u64,
    /// What earlier usage records already covered.
    reported: Reported,
}

/// Totals at the last usage record.
#[derive(Debug, Default)]
struct Reported {
    ms: [u128; 3],
    egress_ms: u128,
    bytes: u64,
    /// When it was taken (server ms); 0: the room's start.
    at_ms: u64,
}

impl Default for Meter {
    fn default() -> Self {
        Self { last: Instant::now(), tier: Tier::Data, people: 0, ms: [0; 3], bytes: 0, reported: Reported::default() }
    }
}

#[allow(clippy::cast_precision_loss)]
fn minutes(ms: u128) -> f64 {
    ms as f64 / 60_000.0
}

impl<R: RoomMedia> RoomActor<R> {
    /// Count the time since the last tick at the state it had, then note
    /// the state now.
    pub(super) fn meter_tick(&mut self) {
        let now = Instant::now();
        let m = &mut self.meter;
        let slot = match m.tier {
            Tier::Video => 0,
            Tier::Audio => 1,
            Tier::Data => 2,
        };
        m.ms[slot] += (now - m.last).as_millis() * u128::from(m.people);
        m.last = now;
        let has = |kind| self.room.tracks.values().any(|t| t.kind == kind);
        m.tier = if has(dom::MediaKind::Video) {
            Tier::Video
        } else if has(dom::MediaKind::Audio) {
            Tier::Audio
        } else {
            Tier::Data
        };
        m.people = u32::try_from(self.room.participants.values().filter(|p| !p.reconnecting).count()).unwrap_or(u32::MAX);
    }

    /// Egress output time so far (ms), running outputs up to now.
    fn egress_ms(&self) -> u128 {
        let now = w::now_ms();
        let at = |t: i64| u64::try_from(t).unwrap_or(now);
        self.egress_list().iter().map(|e| u128::from(e.ended_at.map_or(now, at).saturating_sub(at(e.started_at)))).sum()
    }

    /// Send what the room used since its last record: every
    /// `usage_every`, and once more as it ends (`last`). Quiet windows of a
    /// live room send nothing.
    pub(super) fn report_usage(&mut self, last: bool) {
        let Some((sink, project)) = self.hooks.usage() else { return };
        let (sink, project, session) = (sink.clone(), project.to_string(), self.hooks.session.clone());
        self.meter_tick();
        let now = w::now_ms();
        let egress_ms = self.egress_ms();
        let m = &mut self.meter;
        let r = &m.reported;
        let ms = [m.ms[0] - r.ms[0], m.ms[1] - r.ms[1], m.ms[2] - r.ms[2]];
        let (egress, bytes) = (egress_ms.saturating_sub(r.egress_ms), m.bytes.saturating_sub(r.bytes));
        if !last && ms == [0; 3] && egress == 0 && bytes == 0 {
            return;
        }
        let from_ms = if r.at_ms == 0 { self.started_at } else { r.at_ms };
        m.reported = Reported { ms: m.ms, egress_ms, bytes: m.bytes, at_ms: now };
        sink.record(crate::events::UsageRecord {
            id: format!("us_{}", uuid::Uuid::new_v4().simple()),
            project,
            room: self.room.id.to_string(),
            session,
            from_ms,
            to_ms: now,
            video_minutes: minutes(ms[0]),
            audio_minutes: minutes(ms[1]),
            data_minutes: minutes(ms[2]),
            egress_minutes: minutes(egress),
            bytes_out: bytes,
            last,
        });
    }

    /// What the room used.
    pub(super) fn usage(&self) -> wire::WhUsage {
        let egress_ms = self.egress_ms();
        let m = &self.meter;
        wire::WhUsage {
            room_id: self.room.id.to_string(),
            participant_minutes: wire::WhUsageParticipantMinutes { video: minutes(m.ms[0]), audio: minutes(m.ms[1]), data: minutes(m.ms[2]) },
            egress_minutes: minutes(egress_ms),
            bytes_out: i64::try_from(m.bytes).unwrap_or(i64::MAX),
        }
    }

    /// The room ended: take the connections' last byte reports (they close
    /// as the room ends), close the books, send `usage.room`.
    pub(super) async fn final_usage(&mut self, rx: &mut mpsc::Receiver<RoomCommand<R>>) {
        // Time stops at the end; the wait below is only for byte reports.
        self.meter_tick();
        let deadline = Instant::now() + LAST_REPORTS;
        // Ended with people in it (not reaped empty): their sessions are
        // closing now and report on the way out.
        if self.hooks.end_reason.is_some() {
            while let Ok(Some(command)) = tokio::time::timeout_at(deadline, rx.recv()).await {
                match command {
                    RoomCommand::Usage { bytes } => self.meter.bytes += bytes,
                    RoomCommand::Quality { user_id, samples } => self.hooks.quality(&user_id, samples),
                    _ => {}
                }
            }
        }
        let usage = self.usage();
        tracing::info!(video_min = usage.participant_minutes.video, audio_min = usage.participant_minutes.audio, data_min = usage.participant_minutes.data, egress_min = usage.egress_minutes, bytes_out = usage.bytes_out, "room usage");
        self.hook_usage(usage);
        self.report_usage(true);
    }
}
