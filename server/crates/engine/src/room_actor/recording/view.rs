//! What a recording looks like from outside: the API's `Egress`, and the
//! same view as `recording.json`.

use allez_media::RoomMedia;
use allez_protocol as wire;

use super::FileState;
use crate::room_actor::RoomActor;
use crate::wire as w;

impl<R: RoomMedia> RoomActor<R> {
    pub(in crate::room_actor) fn recording_view(&self, i: usize) -> wire::Egress {
        let r = &self.egress.recordings[i];
        let room = self.room.id.to_string();
        let url = |name: &str| self.egress.runner.as_ref().map(|x| x.file_url(&room, &r.id, name)).unwrap_or_default();
        let mut files: Vec<wire::EgressFile> = r
            .files
            .iter()
            .filter(|f| f.state != FileState::Empty)
            .map(|f| {
                let saved = match f.state {
                    FileState::Saved(s) => Some(s),
                    _ => None,
                };
                wire::EgressFile {
                    url: url(&f.name),
                    kind: wire::EgressFileKind::Track,
                    track_id: Some(f.track.to_string()),
                    user_id: Some(f.user.to_string()),
                    source: Some(w::source_name(f.source).into()),
                    started_at: f.started_at.map(w::ms),
                    ended_at: f.ended_at.map(w::ms),
                    duration_ms: saved.map(|s| w::ms(s.duration_ms)),
                    bytes: saved.and_then(|s| i64::try_from(s.bytes).ok()),
                }
            })
            .collect();
        if r.include_data {
            files.push(wire::EgressFile { url: url("data.jsonl"), kind: wire::EgressFileKind::Data, track_id: None, user_id: None, source: None, started_at: None, ended_at: None, duration_ms: None, bytes: None });
        }
        wire::Egress {
            egress_id: r.id.clone(),
            room_id: room.clone(),
            r#type: wire::EgressType::Track,
            status: r.status,
            started_at: w::ms(r.started_at),
            ended_at: r.ended_at.map(w::ms),
            files: Some(files),
            playback_url: None,
            error: r.error.clone(),
        }
    }

    /// `recording.json`: the same view as the API, kept current on disk so
    /// the files describe themselves after the room is gone.
    pub(super) fn recording_manifest(&self, i: usize) {
        if let Ok(json) = serde_json::to_string_pretty(&self.recording_view(i)) {
            self.egress.recordings[i].store.manifest(json);
        }
    }
}
