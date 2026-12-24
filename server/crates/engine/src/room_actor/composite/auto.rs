//! A room that records itself: its policy says so, and one
//! recording starts with the first camera. Once per run of the room: whoever
//! stops it has stopped it.

use std::time::Duration;

use allez_domain as dom;
use allez_media::RoomMedia;
use allez_protocol as wire;
use tokio::time::Instant;

use super::{Layout, Setup, Who};
use crate::egress::EgressStore;
use crate::room_actor::RoomActor;
use crate::wire as w;

/// How long a microphone alone waits for a camera: the picture's shape is
/// fixed once it starts, and it's the camera's.
const CAMERA_WAIT: Duration = Duration::from_secs(3);

/// Whether the room's own recording has started.
#[derive(Debug, Default)]
pub(in crate::room_actor) struct Auto {
    done: bool,
    /// Since when there's been only sound.
    sound_since: Option<Instant>,
}

/// For a recording that never began: it has no files.
#[derive(Debug)]
struct Nowhere;

impl EgressStore for Nowhere {
    fn data(&self, _: String) -> bool {
        false
    }
    fn manifest(&self, _: String) {}
}

impl<R: RoomMedia> RoomActor<R> {
    /// Start the room's own recording if its policy asks for one and there's
    /// something to record; whether it did (then flush the egress).
    pub(in crate::room_actor) fn auto_record(&mut self) -> bool {
        if self.auto.done || self.room.ended {
            return false;
        }
        let Some(policy) = self.room.policy.recording.clone() else { return false };
        let who = match policy.who {
            dom::Recorded::Everyone => Who::Everyone,
            dom::Recorded::Hosts => Who::Hosts,
        };
        let mut tracks: Vec<&dom::Track> = self.room.tracks.values().filter(|t| self.composite_has(&who, t)).collect();
        if tracks.is_empty() {
            self.auto.sound_since = None;
            return false;
        }
        // Cameras before screens, then join order.
        tracks.sort_by_key(|t| (t.source != dom::TrackSource::Camera, self.room.participants.get(&t.owner).map_or(u16::MAX, |p| p.idx)));
        let video = tracks.iter().find(|t| t.kind == dom::MediaKind::Video).map(|t| t.orientation);
        if video.is_none() && self.auto.sound_since.get_or_insert_with(Instant::now).elapsed() < CAMERA_WAIT {
            return false;
        }
        self.auto.done = true;
        let portrait = policy.orientation.or(video.flatten()) == Some(dom::Orientation::Portrait);
        let layout = policy.layout.as_deref().and_then(|name| Layout::parse(name, None)).unwrap_or(Layout::Scene);
        let id = format!("eg_{}", uuid::Uuid::new_v4().simple());
        let store = match &self.egress.runner {
            None => Err("this server can't record".to_owned()),
            Some(runner) => runner.may_record(self.project.as_str()).and_then(|()| {
                let permit = self.permit_output().map_err(|e| e.to_string())?;
                runner.store(&id).map(|store| (store, permit))
            }),
        };
        let (store, error) = match store {
            Ok((store, permit)) => {
                self.output_permitted(id.clone(), permit);
                (store, None)
            }
            Err(error) => (Box::new(Nowhere) as Box<dyn EgressStore>, Some(error)),
        };
        tracing::info!(egress = %id, ?error, "the room's own recording");
        self.composite_open(id, Setup { layout, portrait, push: None, who, include_data: policy.include_data && error.is_none() }, store);
        if let Some(error) = error {
            // Listed and reported as failed, so that its missing is noticed.
            let i = self.egress.composites.len() - 1;
            self.egress.composites[i].error = Some(error);
            self.egress.composites[i].ended_at = Some(w::now_ms());
            self.composite_status(i, wire::EgressStatus::Failed);
        }
        true
    }
}
