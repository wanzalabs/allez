//! A composite's data timeline, and how it ends with the room.

use allez_media::RoomMedia;
use allez_protocol as wire;

use super::{State, FILE};
use crate::room_actor::egress::live;
use crate::room_actor::RoomActor;
use crate::wire as w;

impl<R: RoomMedia> RoomActor<R> {
    /// The joined file's timeline in `data.jsonl`: where each part begins,
    /// in server time and in the file.
    pub(super) fn composite_timeline(&mut self, i: usize) {
        let c = &mut self.egress.composites[i];
        if !c.include_data {
            return;
        }
        let mut media_ms = 0;
        for p in &c.parts {
            let State::Saved(s) = p.state else { continue };
            let line = serde_json::json!({ "type": "part", "file": FILE, "ts": p.started_at, "media_ms": media_ms, "duration_ms": s.duration_ms });
            if !c.store.data(line.to_string()) {
                c.dropped += 1;
            }
            media_ms += s.duration_ms;
        }
    }

    /// Whether a live composite takes data samples.
    pub(in crate::room_actor) fn composites_take_data(&self) -> bool {
        self.egress.composites.iter().any(|c| c.include_data && live(c.status))
    }

    /// Data lines for every live composite that takes them.
    pub(in crate::room_actor) fn composite_lines(&mut self, lines: &[String]) {
        for c in self.egress.composites.iter_mut().filter(|c| c.include_data && live(c.status)) {
            for line in lines {
                if !c.store.data(line.clone()) {
                    c.dropped += 1;
                }
            }
        }
    }

    /// Room end: stop every composite (their files are awaited with the
    /// recordings').
    pub(in crate::room_actor) fn composites_end(&mut self) {
        for i in 0..self.egress.composites.len() {
            self.composite_stop(i);
        }
    }

    /// Whether a composite still waits for its files.
    pub(in crate::room_actor) fn composites_waiting(&self) -> bool {
        self.egress.composites.iter().any(|c| c.status == wire::EgressStatus::Stopping)
    }

    /// Room end, the wait over: what never got saved is given up.
    pub(in crate::room_actor) fn composites_give_up(&mut self) {
        for i in 0..self.egress.composites.len() {
            let c = &mut self.egress.composites[i];
            if c.status == wire::EgressStatus::Stopping {
                c.error = Some("the room ended before the composite was saved".into());
                c.ended_at = Some(w::now_ms());
                self.composite_status(i, wire::EgressStatus::Complete);
            }
        }
    }
}
