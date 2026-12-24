//! Server events from a room: started and ended, who joined
//! and left, role changes, tracks, egress outputs. A resume or a takeover
//! is not a leave and a join; a caps-only change is not a role change.

use std::collections::{HashMap, HashSet};

use allez_domain as dom;
use allez_media::RoomMedia;
use allez_protocol as wire;

use super::RoomActor;
use crate::events::{Events, Grade, QualitySample, Reason};
use crate::wire as w;

/// What a room remembers to describe what's gone (a leave, an unpublish).
#[derive(Debug)]
pub(super) struct Hooks {
    events: Events,
    project: dom::ProjectId,
    /// This run of the room.
    pub(super) session: String,
    /// user → (session id, role)
    people: HashMap<dom::UserId, (String, dom::Role)>,
    /// track → (kind, source)
    tracks: HashMap<dom::TrackId, (dom::MediaKind, dom::TrackSource)>,
    /// Egress outputs already reported started.
    started: HashSet<String>,
    /// Who is reconnecting, and since when (server ms).
    away: HashMap<dom::UserId, u64>,
    /// Why the room ended, once it did (else it closed empty).
    pub(super) end_reason: Option<&'static str>,
}

impl Hooks {
    pub(super) fn new(events: Events, project: dom::ProjectId) -> Self {
        Self { events, project, session: format!("rs_{}", uuid::Uuid::new_v4().simple()), people: HashMap::new(), tracks: HashMap::new(), started: HashSet::new(), away: HashMap::new(), end_reason: None }
    }

