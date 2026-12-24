//! What a composite shows now: its videos in draw order with
//! their tiles (from its layout), then the microphones to mix.

use allez_domain as dom;
use allez_media::RoomMedia;

use super::{Who, MAX_TILES, MAX_VOICES};
use crate::layout::{arrange, scene, Layout, Tile, Video, SCENE_KEY};
use crate::room_actor::RoomActor;

impl<R: RoomMedia> RoomActor<R> {
    pub(super) fn composite_has(&self, who: &Who, track: &dom::Track) -> bool {
        match who {
            Who::Everyone => true,
            Who::Hosts => self.room.participants.get(&track.owner).is_some_and(|p| p.role == dom::Role::Host),
            Who::Listed(ids) => ids.iter().any(|id| id == track.id.as_str() || id == track.owner.as_str()),
        }
    }

    /// The tracks to composite now (videos in draw order, then
    /// microphones) and each video's tile.
    pub(super) fn composite_picture(&self, i: usize) -> (Vec<dom::TrackId>, Vec<Tile>) {
        let c = &self.egress.composites[i];
        let who = |t: &dom::Track| self.room.participants.get(&t.owner);
        let mut tracks: Vec<&dom::Track> = self.room.tracks.values().filter(|t| self.composite_has(&c.who, t)).collect();
        // Join order, the camera before a screen share of the same person.
        tracks.sort_by_key(|t| (who(t).map_or(u16::MAX, |p| p.idx), t.source != dom::TrackSource::Camera, t.id.as_str().to_owned()));
        let videos: Vec<Video<dom::TrackId>> = tracks
            .iter()
            .filter(|t| t.kind == dom::MediaKind::Video)
            .map(|t| Video { track: t.id.clone(), owner: t.owner.to_string(), screen: t.source == dom::TrackSource::Screen, host: who(t).is_some_and(|p| p.role == dom::Role::Host) })
            .collect();
        // Following the scene: the host's current choice.
        let layout = if c.layout == Layout::Scene { scene(self.room.state.get(SCENE_KEY).map(|e| e.value.as_str())) } else { c.layout.clone() };
        let picture = arrange(&layout, &videos, MAX_TILES, c.canvas);
        let voices = tracks.iter().filter(|t| t.kind == dom::MediaKind::Audio).take(MAX_VOICES).map(|t| t.id.clone());
        let tiles = picture.iter().map(|(_, tile)| *tile).collect();
        (picture.into_iter().map(|(t, _)| t).chain(voices).collect(), tiles)
    }
}
