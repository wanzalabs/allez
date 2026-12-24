//! What a composite looks like from outside: the API's `Egress`, and the
//! same view as `recording.json`.

use allez_media::RoomMedia;
use allez_protocol as wire;

use super::{Joined, State, FILE};
use crate::room_actor::RoomActor;
use crate::wire as w;

impl<R: RoomMedia> RoomActor<R> {
    pub(in crate::room_actor) fn composite_view(&self, i: usize) -> wire::Egress {
        let c = &self.egress.composites[i];
        let room = self.room.id.to_string();
        let url = |name: &str| self.egress.runner.as_ref().map(|x| x.file_url(&room, &c.id, name)).unwrap_or_default();
        let mut files = Vec::new();
        // A restream's parts go to its pusher, not to files.
        let had_media = c.push.is_none() && c.parts.iter().any(|p| p.state != State::Empty);
        if had_media && c.joined != Joined::Failed {
            let saved = if let Joined::Done(s) = c.joined { Some(s) } else { None };
            files.push(wire::EgressFile {
                url: url(FILE),
                kind: wire::EgressFileKind::Mp4,
                track_id: None,
                user_id: None,
                source: None,
                started_at: c.parts.iter().find_map(|p| p.started_at).map(w::ms),
                ended_at: c.parts.iter().rev().find_map(|p| p.ended_at).map(w::ms),
                duration_ms: saved.map(|s| w::ms(s.duration_ms)),
                bytes: saved.and_then(|s| i64::try_from(s.bytes).ok()),
            });
        }
        if c.include_data {
            files.push(wire::EgressFile { url: url("data.jsonl"), kind: wire::EgressFileKind::Data, track_id: None, user_id: None, source: None, started_at: None, ended_at: None, duration_ms: None, bytes: None });
        }
        wire::Egress {
            egress_id: c.id.clone(),
            room_id: room.clone(),
            r#type: if c.push.is_some() { wire::EgressType::Rtmp } else { wire::EgressType::Composite },
            status: c.status,
            started_at: w::ms(c.started_at),
            ended_at: c.ended_at.map(w::ms),
            files: Some(files),
            playback_url: None,
            error: c.error.clone(),
        }
    }

    /// `recording.json`: the API view, kept current on disk.
    pub(super) fn composite_manifest(&self, i: usize) {
        // A restream saves nothing.
        if self.egress.composites[i].push.is_some() {
            return;
        }
        if let Ok(json) = serde_json::to_string_pretty(&self.composite_view(i)) {
            self.egress.composites[i].store.manifest(json);
        }
    }
}
