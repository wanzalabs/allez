//! The session inspector's data: a bounded timeline of what
//! happened in the room, the latest client stats per participant, and the
//! room's state now. Kept by the actor for its lifetime; a room that ends
//! takes its timeline with it.

use std::collections::{HashMap, VecDeque};

use allez_domain as dom;
use allez_media::RoomMedia;
use serde_json::{json, Value};

use super::RoomActor;
use crate::wire as w;

/// Timeline entries kept per room (oldest dropped first).
pub(super) const TIMELINE_LEN: usize = 500;

#[derive(Debug, Default)]
pub(super) struct Inspector {
    timeline: VecDeque<Value>,
    /// Entries dropped off the front.
    dropped: u64,
    /// user → (received at ms, latest `stats.report`).
    stats: HashMap<dom::UserId, (u64, Value)>,
}

impl Inspector {
    fn push(&mut self, kind: &str, user: Option<&dom::UserId>, detail: Value) {
        if self.timeline.len() == TIMELINE_LEN {
            self.timeline.pop_front();
            self.dropped += 1;
        }
        let mut entry = json!({ "ts": w::now_ms(), "kind": kind, "user": user.map(ToString::to_string) });
        entry["detail"] = detail;
        self.timeline.push_back(entry);
    }
}

/// Total freezes across a report's tracks.
fn freezes(report: &Value) -> i64 {
    report["tracks"].as_array().map_or(0, |tracks| tracks.iter().filter_map(|t| t["freeze_count"].as_i64()).sum())
}

impl<R: RoomMedia> RoomActor<R> {
    /// Room events, as clients see them (`t` and `d` of the broadcast).
    pub(super) fn inspect_event(&mut self, event: &dom::Event) {
        let Some(broadcast) = w::event_frame(event, &self.room) else { return };
        let Ok(env) = serde_json::from_str::<Value>(&broadcast.frame) else { return };
        let kind = env["t"].as_str().unwrap_or("event").to_owned();
        let user = env["d"]["user_id"].as_str().map(|u| dom::UserId::new(u.to_owned()));
        self.inspector.push(&kind, user.as_ref(), env["d"].clone());
    }

    /// Something a session saw (layer switches, ladder levels).
    pub(super) fn inspect_note(&mut self, user_id: &dom::UserId, kind: &str, detail: Value) {
        self.inspector.push(kind, Some(user_id), detail);
    }

    /// A speaker change worth a line: the floor moved.
    pub(super) fn inspect_dominant(&mut self, user_id: &dom::UserId) {
        self.inspector.push("speakers.dominant", Some(user_id), Value::Null);
    }

    /// A participant's `stats.report`: kept as their latest, and new
    /// freezes go on the timeline.
    pub(super) fn inspect_stats(&mut self, user_id: dom::UserId, report: Value) {
        let before = self.inspector.stats.get(&user_id).map_or(0, |(_, r)| freezes(r));
        let now = freezes(&report);
        if now > before {
            self.inspector.push("freeze", Some(&user_id), json!({ "new": now - before, "total": now }));
        }
        self.inspector.stats.insert(user_id, (w::now_ms(), report));
    }

    pub(super) fn inspect_left(&mut self, user_id: &dom::UserId) {
        self.inspector.stats.remove(user_id);
    }

    /// Everything the inspector shows for this room.
    pub(super) fn inspect(&self) -> Value {
        let participants: Vec<Value> = self
            .room
            .participants
            .values()
            .map(|p| {
                json!({
                    "user_id": p.user_id.to_string(),
                    "name": p.name,
                    "role": w::role(p.role),
                    "idx": p.idx,
                    "joined_at": p.joined_at_ms,
                    "connected": self.members.contains_key(&p.user_id),
                    "tracks": p.tracks.iter().map(ToString::to_string).collect::<Vec<_>>(),
                    "stats": self.inspector.stats.get(&p.user_id).map(|(at, r)| json!({ "at": at, "report": r })),
                })
            })
            .collect();
        let tracks: Vec<Value> = self
            .room
            .tracks
            .values()
            .map(|t| {
                json!({
                    "track_id": t.id.to_string(),
                    "owner": t.owner.to_string(),
                    "kind": format!("{:?}", t.kind).to_lowercase(),
                    "source": format!("{:?}", t.source).to_lowercase(),
                    "paused": t.paused,
                    "wanted": self.wants_of(&t.id),
                })
            })
            .collect();
        json!({
            "room": self.room.id.to_string(),
            "rev": self.room.rev,
            "participants": participants,
            "tracks": tracks,
            "speakers": self.speakers_json(),
            "timeline": self.inspector.timeline,
            "timeline_dropped": self.inspector.dropped,
        })
    }
}