    fn send(&self, kind: wire::WebhookType, data: wire::WebhookEventData) {
        let Some(sink) = &self.events.sink else { return };
        // A project's events name the project; the default project's, the server's app.
        let app = if self.project.as_str() == dom::ProjectId::DEFAULT { self.events.app.clone() } else { self.project.to_string() };
        sink.send(&self.project, &self.session, wire::WebhookEvent { id: format!("ev_{}", uuid::Uuid::new_v4().simple()), r#type: kind, created_at: w::ms(w::now_ms()), app, data });
    }

    fn enabled(&self) -> bool {
        self.events.sink.is_some()
    }

    /// How someone's connection did.
    pub(super) fn quality(&self, user_id: &dom::UserId, samples: Vec<QualitySample>) {
        if let Some(sink) = self.events.quality.as_ref().filter(|_| !samples.is_empty()) {
            sink.quality(&self.project, &self.session, user_id.as_str(), samples);
        }
    }

    /// Someone's connection dropped.
    pub(super) fn went_away(&mut self, user_id: dom::UserId) {
        self.away.insert(user_id, w::now_ms());
    }

    /// Someone is connected. If they `resumed`, nothing got through since it
    /// dropped. Whoever doesn't resume may just have closed the app: their
    /// leaving says so.
    pub(super) fn is_back(&mut self, user_id: &dom::UserId, resumed: bool) {
        let Some(from_ms) = self.away.remove(user_id).filter(|_| resumed) else { return };
        let sample = QualitySample { from_ms, to_ms: w::now_ms(), grade: Grade::Lost, reasons: vec![Reason::Unreachable], rtt_ms: None, up: None, down: None };
        self.quality(user_id, vec![sample]);
    }

    /// Where usage records go, with the project they're billed to.
    pub(super) fn usage(&self) -> Option<(&std::sync::Arc<dyn crate::events::UsageSink>, &dom::ProjectId)> {
        self.events.usage.as_ref().map(|sink| (sink, &self.project))
    }
}

fn kind(k: dom::MediaKind) -> wire::TrackKind {
    match k {
        dom::MediaKind::Audio => wire::TrackKind::Audio,
        dom::MediaKind::Video => wire::TrackKind::Video,
    }
}

fn reason(r: dom::LeaveReason) -> wire::WhParticipantReason {
    match r {
        dom::LeaveReason::Leave => wire::WhParticipantReason::Leave,
        dom::LeaveReason::Timeout => wire::WhParticipantReason::Timeout,
        dom::LeaveReason::Kicked => wire::WhParticipantReason::Kicked,
        dom::LeaveReason::Replaced => wire::WhParticipantReason::Replaced,
    }
}

impl<R: RoomMedia> RoomActor<R> {
    /// `room.started` / `room.ended`.
    pub(super) fn hook_room(&self, ended: bool) {
        let data = wire::WhRoom {
            room_id: self.room.id.to_string(),
            started_at: w::ms(self.started_at),
            ended_at: ended.then(|| w::ms(w::now_ms())),
            reason: ended.then(|| self.hooks.end_reason.unwrap_or("empty_timeout").to_owned()),
        };
        let kind = if ended { wire::WebhookType::RoomEnded } else { wire::WebhookType::RoomStarted };
        self.hooks.send(kind, wire::WebhookEventData::WhRoom(data));
    }

    /// Events for one room event (from `emit`).
    pub(super) fn hook_event(&mut self, event: &dom::Event) {
        let room = self.room.id.to_string();
        let h = &mut self.hooks;
        match event {
            dom::Event::RoomEnded { by_api, .. } => h.end_reason = Some(if *by_api { "api" } else { "host_ended" }),
            _ if !h.enabled() => {}
            dom::Event::ParticipantJoined { participant: p, .. } => {
                h.people.insert(p.user_id.clone(), (p.session_id.clone(), p.role));
                let data = wire::WhParticipant { room_id: room, user_id: p.user_id.to_string(), session_id: p.session_id.clone(), role: w::role(p.role), at: w::ms(w::now_ms()), reason: None };
                h.send(wire::WebhookType::ParticipantJoined, wire::WebhookEventData::WhParticipant(data));
            }
            dom::Event::ParticipantLeft { user_id, reason: why, .. } => {
                h.away.remove(user_id);
                let (session_id, role) = h.people.remove(user_id).unwrap_or((String::new(), dom::Role::Audience));
                let data = wire::WhParticipant { room_id: room, user_id: user_id.to_string(), session_id, role: w::role(role), at: w::ms(w::now_ms()), reason: Some(reason(*why)) };
                h.send(wire::WebhookType::ParticipantLeft, wire::WebhookEventData::WhParticipant(data));
            }
            dom::Event::RoleChanged { user_id, from, role, by, .. } if from != role => {
                if let Some(entry) = h.people.get_mut(user_id) {
                    entry.1 = *role;
                }
                let by = by.as_ref().map_or_else(|| "server".to_owned(), ToString::to_string);
                let data = wire::WhRole { room_id: room, user_id: user_id.to_string(), from: w::role(*from), to: w::role(*role), by };
                h.send(wire::WebhookType::RoleChanged, wire::WebhookEventData::WhRole(data));
            }
            dom::Event::TrackPublished { track: t, .. } => {
                h.tracks.insert(t.id.clone(), (t.kind, t.source));
                let data = wire::WhTrack { room_id: room, user_id: t.owner.to_string(), track_id: t.id.to_string(), kind: kind(t.kind), source: w::source_name(t.source).into() };
                h.send(wire::WebhookType::TrackPublished, wire::WebhookEventData::WhTrack(data));
            }
            dom::Event::TrackUnpublished { track_id, owner, .. } => {
                let Some((k, source)) = h.tracks.remove(track_id) else { return };
                let data = wire::WhTrack { room_id: room, user_id: owner.to_string(), track_id: track_id.to_string(), kind: kind(k), source: w::source_name(source).into() };
                h.send(wire::WebhookType::TrackUnpublished, wire::WebhookEventData::WhTrack(data));
            }
            _ => {}
        }
    }

    /// `usage.room`, as the room ends.
    pub(super) fn hook_usage(&self, usage: wire::WhUsage) {
        self.hooks.send(wire::WebhookType::UsageRoom, wire::WebhookEventData::WhUsage(usage));
    }

    /// `egress.started` (first time active), `egress.ended`, `egress.failed`.
    pub(super) fn hook_egress(&mut self, egress_id: &str, status: wire::EgressStatus) {
        if !self.hooks.enabled() {
            return;
        }
        let kind = match status {
            wire::EgressStatus::Active if self.hooks.started.insert(egress_id.to_owned()) => wire::WebhookType::EgressStarted,
            wire::EgressStatus::Complete => wire::WebhookType::EgressEnded,
            wire::EgressStatus::Failed => wire::WebhookType::EgressFailed,
            _ => return,
        };
        if let Ok(view) = self.egress_get(egress_id) {
            self.hooks.send(kind, wire::WebhookEventData::Egress(view));
        }
    }
}
